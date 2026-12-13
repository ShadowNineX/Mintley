#ifndef MINTLEY_WOLF_USER_SETTINGS_H
#define MINTLEY_WOLF_USER_SETTINGS_H

/* Only the SSH transport uses this target-private configuration. */
#define WOLFCRYPT_ONLY
#define WOLFSSL_WOLFSSH
#define WOLFSSL_SMALL_STACK
#define WOLFSSL_SP_MATH
#define WOLFSSL_HAVE_SP_ECC
#define WOLFSSL_SP_SMALL
#define HAVE_ECC
#define ECC_USER_CURVES
#define HAVE_ECC256
#define ECC_TIMING_RESISTANT
#define HAVE_CURVE25519
#define HAVE_ED25519
#define WOLFSSL_ED25519_STREAMING_VERIFY
#define WOLFSSL_SHA512
#define HAVE_AESGCM
#define WOLFSSL_AES_COUNTER
#define NO_RSA
#define NO_DH
#define NO_DSA
#define NO_DES3
#define NO_MD4
#define NO_MD5
#define NO_PWDBASED
#define NO_ASN_TIME
#define NO_WRITEV

#define CUSTOM_RAND_GENERATE_BLOCK mintley_wolf_random
extern int mintley_wolf_random(unsigned char *buffer, unsigned int size);

#define WOLFSSH_TERM
#define WOLFSSH_SFTP
#define NO_WOLFSSH_CLIENT
#define WOLFSSH_NO_UTIMES
#ifdef ESP_PLATFORM
/* The selected ESP VFS FAT volume does not support links or lstat. */
#define WOLFSSH_NO_SYMLINK_CHECK
#define lstat stat
#define chown mintley_sftp_chown
#define fchown mintley_sftp_fchown
#define fchmod mintley_sftp_fchmod
#endif

#endif
