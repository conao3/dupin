use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use dupin_storage::{DeviceId, RecordId, Stamp, VaultKey};

use crate::seal::{self, NONCE_LEN, length_prefixed};

const MAGIC: &[u8; 4] = b"DUPD";
pub const FORMAT: u32 = 1;
const FILE_FORMAT: u8 = 1;
pub const MAX_DESCRIPTOR_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ack {
    pub id: RecordId,
    pub stamp: Stamp,
}

impl Serialize for Ack {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&format_args!(
            "{}:{:016x}:{}",
            self.id, self.stamp.hlc, self.stamp.device
        ))
    }
}

impl<'de> Deserialize<'de> for Ack {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = <&str>::deserialize(deserializer)?;
        let invalid = || serde::de::Error::custom("invalid acknowledgement");
        let mut parts = text.split(':');
        let (Some(id), Some(hlc), Some(device), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(invalid());
        };
        if hlc.len() != 16 {
            return Err(invalid());
        }
        Ok(Ack {
            id: id.parse().map_err(|_| invalid())?,
            stamp: Stamp {
                hlc: u64::from_str_radix(hlc, 16).map_err(|_| invalid())?,
                device: device.parse().map_err(|_| invalid())?,
            },
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Descriptor {
    pub format: u32,
    pub name: String,
    pub platform: String,
    pub version: String,
    pub epoch: u32,
    #[serde(default)]
    pub namespaces: BTreeSet<String>,
    pub seen_at: u64,
    #[serde(default)]
    pub acks: BTreeMap<String, BTreeSet<Ack>>,
    #[serde(default)]
    pub leaving: BTreeSet<String>,
    #[serde(default)]
    pub adopted: BTreeMap<String, BTreeSet<DeviceId>>,
    #[serde(default)]
    pub retired: BTreeMap<DeviceId, u64>,
    #[serde(flatten)]
    pub newer: serde_json::Map<String, serde_json::Value>,
}

fn aad(vault: &VaultKey, device: DeviceId) -> Vec<u8> {
    let epoch = vault.epoch().to_le_bytes();
    let id = vault.id();
    let device = device.to_string();
    length_prefixed(&[
        b"dupin-descriptor",
        &[FILE_FORMAT],
        &id,
        &epoch,
        device.as_bytes(),
    ])
}

impl Descriptor {
    pub fn seal(&self, vault: &VaultKey, device: DeviceId) -> Vec<u8> {
        let key = seal::derive(vault, "device-descriptor");
        let plain = zeroize::Zeroizing::new(serde_json::to_vec(self).expect("a descriptor serializes"));
        let (nonce, ciphertext) = seal::seal(&key, &aad(vault, device), &plain);
        let mut out = MAGIC.to_vec();
        out.push(FILE_FORMAT);
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&ciphertext);
        out
    }

    pub fn open(bytes: &[u8], vault: &VaultKey, device: DeviceId) -> Option<Self> {
        let rest = bytes
            .strip_prefix(MAGIC.as_slice())?
            .strip_prefix(&[FILE_FORMAT])?;
        let (nonce, ciphertext) = rest.split_first_chunk::<NONCE_LEN>()?;
        let key = seal::derive(vault, "device-descriptor");
        let plain = seal::open(&key, nonce, &aad(vault, device), ciphertext)?;
        serde_json::from_slice(&plain).ok()
    }

    pub fn takes_part(&self, namespace: &str) -> bool {
        self.namespaces.contains(namespace) && !self.leaving.contains(namespace)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault() -> VaultKey {
        VaultKey::new([3; 16], 1, dupin_storage::DataKey::generate().unwrap()).unwrap()
    }

    #[test]
    fn opens_only_for_its_device_and_vault() {
        let vault = vault();
        let me: DeviceId = "0123456789abcdef0123456789abcdef".parse().unwrap();
        let other: DeviceId = "fedcba9876543210fedcba9876543210".parse().unwrap();
        let mut descriptor = Descriptor {
            format: FORMAT,
            name: "Mac".into(),
            ..Descriptor::default()
        };
        descriptor.acks.entry("ns".into()).or_default().insert(Ack {
            id: "0".repeat(32).parse().unwrap(),
            stamp: Stamp { hlc: 7, device: me },
        });
        let sealed = descriptor.seal(&vault, me);
        assert_eq!(Descriptor::open(&sealed, &vault, me), Some(descriptor));
        assert_eq!(
            Descriptor::open(&sealed, &vault, other),
            None,
            "renamed to another device"
        );
        let other_vault = self::vault();
        assert_eq!(Descriptor::open(&sealed, &other_vault, me), None);
        let mut tampered = sealed.clone();
        *tampered.last_mut().unwrap() ^= 1;
        assert_eq!(Descriptor::open(&tampered, &vault, me), None);
        assert_eq!(Descriptor::open(&sealed[..sealed.len() - 1], &vault, me), None);
        assert!(!String::from_utf8_lossy(&sealed).contains("Mac"));
    }
}
