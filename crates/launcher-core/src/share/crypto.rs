//! Encryption of shared packs. Every upload gets its own random key
//! (XChaCha20-Poly1305 from the RustCrypto `chacha20poly1305` crate); the key
//! only ever travels inside a gift-wrapped DM, so Blossom servers store bytes
//! they can't read.
//!
//! Blob layout: 24-byte random nonce, then the ciphertext with its 16-byte tag.

use crate::{Error, Result};
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use sha2::Digest as _;

const NONCE: usize = 24;

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).map_err(|e| Error::Other(format!("This computer couldn't make a random key: {e}")))?;
    Ok(b)
}

/// Encrypt `plain` with a new key. Returns (blob, key as hex).
pub fn encrypt(plain: &[u8]) -> Result<(Vec<u8>, String)> {
    let key = random::<32>()?;
    let nonce = random::<NONCE>()?;
    let cipher = XChaCha20Poly1305::new_from_slice(&key).map_err(|_| Error::Other("Bad encryption key.".into()))?;
    let n = XNonce::try_from(&nonce[..]).map_err(|_| Error::Other("Bad nonce.".into()))?;
    let sealed = cipher.encrypt(&n, plain).map_err(|_| Error::Other("Couldn't encrypt the pack.".into()))?;
    let mut blob = Vec::with_capacity(NONCE + sealed.len());
    blob.extend_from_slice(&nonce);
    blob.extend_from_slice(&sealed);
    Ok((blob, hex::encode(key)))
}

/// Decrypt a blob made by [`encrypt`]. Fails when the key is wrong or the blob was changed.
pub fn decrypt(blob: &[u8], key_hex: &str) -> Result<Vec<u8>> {
    let bad = || Error::Other("The pack couldn't be decrypted. It may have been damaged on the way; ask for it to be shared again.".into());
    let key = hex::decode(key_hex.trim()).map_err(|_| bad())?;
    if key.len() != 32 || blob.len() < NONCE + 16 { return Err(bad()); }
    let cipher = XChaCha20Poly1305::new_from_slice(&key).map_err(|_| bad())?;
    let n = XNonce::try_from(&blob[..NONCE]).map_err(|_| bad())?;
    cipher.decrypt(&n, &blob[NONCE..]).map_err(|_| bad())
}

/// SHA-256 as lowercase hex (Blossom names blobs by it).
pub fn sha256_hex(data: &[u8]) -> String { hex::encode(sha2::Sha256::digest(data)) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let (blob, key) = encrypt(b"modrinth.index.json and friends").unwrap();
        assert_eq!(key.len(), 64);
        assert_ne!(&blob[NONCE..NONCE + 8], b"modrinth");
        assert_eq!(decrypt(&blob, &key).unwrap(), b"modrinth.index.json and friends");
    }

    #[test]
    fn every_upload_has_its_own_key_and_nonce() {
        let (a, ka) = encrypt(b"same").unwrap();
        let (b, kb) = encrypt(b"same").unwrap();
        assert_ne!(ka, kb);
        assert_ne!(a, b);
    }

    #[test]
    fn wrong_key_or_tampering_fails() {
        let (mut blob, key) = encrypt(b"pack bytes").unwrap();
        let (_, other) = encrypt(b"x").unwrap();
        assert!(decrypt(&blob, &other).is_err());
        assert!(decrypt(&blob, "not hex").is_err());
        assert!(decrypt(&blob[..10], &key).is_err());
        let last = blob.len() - 1;
        blob[last] ^= 1;
        assert!(decrypt(&blob, &key).is_err());
    }

    #[test]
    fn sha256_is_hex() {
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
