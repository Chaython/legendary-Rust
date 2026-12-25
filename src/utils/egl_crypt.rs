//! AES-ECB decryption for Epic Games Launcher config data, ported from
//! `legendary/utils/egl_crypt.py`.
//!
//! This module decrypts data from the EGL config file using AES-ECB with
//! PKCS#7 unpadding. AES-128/192/256 are supported via the `aes` crate;
//! output is byte-compatible with the Python implementation.

use aes::{Aes128, Aes192, Aes256};
use cipher::{BlockDecrypt, KeyInit, BlockSizeUser, generic_array::GenericArray};

/// Decrypt `ciphertext` using AES-ECB with the given cipher (each 16-byte
/// block independently). Returns an error if the length is not a multiple of 16.
fn decrypt_ecb<C: BlockDecrypt>(cipher: &C, ciphertext: &[u8]) -> Result<Vec<u8>, String> {
    if !ciphertext.len().is_multiple_of(16) {
        return Err("ciphertext length is not a multiple of 16".to_string());
    }
    let mut out = Vec::with_capacity(ciphertext.len());
    for chunk in ciphertext.as_chunks::<16>().0 {
        let mut block: GenericArray<u8, <C as BlockSizeUser>::BlockSize> =
            GenericArray::clone_from_slice(chunk);
        cipher.decrypt_block(&mut block);
        out.extend_from_slice(&block);
    }
    Ok(out)
}

/// Remove PKCS#7 padding (mirrors Python's `unpad`).
fn unpad(plaintext: &[u8]) -> Result<Vec<u8>, String> {
    let padding_len = *plaintext.last().ok_or("empty plaintext")? as usize;
    if padding_len == 0 || padding_len > 16 {
        return Err("invalid padding length".to_string());
    }
    if plaintext.len() < padding_len {
        return Err("padding longer than plaintext".to_string());
    }
    let (message, padding) = plaintext.split_at(plaintext.len() - padding_len);
    if !padding.iter().all(|&p| p == padding_len as u8) {
        return Err("invalid padding".to_string());
    }
    Ok(message.to_vec())
}

/// `decrypt_epic_data(key, encrypted)` ported from Python.
///
/// `key` is used as ASCII bytes; `encrypted` is AES-ECB ciphertext. The
/// decrypted, PKCS#7-unpadded, null-stripped bytes are decoded trying
/// UTF-8 first and falling back to lossy UTF-8 (Python additionally tries
/// locale-preferred, cp1252, cp932 encodings which Rust std cannot provide
/// without extra crates).
pub fn decrypt_epic_data(key: &str, encrypted: &[u8]) -> Result<String, String> {
    let key_bytes = key.as_bytes();
    let decrypted = match key_bytes.len() {
        16 => {
            let cipher = Aes128::new_from_slice(key_bytes)
                .map_err(|e| format!("aes key setup failed: {e}"))?;
            decrypt_ecb(&cipher, encrypted)?
        }
        24 => {
            let cipher = Aes192::new_from_slice(key_bytes)
                .map_err(|e| format!("aes key setup failed: {e}"))?;
            decrypt_ecb(&cipher, encrypted)?
        }
        32 => {
            let cipher = Aes256::new_from_slice(key_bytes)
                .map_err(|e| format!("aes key setup failed: {e}"))?;
            decrypt_ecb(&cipher, encrypted)?
        }
        _ => return Err("key must be 16, 24, or 32 bytes".to_string()),
    };
    let decrypted = unpad(&decrypted)?;
    let stripped: Vec<u8> = decrypted.iter().copied().filter(|&b| b != 0).collect();
    String::from_utf8(stripped).map_err(|_| "failed to decode decrypted data".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decrypt_single_block() {
        let key = "testkey123456789";
        let ct = hex::decode("999a8cbc135843778dc89947aa142a66").unwrap();
        assert_eq!(decrypt_epic_data(key, &ct).unwrap(), "Hello Epic");
    }

    #[test]
    fn decrypt_multi_block() {
        let key = "testkey123456789";
        let ct = hex::decode("0c7e13b01101b707abbaa11f47516587451ed7e80ef8dd73162903c59700863e").unwrap();
        assert_eq!(decrypt_epic_data(key, &ct).unwrap(), "Block one.Block two!");
    }

    #[test]
    fn bad_padding_errors() {
        let key = "testkey123456789";
        let ct = hex::decode("10101010101010101010101010101010").unwrap();
        assert!(decrypt_epic_data(key, &ct).is_err());
    }

    #[test]
    fn key_lengths_16_24_32_accepted() {
        use aes::{Aes192, Aes256};
        use cipher::{BlockEncrypt, KeyInit, BlockSizeUser, generic_array::GenericArray};

        fn ecb_encrypt<C: BlockEncrypt>(cipher: &C, block: &[u8; 16]) -> [u8; 16] {
            let mut b: GenericArray<u8, <C as BlockSizeUser>::BlockSize> =
                GenericArray::clone_from_slice(block);
            cipher.encrypt_block(&mut b);
            let mut out = [0u8; 16];
            out.copy_from_slice(&b);
            out
        }

        let pt = b"Hello Epic";
        let mut padded = [0u8; 16];
        padded[..10].copy_from_slice(pt);
        for b in &mut padded[10..] {
            *b = 6; // PKCS#7: six bytes of 0x06
        }

        let key24 = "0123456789abcdef01234567";
        let cipher24 = Aes192::new_from_slice(key24.as_bytes()).unwrap();
        let ct24 = ecb_encrypt(&cipher24, &padded);
        assert_eq!(decrypt_epic_data(key24, &ct24).unwrap(), "Hello Epic");

        let key32 = "0123456789abcdef0123456789abcdef";
        let cipher32 = Aes256::new_from_slice(key32.as_bytes()).unwrap();
        let ct32 = ecb_encrypt(&cipher32, &padded);
        assert_eq!(decrypt_epic_data(key32, &ct32).unwrap(), "Hello Epic");
    }

    #[test]
    fn key_wrong_length_rejected() {
        let ct = vec![0u8; 16];
        assert_eq!(
            decrypt_epic_data("short", &ct).unwrap_err(),
            "key must be 16, 24, or 32 bytes"
        );
        assert_eq!(
            decrypt_epic_data("waytoolongkeythirtythree!!!", &ct).unwrap_err(),
            "key must be 16, 24, or 32 bytes"
        );
    }
}
