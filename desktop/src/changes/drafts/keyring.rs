//! Fetch a per-profile key once, off the UI thread. The desktop's persistent
//! keyring holds just the key. Commit messages always stay local to LuXoGit.
use chacha20poly1305::{
    XChaCha20Poly1305,
    aead::{Aead, KeyInit, Payload},
};
use sha2::{Digest, Sha256};
use std::{io, path::Path};

#[cfg(target_os = "linux")]
use super::linux as backend;
#[cfg(target_os = "macos")]
use super::macos as backend;

pub(super) struct Protection(XChaCha20Poly1305);

impl Protection {
    pub fn open(dir: &Path, existing: bool) -> io::Result<Self> {
        let profile = format!("{:x}", Sha256::digest(dir.as_os_str().as_encoded_bytes()));
        // Use an isolated key in tests. Linux CI explicitly opts into a
        // disposable Secret Service session. Mac tests never query Keychain.
        #[cfg(test)]
        if cfg!(target_os = "macos") || std::env::var_os("LUXOGIT_TEST_KEYRING").is_none() {
            static SEED: std::sync::LazyLock<[u8; 32]> = std::sync::LazyLock::new(|| {
                let mut seed = [0; 32];
                getrandom::fill(&mut seed).unwrap();
                seed
            });
            let key = Sha256::new()
                .chain_update(*SEED)
                .chain_update(profile)
                .finalize();
            return Ok(Self(XChaCha20Poly1305::new_from_slice(&key).unwrap()));
        }
        let key = backend::key(&profile, existing)?;
        Ok(Self(XChaCha20Poly1305::new_from_slice(&key).map_err(
            |_| io::Error::other("Invalid commit draft key."),
        )?))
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

#[test]
fn protected_drafts_are_specific_to_the_profile_and_worktree() {
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    let key = Protection::open(first.path(), false).unwrap();
    let data = key.seal(b"one", b"confidential").unwrap();
    let reopened = Protection::open(first.path(), true).unwrap();
    assert_eq!(reopened.unseal(b"one", &data).unwrap(), b"confidential");
    assert!(reopened.unseal(b"another", &data).is_err());
    let unrelated = Protection::open(second.path(), false).unwrap();
    assert!(unrelated.unseal(b"one", &data).is_err());
}
