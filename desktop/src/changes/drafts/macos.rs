//! An ad-hoc-signed Preview has no team entitlement. Use a generic password
//! in the user's default file-based Keychain. macOS can ask for access again
//! when a replacement app has a different signature.
use std::io;
use zeroize::Zeroizing;

type Key = Zeroizing<Vec<u8>>;

fn unavailable() -> io::Error {
    io::Error::other(
        "Check access to your original macOS Keychain and retry. New drafts are only in memory.",
    )
}

#[cfg(target_os = "macos")]
pub(super) fn key(profile: &str, existing: bool) -> io::Result<Key> {
    use security_framework::os::macos::keychain::SecKeychain;
    use security_framework_sys::base::errSecItemNotFound;

    const SERVICE: &str = "LuXoGit commit drafts v1";
    let keychain = SecKeychain::default().map_err(|_| unavailable())?;
    read_or_create(
        existing,
        || match keychain.find_generic_password(SERVICE, profile) {
            Ok((bytes, _)) => Ok(Some(Zeroizing::new(bytes.to_vec()))),
            Err(error) if error.code() == errSecItemNotFound => Ok(None),
            Err(_) => Err(unavailable()),
        },
        |bytes| {
            // Add only. A concurrent item or denied request must never
            // replace the key for an existing profile.
            keychain
                .add_generic_password(SERVICE, profile, bytes)
                .map_err(|_| unavailable())
        },
    )
}

fn read_or_create(
    existing: bool,
    mut read: impl FnMut() -> io::Result<Option<Key>>,
    add: impl FnOnce(&[u8]) -> io::Result<()>,
) -> io::Result<Key> {
    match read()? {
        Some(key) if key.len() == 32 => Ok(key),
        None if !existing => {
            let mut key = Zeroizing::new(vec![0; 32]);
            getrandom::fill(&mut key).map_err(io::Error::other)?;
            add(&key)?;
            if read()?.as_ref() != Some(&key) {
                return Err(unavailable());
            }
            Ok(key)
        }
        _ => Err(unavailable()),
    }
}

#[cfg(test)]
pub(super) fn denied_existing_key() -> io::Error {
    read_or_create(
        true,
        || Err(unavailable()),
        |_| panic!("denied access must never replace a key"),
    )
    .unwrap_err()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn only_a_new_profile_can_create_a_missing_key() {
        let store = RefCell::new(None);
        let read = || Ok(store.borrow().clone());
        let add = |bytes: &[u8]| {
            assert!(
                store
                    .replace(Some(Zeroizing::new(bytes.to_vec())))
                    .is_none()
            );
            Ok(())
        };
        assert!(read_or_create(true, read, add).is_err());
        assert!(store.borrow().is_none());
        let first = read_or_create(false, read, add).unwrap();
        assert_eq!(first.len(), 32);
        assert!(first == read_or_create(true, read, add).unwrap());
        assert!(first == read_or_create(false, read, add).unwrap());
    }

    #[test]
    fn denied_or_invalid_keychain_access_never_replaces_a_key() {
        let no_add = |_: &[u8]| panic!("unexpected write");
        for existing in [false, true] {
            let denied = read_or_create(existing, || Err(unavailable()), no_add).unwrap_err();
            assert!(denied.to_string().contains("only in memory"));
            let malformed = || Ok(Some(Zeroizing::new(vec![1; 31])));
            assert!(read_or_create(existing, malformed, no_add).is_err());
        }
        assert!(read_or_create(false, || Ok(None), |_| Err(unavailable())).is_err());
        assert!(read_or_create(false, || Ok(None), |_| Ok(())).is_err());
        let mut responses = [None, Some(Zeroizing::new(vec![0; 32]))].into_iter();
        assert!(read_or_create(false, || Ok(responses.next().unwrap()), |_| Ok(())).is_err());
    }
}
