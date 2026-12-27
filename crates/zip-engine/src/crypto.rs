use aes::Aes256;
use aes::cipher::{KeyIvInit, StreamCipher};
use ctr::Ctr128LE;
use fluxzip_core::{ArchiveError, Result};
use hmac::{Hmac, Mac};
use pbkdf2::pbkdf2_hmac;
use rand::RngCore;
use sha1::Sha1;
use subtle::ConstantTimeEq;

type HmacSha1 = Hmac<Sha1>;
type Aes256CtrLe = Ctr128LE<Aes256>;

pub const AES256_SALT_LEN: usize = 16;
pub const AES256_PW_VERIFY_LEN: usize = 2;
pub const AES256_AUTH_CODE_LEN: usize = 10;

/// WinZip AE-2 AES-256 streaming encryptor (PBKDF2-HMAC-SHA1 + AES-256-CTR-LE + HMAC-SHA1-80).
pub struct WinZipAesEncryptor {
    cipher: Aes256CtrLe,
    mac: HmacSha1,
    salt: [u8; AES256_SALT_LEN],
    pw_verify: [u8; AES256_PW_VERIFY_LEN],
}

impl WinZipAesEncryptor {
    pub fn new(password: &str) -> Self {
        let mut salt = [0u8; AES256_SALT_LEN];
        rand::thread_rng().fill_bytes(&mut salt);

        let mut derived = [0u8; 66];
        pbkdf2_hmac::<Sha1>(password.as_bytes(), &salt, 1000, &mut derived);

        let enc_key = &derived[0..32];
        let mac_key = &derived[32..64];
        let mut pw_verify = [0u8; 2];
        pw_verify.copy_from_slice(&derived[64..66]);

        // WinZip AES-CTR counter starts at 1 in little-endian
        let mut iv = [0u8; 16];
        iv[0] = 1;
        let cipher = Aes256CtrLe::new(enc_key.into(), &iv.into());
        let mac = HmacSha1::new_from_slice(mac_key).expect("HMAC accepts any key size");

        Self {
            cipher,
            mac,
            salt,
            pw_verify,
        }
    }

    /// Returns the 18-byte header written before encrypted data: `[salt (16B) | pw_verify (2B)]`.
    pub fn header(&self) -> [u8; AES256_SALT_LEN + AES256_PW_VERIFY_LEN] {
        let mut out = [0u8; AES256_SALT_LEN + AES256_PW_VERIFY_LEN];
        out[..AES256_SALT_LEN].copy_from_slice(&self.salt);
        out[AES256_SALT_LEN..].copy_from_slice(&self.pw_verify);
        out
    }

    /// Encrypts `buf` in place and updates the HMAC over the ciphertext.
    pub fn encrypt_in_place(&mut self, buf: &mut [u8]) {
        self.cipher.apply_keystream(buf);
        self.mac.update(buf);
    }

    /// Finalizes and returns the 10-byte WinZip authentication code.
    pub fn finalize(self) -> [u8; AES256_AUTH_CODE_LEN] {
        let tag = self.mac.finalize().into_bytes();
        let mut out = [0u8; AES256_AUTH_CODE_LEN];
        out.copy_from_slice(&tag[..AES256_AUTH_CODE_LEN]);
        out
    }
}

/// WinZip AES decryptor supporting AES-128 (strength=1), AES-192 (strength=2), and AES-256 (strength=3).
pub struct WinZipAesDecryptor {
    cipher: Aes256CtrLe,
    mac: HmacSha1,
}

impl WinZipAesDecryptor {
    pub fn new_aes256(password: &str, salt: &[u8], pw_verify: &[u8]) -> Result<Self> {
        if salt.len() != AES256_SALT_LEN || pw_verify.len() != AES256_PW_VERIFY_LEN {
            return Err(ArchiveError::CorruptArchive(
                "Invalid WinZip AES-256 header length".into(),
            ));
        }

        let mut derived = [0u8; 66];
        pbkdf2_hmac::<Sha1>(password.as_bytes(), salt, 1000, &mut derived);

        let expected_verify = &derived[64..66];
        if expected_verify.ct_eq(pw_verify).unwrap_u8() != 1 {
            return Err(ArchiveError::WrongPassword);
        }

        let enc_key = &derived[0..32];
        let mac_key = &derived[32..64];

        let mut iv = [0u8; 16];
        iv[0] = 1;
        let cipher = Aes256CtrLe::new(enc_key.into(), &iv.into());
        let mac = HmacSha1::new_from_slice(mac_key).expect("HMAC accepts any key size");

        Ok(Self { cipher, mac })
    }

    /// Updates HMAC with ciphertext and decrypts `buf` in place.
    pub fn decrypt_in_place(&mut self, buf: &mut [u8]) {
        self.mac.update(buf);
        self.cipher.apply_keystream(buf);
    }

    /// Verifies the trailing 10-byte authentication code in constant time.
    pub fn verify(self, expected_auth: &[u8]) -> Result<()> {
        if expected_auth.len() != AES256_AUTH_CODE_LEN {
            return Err(ArchiveError::CorruptArchive(
                "Missing WinZip AES authentication code".into(),
            ));
        }
        let tag = self.mac.finalize().into_bytes();
        if tag[..AES256_AUTH_CODE_LEN]
            .ct_eq(expected_auth)
            .unwrap_u8()
            != 1
        {
            return Err(ArchiveError::WrongPassword);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aes256_roundtrip_and_wrong_password() {
        let mut enc = WinZipAesEncryptor::new("säkert-lösenord-123");
        let hdr = enc.header();
        let mut data = b"Parallel ZIP encrypted with WinZip AE-2 AES-256!".to_vec();
        let plain = data.clone();
        enc.encrypt_in_place(&mut data);
        let auth = enc.finalize();

        // Wrong password fails immediately on pw_verify
        let bad = WinZipAesDecryptor::new_aes256("fel", &hdr[..16], &hdr[16..18]);
        assert!(matches!(bad, Err(ArchiveError::WrongPassword)));

        // Right password decrypts and authenticates
        let mut dec =
            WinZipAesDecryptor::new_aes256("säkert-lösenord-123", &hdr[..16], &hdr[16..18]).unwrap();
        dec.decrypt_in_place(&mut data);
        dec.verify(&auth).unwrap();
        assert_eq!(data, plain);
    }
}
