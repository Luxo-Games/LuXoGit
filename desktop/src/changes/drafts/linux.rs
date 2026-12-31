//! Fetch a per-profile key from the user's persistent Secret Service collection.
use secret_service::{EncryptionType, blocking::SecretService};
use std::{collections::HashMap, io};
use zeroize::Zeroizing;

fn unavailable() -> io::Error {
    io::Error::other(
        "Unlock your original Secret Service keyring and retry. New drafts are only in memory.",
    )
}

pub(super) fn key(profile: &str, existing: bool) -> io::Result<Zeroizing<Vec<u8>>> {
    let service = SecretService::connect(EncryptionType::Dh).map_err(|_| unavailable())?;
    let attributes = HashMap::from([
        ("application", "LuXoGit"),
        ("purpose", "commit-drafts-v1"),
        ("profile", profile),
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
    Ok(key)
}

#[cfg(test)]
#[test]
fn missing_key_never_replaces_existing_encrypted_drafts() {
    use super::Protection;
    // In CI this runs inside a disposable D-Bus session with its own keyring.
    if std::env::var_os("LUXOGIT_TEST_KEYRING").is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    assert!(Protection::open(dir.path(), true).is_err());
    assert!(Protection::open(dir.path(), true).is_err());
    assert!(Protection::open(dir.path(), false).is_ok());
    assert!(Protection::open(dir.path(), true).is_ok());
}
