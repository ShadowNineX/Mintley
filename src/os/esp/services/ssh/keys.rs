use std::{
    ffi::{c_int, c_void},
    fs::{self, File},
    io::{self, Read, Write},
    path::Path,
    ptr::{self, NonNull},
};

use esp_idf_sys::wolf;

const KEY_DIR: &str = "/data/ssh";
const AUTHORIZED_KEY: &str = "/data/ssh/authorized_keys";
const PENDING_KEY: &str = "/data/ssh/authorized_keys.new";
const BACKUP_KEY: &str = "/data/ssh/authorized_keys.prev";
const HOST_KEY: &str = "/data/ssh/host-p256.der";
const PENDING_HOST_KEY: &str = "/data/ssh/host-p256.tmp";
const PUBLIC_KEY: u8 = wolf::WOLFSSH_USERAUTH_PUBLICKEY as u8;
const PASSWORD: u8 = wolf::WOLFSSH_USERAUTH_PASSWORD as u8;

pub(super) struct AuthorizedKey {
    bytes: [u8; 164],
    len: usize,
}

impl AuthorizedKey {
    pub(super) fn load() -> Result<Self, &'static str> {
        match Self::read_authorized() {
            Ok(key) => Ok(key),
            Err(_) if super::password::configured() => Ok(Self {
                bytes: [0; 164],
                len: 0,
            }),
            Err(error) => Err(error),
        }
    }

    fn read_authorized() -> Result<Self, &'static str> {
        let mut line = [0; 1024];
        let len = match read_key(AUTHORIZED_KEY, &mut line) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                read_key(BACKUP_KEY, &mut line)
            }
            result => result,
        }
        .map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => "missing-key",
            _ => "invalid-key",
        })?;
        Self::parse(&line[..len]).ok_or("invalid-key")
    }

    fn parse(line: &[u8]) -> Option<Self> {
        let end = line
            .iter()
            .position(|byte| matches!(byte, b'\r' | b'\n'))
            .unwrap_or(line.len());
        let (key, trailing) = line.split_at(end);
        if key.is_empty()
            || key.contains(&0)
            || !trailing.iter().all(|byte| matches!(byte, b'\r' | b'\n'))
        {
            return None;
        }
        let mut bytes = [0u8; 164];
        let mut output = bytes.as_mut_ptr();
        let mut len = bytes.len() as u32;
        let mut kind = ptr::null();
        let mut kind_len = 0;
        let result = unsafe {
            wolf::wolfSSH_ReadPublicKey_buffer(
                key.as_ptr(),
                key.len() as u32,
                wolf::WS_FormatTypes_WOLFSSH_FORMAT_SSH as c_int,
                &mut output,
                &mut len,
                &mut kind,
                &mut kind_len,
                ptr::null_mut(),
            )
        };
        if result != wolf::WS_ErrorCodes_WS_SUCCESS
            || len == 0
            || len as usize > bytes.len()
            || !unsafe { supported_kind(kind, kind_len) }
        {
            return None;
        }
        Some(Self {
            bytes,
            len: len as usize,
        })
    }
}

pub(super) fn provision(key_line: &str) -> io::Result<()> {
    let (kind, key) = key_line
        .split_once(' ')
        .ok_or_else(|| io::Error::other("Missing public key"))?;
    if !matches!(kind, "ssh-ed25519" | "ecdsa-sha2-nistp256")
        || key.is_empty()
        || key.len() > 164
        || !key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"+/=".contains(&byte))
        || AuthorizedKey::parse(key_line.as_bytes()).is_none()
    {
        return Err(io::Error::other("Invalid public key"));
    }
    super::storage::mount_data().map_err(|error| io::Error::other(error.to_string()))?;
    fs::create_dir_all(KEY_DIR)?;
    if fs::read_to_string(AUTHORIZED_KEY).is_ok_and(|current| current.trim_end() == key_line) {
        return Ok(());
    }
    let mut pending = File::create(PENDING_KEY)?;
    writeln!(pending, "{key_line}")?;
    pending.sync_all()?;
    drop(pending);
    // FAT rename requires a vacant destination. Keep the last committed key
    // available if power is interrupted between the two rename operations.
    if Path::new(AUTHORIZED_KEY).is_file() {
        let _ = fs::remove_file(BACKUP_KEY);
        fs::rename(AUTHORIZED_KEY, BACKUP_KEY)?;
    }
    match fs::rename(PENDING_KEY, AUTHORIZED_KEY) {
        Ok(()) => {
            let _ = fs::remove_file(BACKUP_KEY);
            Ok(())
        }
        Err(error) => {
            let _ = fs::rename(BACKUP_KEY, AUTHORIZED_KEY);
            Err(error)
        }
    }
}

pub(super) unsafe extern "C" fn allowed_methods(_: *mut wolf::WOLFSSH, _: *mut c_void) -> c_int {
    if super::password::configured() {
        c_int::from(PUBLIC_KEY | PASSWORD)
    } else {
        c_int::from(PUBLIC_KEY)
    }
}

pub(super) unsafe extern "C" fn authenticate(
    method: u8,
    data: *mut wolf::WS_UserAuthData,
    context: *mut c_void,
) -> c_int {
    let failure = wolf::WS_UserAuthResults_WOLFSSH_USERAUTH_FAILURE as c_int;
    if !matches!(method, PUBLIC_KEY | PASSWORD) {
        return failure;
    }
    // wolfSSH holds the packet buffers through this callback. The listener
    // retains the authorized key until the connection has been freed.
    let (Some(data), Some(key)) = (unsafe { data.as_ref() }, unsafe {
        context.cast::<AuthorizedKey>().as_ref()
    }) else {
        return failure;
    };
    if !unsafe { field_is(data.username, data.usernameSz, b"mintley") } {
        return failure;
    }
    if method == PASSWORD {
        let offered = unsafe { &data.sf.password };
        let len = offered.passwordSz as usize;
        if offered.password.is_null()
            || !(1..=mintley::os::password::MAX_PASSWORD).contains(&len)
            || offered.hasNewPassword != 0
        {
            return failure;
        }
        // The wolfSSH packet remains valid only during this callback.
        let input = unsafe { std::slice::from_raw_parts(offered.password, len) };
        return if super::password::login(input) {
            wolf::WS_UserAuthResults_WOLFSSH_USERAUTH_SUCCESS as c_int
        } else {
            failure
        };
    }
    let offered = unsafe { &data.sf.publicKey };
    if key.len != 0
        && unsafe { supported_kind(offered.publicKeyType, offered.publicKeyTypeSz) }
        && unsafe {
            field_is(
                offered.publicKey,
                offered.publicKeySz,
                &key.bytes[..key.len],
            )
        }
    {
        // wolfSSH checks the signature after the offered key is authorized.
        wolf::WS_UserAuthResults_WOLFSSH_USERAUTH_SUCCESS as c_int
    } else {
        failure
    }
}

unsafe fn field_is(data: *const u8, len: u32, expected: &[u8]) -> bool {
    !data.is_null()
        && len as usize == expected.len()
        && unsafe { std::slice::from_raw_parts(data, len as usize) } == expected
}

unsafe fn supported_kind(data: *const u8, len: u32) -> bool {
    unsafe { field_is(data, len, b"ssh-ed25519") || field_is(data, len, b"ecdsa-sha2-nistp256") }
}

pub(super) fn load_host_key(context: NonNull<wolf::WOLFSSH_CTX>) -> io::Result<()> {
    // Password-only setup does not pass through public-key provisioning.
    fs::create_dir_all(KEY_DIR)?;
    let mut key = HostKey([0; 512]);
    let (len, new) = match read_key(HOST_KEY, &mut key.0) {
        Ok(len) => (len, false),
        Err(error) if error.kind() == io::ErrorKind::NotFound => (generate(&mut key.0)?, true),
        Err(error) => return Err(error),
    };
    let result = unsafe {
        wolf::wolfSSH_CTX_UsePrivateKey_buffer(
            context.as_ptr(),
            key.0.as_ptr(),
            len as u32,
            wolf::WS_FormatTypes_WOLFSSH_FORMAT_ASN1 as c_int,
        )
    };
    if result != wolf::WS_ErrorCodes_WS_SUCCESS {
        return Err(io::Error::other("Invalid host key"));
    }
    if new {
        let mut file = File::create(PENDING_HOST_KEY)?;
        file.write_all(&key.0[..len])?;
        file.sync_all()?;
        drop(file);
        fs::rename(PENDING_HOST_KEY, HOST_KEY)?;
    }
    Ok(())
}

struct HostKey([u8; 512]);

impl Drop for HostKey {
    fn drop(&mut self) {
        for byte in &mut self.0 {
            unsafe { ptr::write_volatile(byte, 0) };
        }
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    }
}

fn read_key(path: &str, output: &mut [u8]) -> io::Result<usize> {
    let mut file = File::open(path)?;
    let mut len = 0;
    while len < output.len() {
        let count = file.read(&mut output[len..])?;
        if count == 0 && len > 0 {
            return Ok(len);
        }
        if count == 0 {
            break;
        }
        len += count;
    }
    Err(io::Error::other("Invalid key size"))
}

fn generate(output: &mut [u8]) -> io::Result<usize> {
    let rng = NonNull::new(unsafe { wolf::wc_rng_new(ptr::null_mut(), 0, ptr::null_mut()) })
        .ok_or_else(|| io::Error::other("Could not initialize host key RNG"))?;
    let result = if let Some(key) = NonNull::new(unsafe { wolf::wc_ecc_key_new(ptr::null_mut()) }) {
        let status = unsafe {
            wolf::wc_ecc_make_key_ex(
                rng.as_ptr(),
                32,
                key.as_ptr(),
                wolf::ecc_curve_ids_ECC_SECP256R1 as c_int,
            )
        };
        let result = if status == 0 {
            unsafe { wolf::wc_EccKeyToDer(key.as_ptr(), output.as_mut_ptr(), output.len() as u32) }
        } else {
            status
        };
        unsafe { wolf::wc_ecc_key_free(key.as_ptr()) };
        result
    } else {
        -1
    };
    unsafe { wolf::wc_rng_free(rng.as_ptr()) };
    if result > 0 && result as usize <= output.len() {
        Ok(result as usize)
    } else {
        Err(io::Error::other("Could not generate host key"))
    }
}
