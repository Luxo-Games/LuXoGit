//! Fetch a per-profile key once, off the UI thread. The desktop's persistent
//! Secret Service collection holds the key. Drafts never go through D-Bus.
use chacha20poly1305::{
    XChaCha20Poly1305,
    aead::{Aead, KeyInit, Payload},
};
use secret_service::{EncryptionType, blocking::SecretService};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, io, path::Path};
use zeroize::Zeroizing;

pub(super) struct Protection(XChaCha20Poly1305);

fn unavailable() -> io::Error {
    io::Error::other(
        "Unlock your original Secret Service keyring and retry. New drafts are only in memory.",
    )
}

impl Protection {
    pub fn open(dir: &Path, existing: bool) -> io::Result<Self> {
        // Unit tests must never touch a developer's personal keyring.
        #[cfg(test)]
        if std::env::var_os("LUXOGIT_TEST_KEYRING").is_none() {
            static KEY: std::sync::LazyLock<[u8; 32]> = std::sync::LazyLock::new(|| {
                let mut key = [0; 32];
                getrandom::fill(&mut key).unwrap();
                key
            });
            return Ok(Self(XChaCha20Poly1305::new((&*KEY).into())));
        }
        let profile = format!("{:x}", Sha256::digest(dir.as_os_str().as_encoded_bytes()));
        let service = SecretService::connect(EncryptionType::Dh).map_err(|_| unavailable())?;
        let attributes = HashMap::from([
            ("application", "LuXoGit"),
            ("purpose", "commit-drafts-v1"),
            ("profile", profile.as_str()),
        ]);
        let items = service
            .search_items(attributes.clone())
            .map_err(|_| unavailable())?;
        if !items.locked.is_empty() {
            return Err(unavailable());
        }
        // The profile write lock serializes first use across windows. Never
        // replace a missing key if the profile already has encrypted drafts.
        let key = match items.unlocked.as_slice() {
            [item] => Zeroizing::new(item.get_secret().map_err(|_| unavailable())?),
            [] if !existing => {
                let collection = service
                    .get_default_collection()
                    .map_err(|_| unavailable())?;
                collection.ensure_unlocked().map_err(|_| unavailable())?;
                let mut key = Zeroizing::new(vec![0; 32]);
                getrandom::fill(&mut key).map_err(io::Error::other)?;
                let item = collection
                    .create_item(
                        "LuXoGit commit drafts",
                        attributes,
                        &key,
                        false,
                        "application/octet-stream",
                    )
                    .map_err(|_| unavailable())?;
                let saved = Zeroizing::new(item.get_secret().map_err(|_| unavailable())?);
                if saved != key {
                    return Err(unavailable());
                }
                key
            }
            _ => return Err(unavailable()),
        };
        Ok(Self(
            XChaCha20Poly1305::new_from_slice(&key).map_err(|_| unavailable())?,
        ))
    }

    pub fn seal(&self, name: &[u8], data: &[u8]) -> io::Result<Vec<u8>> {
        let mut nonce = [0; 24];
        getrandom::fill(&mut nonce).map_err(io::Error::other)?;
        let ciphertext = self
            .0
            .encrypt(
                (&nonce).into(),
                Payload {
                    msg: data,
                    aad: name,
                },
            )
            .map_err(|_| io::Error::other("Could not encrypt this draft."))?;
        let mut bytes = nonce.to_vec();
        bytes.extend_from_slice(&ciphertext);
        Ok(bytes)
    }

    pub fn unseal(&self, name: &[u8], data: &[u8]) -> io::Result<Vec<u8>> {
        let Some((nonce, ciphertext)) = data.split_first_chunk::<24>() else {
            return Err(io::Error::other("Incomplete encrypted draft."));
        };
        self.0
            .decrypt(
                nonce.into(),
                Payload {
                    msg: ciphertext,
                    aad: name,
                },
            )
            .map_err(|_| {
                io::Error::other(
                    "Could not verify this draft. Check your original keyring and worktree.",
                )
            })
    }
}

#[cfg(test)]
#[test]
fn missing_key_never_replaces_existing_encrypted_drafts() {
    // In CI this runs inside a disposable D-Bus session with its own keyring.
    if std::env::var_os("LUXOGIT_TEST_KEYRING").is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    assert!(Protection::open(dir.path(), true).is_err());
    assert!(Protection::open(dir.path(), true).is_err());
    let first = Protection::open(dir.path(), false).unwrap();
    let bytes = first.seal(b"one", b"confidential").unwrap();
    let again = Protection::open(dir.path(), true).unwrap();
    assert_eq!(again.unseal(b"one", &bytes).unwrap(), b"confidential");
    let other = tempfile::tempdir().unwrap();
    let unrelated = Protection::open(other.path(), false).unwrap();
    assert!(unrelated.unseal(b"one", &bytes).is_err());
}
