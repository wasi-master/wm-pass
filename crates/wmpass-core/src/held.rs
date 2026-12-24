//! A change a lock came before it could be saved.
//!
//! Locking never waits for a save that fails or hangs. What was not saved is sealed instead, kept
//! on this device, and merged back in at the next unlock. A held copy looks like random bytes
//! under a random name: it says neither which vault file beside it is the real one nor what is in
//! it. A copy of a nested or shared vault is sealed for the vault around it, whose password is the
//! one typed next.

use zeroize::Zeroizing;

use crate::crypto;
use crate::format::VaultKey;
use crate::{Error, Result};

const INFO_NAME: &str = "wmpass/held-name/v1";
const INFO_SEAL: &str = "wmpass/held/v1";
const KEY_LEN: usize = 32;

/// A vault as it stood, with the key it opens with. That may not be the key of the file on disk,
/// when a change of key is what could not be saved.
pub(crate) struct Copy {
    pub key: VaultKey,
    pub file: Vec<u8>,
}

/// What the copies held for the vault under `door` are called, for telling them from others'. `of`
/// is the file name of a vault nested in it, or empty for that vault itself.
pub fn name(door: &VaultKey, of: &str) -> Result<String> {
    let name = crypto::hkdf(&door.0[..], of.as_bytes(), INFO_NAME)?;
    Ok(name.iter().take(16).map(|b| format!("{b:02x}")).collect())
}

pub(crate) fn seal(door: &VaultKey, of: &str, copy: &Copy) -> Result<Vec<u8>> {
    let mut plain = Zeroizing::new(Vec::with_capacity(KEY_LEN + copy.file.len()));
    plain.extend_from_slice(&copy.key.0[..]);
    plain.extend_from_slice(&copy.file);
    let key = crypto::hkdf(&door.0[..], of.as_bytes(), INFO_SEAL)?;
    crypto::seal(&key, &plain, of.as_bytes())
}

pub(crate) fn open(door: &VaultKey, of: &str, sealed: &[u8]) -> Result<Copy> {
    let key = crypto::hkdf(&door.0[..], of.as_bytes(), INFO_SEAL)?;
    let plain = crypto::open(&key, sealed, of.as_bytes()).ok_or(Error::Integrity)?;
    let (raw, file) = plain.split_at_checked(KEY_LEN).ok_or(Error::Integrity)?;
    let raw: [u8; KEY_LEN] = raw.try_into().map_err(|_| Error::Integrity)?;
    Ok(Copy { key: VaultKey::from_bytes(raw), file: file.to_vec() })
}

/// Seals a held copy again under the new key of the vault around it, which got one while the copy
/// waited.
pub fn move_to(from: &VaultKey, to: &VaultKey, of: &str, sealed: &[u8]) -> Result<Vec<u8>> {
    seal(to, of, &open(from, of, sealed)?)
}
