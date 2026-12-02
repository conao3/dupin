use dupin_storage::{DeviceId, VaultKey};

use crate::error::{Error, Refusal};
use crate::folder::Folder;
use crate::keys::{LocalKeyStore, SharedKeyStore};
use crate::passphrase::Passphrase;
use crate::vault::{KdfParams, KeyMode, VaultHeader, new_vault_key, open_winner};

#[derive(Debug, Clone)]
pub struct Joined {
    pub key: VaultKey,
    pub header: VaultHeader,
}

pub fn create(
    folder: &Folder,
    device: DeviceId,
    passphrase: &Passphrase,
    kdf: KdfParams,
    local: &dyn LocalKeyStore,
    shared: Option<&dyn SharedKeyStore>,
) -> Result<Joined, Error> {
    if !passphrase.is_checked() {
        return Err(Error::KeyUnavailable);
    }
    if !folder.parsed_headers()?.is_empty() {
        return Err(Error::Refused(Refusal::HoldsAVault));
    }
    let key = new_vault_key()?;
    let mode = match shared {
        Some(_) => KeyMode::Keychain,
        None => KeyMode::Passphrase,
    };
    let header = VaultHeader::new(&key, mode, Some((passphrase, kdf)))?;
    local.store(key.id(), key.epoch(), key.key())?;
    if let Err(error) = folder.create_header(&header, device) {
        local.delete(key.id(), key.epoch())?;
        return Err(error);
    }
    if let Some(shared) = shared {
        shared.store(key.id(), key.epoch(), key.key())?;
    }
    Ok(Joined { key, header })
}

pub fn join(
    folder: &Folder,
    passphrase: Option<&Passphrase>,
    local: &dyn LocalKeyStore,
    shared: Option<&dyn SharedKeyStore>,
) -> Result<Joined, Error> {
    let headers = folder.parsed_headers()?;
    let (key, header) = open_winner(&headers, passphrase, shared)?;
    local.store(key.id(), key.epoch(), key.key())?;
    Ok(Joined { key, header })
}

pub fn resume(
    vault: [u8; 16],
    epoch: u32,
    folder: Option<&Folder>,
    local: &dyn LocalKeyStore,
) -> Result<Joined, Error> {
    let key = local.load(vault, epoch)?.ok_or(Error::KeyUnavailable)?;
    let key = VaultKey::new(vault, epoch, key)?;
    let Some(folder) = folder else {
        return Err(Error::NoVault);
    };
    let header = folder
        .parsed_headers()?
        .into_iter()
        .find(|header| header.verify(&key))
        .ok_or(Error::NoVault)?;
    Ok(Joined { key, header })
}
