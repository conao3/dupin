use dupin_storage::DataKey;
use dupin_sync::{Error, LocalKeyStore, SharedKeyStore};

pub struct VaultKeychain;

impl LocalKeyStore for VaultKeychain {
    fn load(&self, _vault: [u8; 16], _epoch: u32) -> Result<Option<DataKey>, Error> {
        Ok(None)
    }

    fn store(&self, _vault: [u8; 16], _epoch: u32, _key: &DataKey) -> Result<(), Error> {
        Err(Error::KeyUnavailable)
    }

    fn delete(&self, _vault: [u8; 16], _epoch: u32) -> Result<(), Error> {
        Err(Error::KeyUnavailable)
    }
}

pub enum ICloudKeychain {}

impl ICloudKeychain {
    pub fn available() -> Option<Self> {
        None
    }
}

impl SharedKeyStore for ICloudKeychain {
    fn load(&self, _vault: [u8; 16], _epoch: u32) -> Result<Option<DataKey>, Error> {
        match *self {}
    }

    fn store(&self, _vault: [u8; 16], _epoch: u32, _key: &DataKey) -> Result<(), Error> {
        match *self {}
    }

    fn delete(&self, _vault: [u8; 16], _epoch: u32) -> Result<(), Error> {
        match *self {}
    }
}
