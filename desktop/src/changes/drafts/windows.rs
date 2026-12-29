//! Protect each record with the current Windows user account. No key file.
use std::{io, path::Path};
use windows::Win32::{
    Foundation::{HLOCAL, LocalFree},
    Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    },
};
use zeroize::Zeroize;

pub(super) struct Protection;

impl Protection {
    pub fn open(_: &Path, _: bool) -> io::Result<Self> {
        Ok(Self)
    }

    pub fn seal(&self, name: &[u8], data: &[u8]) -> io::Result<Vec<u8>> {
        transform(name, data, true)
    }

    pub fn unseal(&self, name: &[u8], data: &[u8]) -> io::Result<Vec<u8>> {
        transform(name, data, false)
    }
}

fn blob(bytes: &[u8]) -> io::Result<CRYPT_INTEGER_BLOB> {
    Ok(CRYPT_INTEGER_BLOB {
        cbData: bytes
            .len()
            .try_into()
            .map_err(|_| io::Error::other("Draft too large."))?,
        pbData: bytes.as_ptr().cast_mut(),
    })
}

fn transform(name: &[u8], data: &[u8], protect: bool) -> io::Result<Vec<u8>> {
    let input = blob(data)?;
    let entropy = blob(name)?;
    let mut output = CRYPT_INTEGER_BLOB::default();
    let flags = CRYPTPROTECT_UI_FORBIDDEN;
    // SAFETY: DPAPI reads both borrowed blobs only for this call. On success
    // it returns a LocalAlloc buffer, which we copy, wipe and free once.
    unsafe {
        if protect {
            CryptProtectData(&input, None, Some(&entropy), None, None, flags, &mut output)
        } else {
            CryptUnprotectData(&input, None, Some(&entropy), None, None, flags, &mut output)
        }
        .map_err(|_| {
            io::Error::other(
                "Windows could not protect or open this draft. Check the original Windows account.",
            )
        })?;
        if output.pbData.is_null() {
            return Err(io::Error::other("Windows returned an empty draft."));
        }
        let bytes = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let copy = bytes.to_vec();
        bytes.zeroize();
        let _ = LocalFree(Some(HLOCAL(output.pbData.cast())));
        Ok(copy)
    }
}
