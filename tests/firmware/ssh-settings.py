"""Exercise the SSH switch with disposable virtual flash.

The default test uses no credentials. Opt-in --auth tests isolated loopback
with synthetic in-memory passwords; --cancel runs its cancellation case alone;
--offline tests the coordinator with fakes.
"""
import asyncio
import importlib.util
from pathlib import Path
import socket
import tempfile

spec = importlib.util.spec_from_file_location("smoke_apps", Path(__file__).with_name("smoke-apps.py"))
smoke = importlib.util.module_from_spec(spec)
spec.loader.exec_module(smoke)


async def expect_state(console, state):
    await console.expect(f"MINTLEY SSH_STATE {state}", timeout=30)


async def main():
    with tempfile.TemporaryDirectory(prefix="mintley-ssh-settings-") as temporary:
        state = Path(temporary) / "nvs.bin"
        async with smoke.emulator(state, "ssh-settings") as console:
            # The worker is not running on a fresh boot.
            await console.send("~ssh-state")
            await expect_state(console, "off")
            assert not any(line.startswith("MINTLEY SSH READY") for line in console.recent)

            # Settings cannot start an unauthenticated listener.
            await console.send("~ssh-on")
            await expect_state(console, "starting")
            await expect_state(console, "setup")
            assert not any(line.startswith("MINTLEY SSH READY") for line in console.recent)
            await console.send("~ssh-off")
            await expect_state(console, "off")

            # The existing trusted-console start and stop remain available.
            await console.send("~ssh-start")
            await expect_state(console, "starting")
            await expect_state(console, "setup")
            await console.send("~ssh-stop")
            await expect_state(console, "off")

        # A reboot does not restore the transient on switch.
        async with smoke.emulator(state, "ssh-settings-reboot") as console:
            await console.send("~ssh-state")
            await expect_state(console, "off")
            assert not any(line.startswith("MINTLEY SSH READY") for line in console.recent)

        # --ssh-port remains an explicit launch request; without credentials it
        # reaches setup and never starts an unauthenticated listener.
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        async with smoke.emulator(state, "ssh-settings-port", "--ssh-port", str(port)) as console:
            await expect_state(console, "starting")
            await expect_state(console, "setup")
            assert not any(line.startswith("MINTLEY SSH READY") for line in console.recent)
    print("SSH switch, missing-credential failure and reboot default passed.")


# Compile the actual ESP password coordinator on the host with fake clock,
# verifier, storage and RNG adapters. This tests cancellation ordering without
# credentials, a device, the emulator, external crates or filesystem secrets.
def offline_integration():
    import subprocess
    coordinator = (Path(__file__).resolve().parents[2] / "src/os/esp/services/ssh/password.rs").as_posix()
    harness = r'''
extern crate self as mintley;
extern crate self as esp_idf_sys;
use std::sync::atomic::{AtomicBool,AtomicU8,Ordering};
static VALUE:AtomicU8=AtomicU8::new(0);
static BLOCK:AtomicBool=AtomicBool::new(false);
static ENTERED:AtomicBool=AtomicBool::new(false);
pub unsafe fn esp_timer_get_time()->i64 {0}
pub mod wolf {
    use std::ffi::c_void;
    pub unsafe fn wc_rng_new(_: *mut c_void,_: i32,_: *mut c_void)->*mut c_void {std::ptr::dangling_mut()}
    pub unsafe fn wc_RNG_GenerateBlock(_: *mut c_void,_: *mut u8,_: u32)->i32 {0}
    pub unsafe fn wc_rng_free(_: *mut c_void) {}
}
pub mod drivers {pub trait MonotonicClock {fn now_ms(&self)->u64;}}
pub mod os {
    use std::io;
    pub struct Preferences;
    pub struct Key;
    impl Preferences {pub fn open(_: &str)->io::Result<Self>{Ok(Self)} pub fn key(&self,_:&str)->Key{Key}}
    impl Key {
        pub fn get(&self)->io::Result<Option<password::Verifier>>{let v=crate::VALUE.load(std::sync::atomic::Ordering::SeqCst);Ok((v!=0).then_some(password::Verifier(v)))}
        pub fn set(&self,v:password::Verifier)->io::Result<password::Verifier>{crate::VALUE.store(v.0,std::sync::atomic::Ordering::SeqCst);Ok(v)}
    }
    pub mod password {
        use crate::drivers::MonotonicClock;
        use std::sync::atomic::Ordering;
        pub struct Verifier(pub u8);
        impl Verifier {
            pub fn new(input:&[u8],_: [u8;16])->Option<Self>{
                if crate::BLOCK.load(Ordering::SeqCst) {crate::ENTERED.store(true,Ordering::SeqCst);while crate::BLOCK.load(Ordering::SeqCst){std::thread::yield_now();}}
                input.first().copied().map(Self)
            }
            pub fn verify(&self,input:&[u8])->bool{input.first()==Some(&self.0)}
        }
        pub struct Enrollment<C>{_clock:C,pending:bool}
        impl<C:MonotonicClock> Enrollment<C> {
            pub const fn new(clock:C)->Self{Self{_clock:clock,pending:false}}
            pub fn begin(&mut self,_:[u8;32]){self.pending=true;}
            pub fn pending(&self)->bool{self.pending}
            pub fn clear(&mut self){self.pending=false;}
            pub fn attempt(&mut self,_:&[u8])->bool{let was=self.pending;self.pending=false;was}
        }
    }
}
mod reports {
    use std::sync::atomic::{AtomicU8, Ordering};
    pub enum Event { SshSetupDone }
    pub static COMPLETIONS: AtomicU8 = AtomicU8::new(0);
    pub fn publish(Event::SshSetupDone: Event) {
        COMPLETIONS.fetch_add(1, Ordering::SeqCst);
    }
}
mod ssh {
    pub fn active()->bool{false}
    pub fn set_enabled(_:bool,_:bool){}
    pub mod transport {use std::sync::atomic::{AtomicBool,Ordering}; pub static STOP:AtomicBool=AtomicBool::new(false); pub fn stopping()->bool{STOP.load(Ordering::SeqCst)}}
    #[path="COORDINATOR_PATH"] mod password;
    #[test]
    fn cancel_during_derivation_preserves_previous_verifier() {
        use std::sync::atomic::Ordering;
        use crate::reports::COMPLETIONS;
        let completions=COMPLETIONS.load(Ordering::SeqCst);
        crate::VALUE.store(1,Ordering::SeqCst);
        assert!(password::begin([0;32]));
        assert!(password::login(&[1]));
        assert_eq!(COMPLETIONS.load(Ordering::SeqCst),completions+1);
        assert!(password::take_setup_login());
        let generation=password::generation();
        crate::BLOCK.store(true,Ordering::SeqCst);
        let worker=std::thread::spawn(move||password::change(&[2],generation,true));
        while !crate::ENTERED.load(Ordering::SeqCst){std::thread::yield_now();}
        password::stop_setup(||transport::STOP.store(true,Ordering::SeqCst));
        crate::BLOCK.store(false,Ordering::SeqCst);
        assert!(worker.join().unwrap().is_err());
        assert_eq!(crate::VALUE.load(Ordering::SeqCst),1);
        assert!(!password::take_setup_login());
        assert_eq!(COMPLETIONS.load(Ordering::SeqCst),completions+1);
    }
    #[test]
    fn successful_change_then_stale_change_cannot_replace_it() {
        use std::sync::atomic::Ordering;
        transport::STOP.store(false,Ordering::SeqCst);
        let expected=password::generation();
        password::change(&[3],expected,false).unwrap();
        assert!(password::change(&[4],expected,false).is_err());
        assert_eq!(crate::VALUE.load(Ordering::SeqCst),3);
    }
}
'''.replace("COORDINATOR_PATH", coordinator)
    with tempfile.TemporaryDirectory(prefix="mintley-ssh-offline-") as temporary:
        source = Path(temporary) / "test.rs"
        executable = Path(temporary) / "test"
        source.write_text(harness)
        subprocess.run(["rustc", "--edition=2024", "--test", str(source), "-o", str(executable)], check=True)
        subprocess.run([str(executable), "--test-threads=1"], check=True)


async def auth_integration(cancel_only=False):
    import hashlib
    import os
    import secrets
    import contextlib
    import signal
    children = set()

    async def until(stream, marker, timeout=300):
        try:
            return await asyncio.wait_for(stream.readuntil(marker), timeout)
        except (asyncio.IncompleteReadError, asyncio.LimitOverrunError, asyncio.TimeoutError):
            raise AssertionError("Timed out waiting for fixture stage: " + marker.decode("ascii")) from None

    async def send(stream, data):
        stream.write(data)
        await stream.drain()

    async def ssh(port, password, helper):
        env = dict(os.environ, SSH_ASKPASS=str(helper), SSH_ASKPASS_REQUIRE="force",
                   DISPLAY=":0", MINTLEY_TEST_PASSWORD=password)
        child = await asyncio.create_subprocess_exec(
            "ssh", "-tt", "-F", "/dev/null", "-o", "UserKnownHostsFile=/dev/null",
            "-o", "GlobalKnownHostsFile=/dev/null", "-o", "StrictHostKeyChecking=no",
            "-o", "PubkeyAuthentication=no", "-o", "PreferredAuthentications=password",
            "-o", "NumberOfPasswordPrompts=1", "-o", "ConnectTimeout=300",
            "-o", "LogLevel=ERROR", "-p", str(port), "mintley@127.0.0.1",
            stdin=asyncio.subprocess.PIPE, stdout=asyncio.subprocess.PIPE,
            stderr=asyncio.subprocess.DEVNULL, env=env, start_new_session=True)
        children.add(child)
        return child

    async def closed(process):
        with contextlib.suppress(asyncio.TimeoutError):
            await asyncio.wait_for(process.wait(), 300)
        if process.returncode is None:
            process.kill()
            await process.wait()
            raise AssertionError("SSH child did not exit")
        children.discard(process)
        return process.returncode

    async def reject(port, password, helper):
        child = await ssh(port, password, helper)
        assert await closed(child) != 0

    async def boot(path, port):
        process = await asyncio.create_subprocess_exec(
            "bash", str(smoke.RUNNER), "--timeout", "1800s", "--wifi", "--net",
            f"user,net=10.0.2.0/24,hostfwd=tcp:127.0.0.1:{port}-:22",
            stdin=asyncio.subprocess.PIPE, stdout=asyncio.subprocess.PIPE,
            stderr=asyncio.subprocess.DEVNULL,
            env={**os.environ, "MINTLEY_ESP_STATE": str(path)}, start_new_session=True)
        try:
            await until(process.stdout, b"MINTLEY READY")
            await until(process.stdout, b"MINTLEY RADIO WIFI STATE connected")
            return process
        except BaseException:
            await terminate(process)
            raise

    async def terminate(process):
        if process.returncode is None:
            with contextlib.suppress(ProcessLookupError):
                os.killpg(process.pid, signal.SIGTERM)
            await process.wait()

    def allocate_port():
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            return sock.getsockname()[1]

    def random_code():
        return "".join(secrets.choice("ABCDEFGHJKLMNPQRSTUVWXYZ23456789") for _ in range(16))

    async def issue_setup(process, code):
        digest = hashlib.sha256(code.encode("ascii")).hexdigest().encode("ascii")
        await send(process.stdin, b"~ssh-setup " + digest + b"\n")
        async def wait_ready():
            while line := await process.stdout.readline():
                if b"MINTLEY SSH READY 22" in line:
                    return
                if b"MINTLEY SSH ERROR" in line:
                    for reason in (b"missing-key", b"invalid-key", b"host-key-directory", b"host-key-read", b"host-key-generate", b"host-key-parse", b"host-key-save", b"host-key", b"listen", b"init", b"context", b"channel", b"start", b"asleep"):
                        if line.strip().endswith(reason):
                            raise AssertionError("SSH setup error: " + reason.decode("ascii"))
                    raise AssertionError("SSH setup reported an unknown startup error")
                if b"MINTLEY SSH_SETUP_DONE" in line:
                    raise AssertionError("SSH setup was cleared before the listener became ready")
                if b"MINTLEY SSH_STATE failed" in line:
                    raise AssertionError("SSH setup entered the failed state")
            raise AssertionError("Emulator exited before SSH setup was ready")
        try:
            await asyncio.wait_for(wait_ready(), 180)
        except asyncio.TimeoutError:
            raise AssertionError("Emulator did not start the SSH setup listener") from None

    async def finish(process):
        await send(process.stdin, b"q\n")
        await until(process.stdout, b"MINTLEY EXIT")
        assert await closed(process) == 0

    with tempfile.TemporaryDirectory(prefix="mintley-ssh-auth-") as temporary:
        root = Path(temporary)
        helper = root / "askpass"
        helper.write_text('#!/bin/sh\nprintf "%s\\n" "$MINTLEY_TEST_PASSWORD"\n')
        helper.chmod(0o700)
        if not cancel_only:
            port = allocate_port()
            print("Starting isolated SSH setup fixture.", flush=True)
            process = await boot(root / "first.bin", port)
            try:
                print("Enabling one-time setup.", flush=True)
                code, first, second, mismatch = random_code(), secrets.token_hex(18), secrets.token_hex(18), secrets.token_hex(18)
                await issue_setup(process, code)
                print("Authenticating one-time setup.", flush=True)
                child = await ssh(port, code, helper)
                await until(child.stdout, b"New password (15-96 printable ASCII bytes): ")
                print("Setup login accepted; setting a password.", flush=True)
                await send(child.stdin, first.encode() + b"\n")
                await until(child.stdout, b"Confirm new password: ")
                await send(child.stdin, first.encode() + b"\n")
                output = await until(child.stdout, b"Reconnect with the new password.")
                print("Initial password saved; checking replay.", flush=True)
                assert first.encode() not in output and code.encode() not in output
                await closed(child)
                await reject(port, code, helper)
                print("Checking password replacement.", flush=True)
                await asyncio.sleep(2.2)
                child = await ssh(port, first, helper)
                await until(child.stdout, b"mintley> ")
                print("Saved password accepted; testing interactive change.", flush=True)
                await send(child.stdin, b"passwd\n")
                await until(child.stdout, b"Current password: ")
                await send(child.stdin, first.encode() + b"\n")
                await until(child.stdout, b"New password (15-96 printable ASCII bytes): ")
                await send(child.stdin, second.encode() + b"\n")
                await until(child.stdout, b"Confirm new password: ")
                await send(child.stdin, mismatch.encode() + b"\n")
                await until(child.stdout, b"Password not changed.")
                print("Mismatched confirmation rejected.", flush=True)
                await until(child.stdout, b"mintley> ")
                await send(child.stdin, b"passwd\n")
                await until(child.stdout, b"Current password: ")
                await send(child.stdin, first.encode() + b"\n")
                await until(child.stdout, b"New password (15-96 printable ASCII bytes): ")
                print("Original password still accepted after cancellation.", flush=True)
                await send(child.stdin, second.encode() + b"\n")
                await until(child.stdout, b"Confirm new password: ")
                await send(child.stdin, second.encode() + b"\n")
                output = await until(child.stdout, b"Password changed.")
                print("Interactive password change saved.", flush=True)
                assert first.encode() not in output and second.encode() not in output
                await until(child.stdout, b"mintley> ")
                await send(child.stdin, b"exit\n")
                await closed(child)
                await reject(port, first, helper)
                print("Old password rejected after replacement.", flush=True)
                await asyncio.sleep(2.2)
                child = await ssh(port, second, helper)
                await until(child.stdout, b"mintley> ")
                print("Replacement password accepted.", flush=True)
                await send(child.stdin, b"exit\n")
                await closed(child)
                await finish(process)
            finally:
                await terminate(process)
                for child in list(children):
                    await terminate(child)
                    children.discard(child)

        port = allocate_port()
        print("Checking cancelled setup.", flush=True)
        process = await boot(root / "cancel.bin", port)
        try:
            code = random_code()
            await issue_setup(process, code)
            child = await ssh(port, code, helper)
            await until(child.stdout, b"New password (15-96 printable ASCII bytes): ")
            await send(child.stdin, b"\x03")
            await closed(child)
            await until(process.stdout, b"MINTLEY SSH_STATE off")
            await reject(port, code, helper)
            code = random_code()
            await issue_setup(process, code)
            await send(process.stdin, b"~ssh-cancel\n")
            await until(process.stdout, b"MINTLEY SSH_STATE off")
            await reject(port, code, helper)
            await finish(process)
        finally:
            await terminate(process)
            for child in list(children):
                await terminate(child)
                children.discard(child)
    print("Isolated setup cancellation check passed." if cancel_only else
          "Isolated setup, password change, replay and cancellation checks passed.")


if __name__ == "__main__":
    import sys
    if sys.argv[1:] == ["--offline"]:
        offline_integration()
    else:
        asyncio.run(auth_integration(cancel_only=sys.argv[1:] == ["--cancel"]) if sys.argv[1:] in (["--auth"], ["--cancel"]) else main())
