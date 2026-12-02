use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::crypto::{ID_LEN, KEY_TAG_LEN, KeySource, NONCE_LEN, NamespaceKeys, StateKeys, TAG_LEN, VERSION};
use crate::device::{COUNTER_BITS, Device, DeviceId, Stamp, hardware_hash};
use crate::fs::{Staged, create_private_dir, remove_if_exists, sync_dir};
use crate::key::{DataKey, KeyProvider};
use crate::{Error, MAX_BLOBS_PER_RECORD, MAX_PAGE, hex, secret, unhex, validate_namespace};

mod sync;

pub use sync::{Imported, Version};

const RECORD_MAGIC: &[u8; 4] = b"DUPR";
const BLOB_MAGIC: &[u8; 4] = b"DUPB";
const CHECK_MAGIC: &[u8; 4] = b"DUPK";
const PREFIX_LEN: usize = 4 + 1 + KEY_TAG_LEN;
const RECORD_PREFIX_LEN: usize = PREFIX_LEN + ID_LEN + 4;
const BLOB_OVERHEAD: u64 = (PREFIX_LEN + NONCE_LEN + TAG_LEN) as u64;
const MAX_HEADER_LEN: usize = 64 * 1024;
const CHECK_PLAINTEXT: &[u8] = b"dupin-storage key check";

const RECORDS: &str = "records";
const BLOBS: &str = "blobs";
const TMP: &str = "tmp";
const LOCK: &str = "lock";
const CHECK: &str = "key.check";

pub trait Clock: Send + Sync {
    fn now(&self) -> SystemTime;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> SystemTime {
        SystemTime::now()
    }
}

fn unix_millis(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub max_age: Option<Duration>,
    pub max_entries: usize,
    pub max_total_bytes: u64,
    pub max_item_bytes: u64,
}

impl Limits {
    const MAX_ENTRIES: usize = 100_000;
    pub const MAX_ITEM_BYTES: u64 = 512 * 1024 * 1024;
    pub const MAX_TOTAL_BYTES: u64 = 16 * 1024 * 1024 * 1024;
    pub const MAX_SYNC_ITEM_BYTES: u64 = 64 * 1024 * 1024;

    fn validate(&self) -> Result<(), Error> {
        if !(1..=Self::MAX_ENTRIES).contains(&self.max_entries) {
            return Err(Error::InvalidLimits("max_entries must be between 1 and 100000"));
        }
        if !(1..=Self::MAX_TOTAL_BYTES).contains(&self.max_total_bytes) {
            return Err(Error::InvalidLimits(
                "max_total_bytes must be between 1 byte and 16 GiB",
            ));
        }
        if !(1..=Self::MAX_ITEM_BYTES).contains(&self.max_item_bytes) {
            return Err(Error::InvalidLimits(
                "max_item_bytes must be between 1 byte and 512 MiB",
            ));
        }
        if self.max_item_bytes > self.max_total_bytes {
            return Err(Error::InvalidLimits(
                "max_item_bytes can't exceed max_total_bytes",
            ));
        }
        if self.max_age == Some(Duration::ZERO) {
            return Err(Error::InvalidLimits("max_age must be longer than zero"));
        }
        Ok(())
    }
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_age: None,
            max_entries: 1000,
            max_total_bytes: 256 * 1024 * 1024,
            max_item_bytes: 16 * 1024 * 1024,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RecordId([u8; ID_LEN]);

impl RecordId {
    const CLEAR_MARKER: RecordId = RecordId([0; ID_LEN]);

    fn random() -> Result<Self, Error> {
        loop {
            let mut bytes = [0u8; ID_LEN];
            getrandom::fill(&mut bytes).map_err(|error| Error::Io(io::Error::other(error)))?;
            if bytes != Self::CLEAR_MARKER.0 {
                return Ok(Self(bytes));
            }
        }
    }

    fn file_name(&self) -> String {
        format!("{self}.rec")
    }
}

impl fmt::Display for RecordId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&hex(&self.0))
    }
}

impl FromStr for RecordId {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self, Error> {
        unhex::<ID_LEN>(text).map(Self).ok_or(Error::NotFound)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Cursor {
    stamp: Stamp,
    id: RecordId,
}

impl fmt::Display for Cursor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:016x}{}{}", self.stamp.hlc, self.stamp.device, self.id)
    }
}

impl FromStr for Cursor {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self, Error> {
        let bytes = unhex::<{ 8 + 2 * ID_LEN }>(text).ok_or(Error::NotFound)?;
        Ok(Self {
            stamp: Stamp {
                hlc: u64::from_be_bytes(*bytes.first_chunk().expect("8 bytes")),
                device: DeviceId(*bytes[8..].first_chunk().expect("ID length")),
            },
            id: RecordId(*bytes.last_chunk().expect("ID length")),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlobHandle([u8; 32]);

impl BlobHandle {
    fn file_name(&self) -> String {
        format!("{self}.blob")
    }
}

impl fmt::Display for BlobHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&hex(&self.0))
    }
}

impl FromStr for BlobHandle {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self, Error> {
        unhex::<32>(text).map(Self).ok_or(Error::NotFound)
    }
}

impl Serialize for BlobHandle {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for BlobHandle {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = <&str>::deserialize(deserializer)?;
        text.parse()
            .map_err(|_| serde::de::Error::custom("invalid blob handle"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlobRef {
    pub handle: BlobHandle,
    pub len: u64,
}

#[derive(Debug, Default)]
pub struct NewRecord {
    pub data: serde_json::Value,
    pub blobs: Vec<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub id: RecordId,
    pub data: serde_json::Value,
    pub blobs: Vec<BlobRef>,
    stamp: Stamp,
    created_at: u64,
}

impl Record {
    pub fn created_at(&self) -> SystemTime {
        UNIX_EPOCH + Duration::from_millis(self.created_at)
    }

    pub fn device(&self) -> DeviceId {
        self.stamp.device
    }

    pub fn cursor(&self) -> Cursor {
        Cursor {
            stamp: self.stamp,
            id: self.id,
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Page {
    pub records: Vec<Record>,
    pub next: Option<Cursor>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Usage {
    pub entries: usize,
    pub bytes: u64,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct OpenReport {
    abandoned_writes: usize,
    pub corrupt_records: usize,
    orphan_blobs: usize,
    pub expired: usize,
    pub skipped_records: usize,
}

#[derive(Debug, Serialize, Deserialize)]
struct Header {
    stamp: Stamp,
    created_at: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    deleted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    clear_before: Option<Stamp>,
    body_len: u64,
    blobs: Vec<BlobRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key: Option<String>,
}

#[derive(Debug, Clone)]
struct Meta {
    stamp: Stamp,
    created_at: u64,
    deleted: bool,
    clear_before: Option<Stamp>,
    body_len: u64,
    blobs: Vec<BlobRef>,
}

#[derive(Debug)]
struct BlobEntry {
    len: u64,
    refs: usize,
}

struct Paths {
    records: PathBuf,
    blobs: PathBuf,
    tmp: PathBuf,
}

impl Paths {
    fn new(dir: &Path) -> Self {
        Self {
            records: dir.join(RECORDS),
            blobs: dir.join(BLOBS),
            tmp: dir.join(TMP),
        }
    }
}

#[derive(Clone)]
pub struct VaultKey {
    id: [u8; ID_LEN],
    epoch: u32,
    key: DataKey,
}

impl VaultKey {
    pub fn new(id: [u8; ID_LEN], epoch: u32, key: DataKey) -> Result<Self, Error> {
        if epoch == 0 {
            return Err(Error::Key("a vault key epoch starts at 1".into()));
        }
        Ok(Self { id, epoch, key })
    }

    pub fn id(&self) -> [u8; ID_LEN] {
        self.id
    }

    pub fn epoch(&self) -> u32 {
        self.epoch
    }

    pub fn key(&self) -> &DataKey {
        &self.key
    }

    pub fn namespace_id(&self, namespace: &str) -> String {
        hex(NamespaceKeys::derive(&self.key, self.source(), namespace).namespace_id())
    }

    fn source(&self) -> KeySource {
        KeySource::Vault {
            id: self.id,
            epoch: self.epoch,
        }
    }
}

impl fmt::Debug for VaultKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VaultKey")
            .field("id", &hex(&self.id))
            .field("epoch", &self.epoch)
            .finish_non_exhaustive()
    }
}

pub struct Storage {
    dir: PathBuf,
    keys: Box<dyn KeyProvider>,
    key: Mutex<Option<DataKey>>,
    clock: Arc<dyn Clock>,
    hardware: Option<String>,
    device: Mutex<Option<Arc<Device>>>,
    vaults: Mutex<Vec<VaultKey>>,
}

impl Storage {
    pub fn new(dir: impl Into<PathBuf>, keys: impl KeyProvider + 'static) -> Self {
        Self {
            dir: dir.into(),
            keys: Box::new(keys),
            key: Mutex::new(None),
            clock: Arc::new(SystemClock),
            hardware: None,
            device: Mutex::new(None),
            vaults: Mutex::new(Vec::new()),
        }
    }

    pub fn with_clock(mut self, clock: impl Clock + 'static) -> Self {
        self.clock = Arc::new(clock);
        self
    }

    pub fn with_hardware_id(mut self, identity: &[u8]) -> Self {
        self.hardware = Some(hardware_hash(identity));
        self
    }

    pub fn hold_vault_key(&self, key: VaultKey) {
        let mut vaults = self.vaults.lock().unwrap_or_else(|poison| poison.into_inner());
        vaults.retain(|held| held.source() != key.source());
        vaults.push(key);
    }

    fn held_vaults(&self) -> Vec<VaultKey> {
        self.vaults
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone()
    }

    fn data_key(&self) -> Result<DataKey, Error> {
        let mut cached = self.key.lock().unwrap_or_else(|poison| poison.into_inner());
        if let Some(key) = &*cached {
            return Ok(key.clone());
        }
        let key = self.keys.data_key()?;
        *cached = Some(key.clone());
        Ok(key)
    }

    fn state_path(&self) -> PathBuf {
        match self.dir.file_name() {
            Some(_) => self.dir.with_added_extension("state"),
            None => self.dir.join(".state"),
        }
    }

    fn device(&self, data_key: &DataKey) -> Result<Arc<Device>, Error> {
        let mut device = self.device.lock().unwrap_or_else(|poison| poison.into_inner());
        if let Some(device) = &*device {
            return Ok(device.clone());
        }
        create_private_dir(&self.dir)?;
        let loaded = Arc::new(Device::load(
            self.state_path(),
            StateKeys::derive(data_key),
            self.hardware.clone(),
            || self.state_replaceable(data_key),
        )?);
        *device = Some(loaded.clone());
        Ok(loaded)
    }

    pub fn device_id(&self) -> Result<DeviceId, Error> {
        Ok(self.device(&self.data_key()?)?.id())
    }

    pub fn remint_device_id(&self) -> Result<DeviceId, Error> {
        self.device(&self.data_key()?)?.remint()
    }

    pub fn previous_device_id(&self) -> Result<Option<DeviceId>, Error> {
        Ok(self.device(&self.data_key()?)?.previous_id())
    }

    pub fn clock_hlc(&self) -> Result<u64, Error> {
        Ok(self.device(&self.data_key()?)?.hlc())
    }

    pub fn reset_clock_if_ahead(&self, max_drift: Duration) -> Result<bool, Error> {
        let now = unix_millis(self.clock.now());
        self.device(&self.data_key()?)?.reset_if_ahead(now, max_drift)
    }

    pub fn left_at(&self, namespace: &str) -> Result<Option<Stamp>, Error> {
        Ok(self.device(&self.data_key()?)?.left_at(namespace))
    }

    pub fn set_left_at(&self, namespace: &str, stamp: Option<Stamp>) -> Result<(), Error> {
        self.device(&self.data_key()?)?.set_left_at(namespace, stamp)
    }

    fn state_replaceable(&self, data_key: &DataKey) -> Result<bool, Error> {
        let (mut proved, mut unjudged) = (false, false);
        for entry in fs::read_dir(&self.dir)? {
            let entry = entry?;
            let Some(namespace) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if validate_namespace(&namespace).is_err() || !entry.file_type()?.is_dir() {
                continue;
            }
            let keys = NamespaceKeys::derive(data_key, KeySource::Device, &namespace);
            match key_evidence(&keys, &entry.path())? {
                KeyEvidence::Contradicts => return Ok(false),
                KeyEvidence::Proves => proved = true,
                KeyEvidence::Unjudged => unjudged = true,
                KeyEvidence::Empty => {}
            }
        }
        Ok(proved || !unjudged)
    }

    pub fn open(&self, namespace: &str, limits: Limits) -> Result<Store, Error> {
        self.open_as(namespace, namespace, limits, None)
    }

    pub fn open_synced(&self, namespace: &str, limits: Limits, vault: &VaultKey) -> Result<Store, Error> {
        if limits.max_item_bytes > Limits::MAX_SYNC_ITEM_BYTES {
            return Err(Error::InvalidLimits(
                "max_item_bytes of a synced namespace can't exceed 64 MiB",
            ));
        }
        self.open_synced_as(namespace, namespace, limits, vault)
    }

    pub fn open_synced_as(
        &self,
        namespace: &str,
        synced_name: &str,
        limits: Limits,
        vault: &VaultKey,
    ) -> Result<Store, Error> {
        if limits.max_item_bytes > Limits::MAX_SYNC_ITEM_BYTES {
            return Err(Error::InvalidLimits(
                "max_item_bytes of a synced namespace can't exceed 64 MiB",
            ));
        }
        validate_namespace(synced_name)?;
        self.open_as(namespace, synced_name, limits, Some(vault))
    }

    fn open_as(
        &self,
        namespace: &str,
        synced_name: &str,
        limits: Limits,
        vault: Option<&VaultKey>,
    ) -> Result<Store, Error> {
        validate_namespace(namespace)?;
        limits.validate()?;
        let dir = self.dir.join(namespace);
        let paths = Paths::new(&dir);
        create_private_dir(&self.dir)?;
        for path in [&dir, &paths.records, &paths.blobs, &paths.tmp] {
            create_private_dir(path)?;
        }
        let lock = lock_namespace(&dir)?;
        let data_key = self.data_key()?;
        let keys = match vault {
            Some(vault) => NamespaceKeys::derive(&vault.key, vault.source(), synced_name),
            None => NamespaceKeys::derive(&data_key, KeySource::Device, namespace),
        };
        let synced = vault.is_some();
        let mut others: Vec<NamespaceKeys> = self
            .held_vaults()
            .iter()
            .filter(|held| held.source() != keys.source())
            .map(|held| NamespaceKeys::derive(&held.key, held.source(), synced_name))
            .collect();
        if synced {
            others.push(NamespaceKeys::derive(&data_key, KeySource::Device, namespace));
        }
        let mut report = OpenReport {
            abandoned_writes: clear_dir(&paths.tmp)?,
            ..OpenReport::default()
        };

        let mut found = Vec::new();
        let mut unreadable = Vec::new();
        let mut foreign = Vec::new();
        for entry in fs::read_dir(&paths.records)? {
            let path = entry?.path();
            let id = path
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.strip_suffix(".rec"))
                .and_then(|stem| stem.parse::<RecordId>().ok());
            let Some(id) = id else {
                unreadable.push(path);
                continue;
            };
            match read_header(&keys, &path, &id) {
                Ok(Some(meta)) => found.push((id, meta)),
                Ok(None) => match file_source(RECORD_MAGIC, &path)? {
                    Some(source) if others.iter().any(|other| other.source() == source) => {
                        foreign.push((id, path, source));
                    }
                    _ => report.skipped_records += 1,
                },
                Err(Error::Corrupt(_)) => unreadable.push(path),
                Err(error) => return Err(error),
            }
        }

        let check = dir.join(CHECK);
        let write_check = verify_key(&keys, &check, !found.is_empty(), !unreadable.is_empty())?;
        let device = self.device(&data_key)?;
        if write_check {
            write_key_check(&keys, &check)?;
        }

        report.corrupt_records += unreadable.len();
        for path in unreadable {
            remove_if_exists(&path)?;
        }

        if !foreign.is_empty() {
            let reseal = Reseal {
                keys: &keys,
                paths: &paths,
            };
            report.skipped_records += reseal.run(&others, foreign, &mut found)?;
            if !matches!(read_key_check(&keys, &check)?, KeyCheck::Opens) {
                write_key_check(&keys, &check)?;
            }
        }
        if let Some(newest) = found.iter().map(|(_, meta)| meta.stamp.hlc).max() {
            device.observe(newest)?;
        }

        let clear_before = found.iter().filter_map(|(_, meta)| meta.clear_before).max();
        let (gone, live): (Vec<_>, Vec<_>) = found
            .into_iter()
            .partition(|(_, meta)| meta.deleted || clear_before.is_some_and(|before| meta.stamp < before));
        let (markers, cleared): (Vec<_>, Vec<_>) = gone.into_iter().partition(|(_, meta)| meta.deleted);
        let mut dead = HashMap::new();
        for (id, meta) in markers {
            let superseded =
                clear_before.is_some_and(|before| meta.stamp < before) && meta.clear_before.is_none();
            if synced && !superseded {
                dead.insert(id, meta);
            } else {
                remove_if_exists(&paths.records.join(id.file_name()))?;
            }
        }
        for (id, _) in &cleared {
            remove_if_exists(&paths.records.join(id.file_name()))?;
        }

        let mut blobs = HashMap::new();
        let mut skipped_blobs = HashSet::new();
        let mut stray_blobs = Vec::new();
        for entry in fs::read_dir(&paths.blobs)? {
            let entry = entry?;
            let path = entry.path();
            let handle = path
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.strip_suffix(".blob"))
                .and_then(|stem| stem.parse::<BlobHandle>().ok());
            let Some(handle) = handle else {
                stray_blobs.push(path);
                continue;
            };
            match read_prefix(BLOB_MAGIC, &path, keys.source())? {
                Prefix::Ours => match entry.metadata()?.len().checked_sub(BLOB_OVERHEAD) {
                    Some(len) => {
                        blobs.insert(handle, BlobEntry { len, refs: 0 });
                    }
                    None => stray_blobs.push(path),
                },
                Prefix::Skip => {
                    skipped_blobs.insert(handle);
                }
                Prefix::Damaged => stray_blobs.push(path),
            }
        }

        let protected = match report.skipped_records {
            0 => {
                stray_blobs.extend(
                    skipped_blobs
                        .iter()
                        .map(|handle| paths.blobs.join(handle.file_name())),
                );
                HashSet::new()
            }
            _ => blobs.keys().copied().chain(skipped_blobs).collect(),
        };
        let mut state = State {
            limits,
            synced,
            records: HashMap::new(),
            order: BTreeSet::new(),
            blobs,
            protected,
            total: 0,
            dead,
            pending: HashMap::new(),
        };
        for (id, meta) in live {
            let intact = meta.blobs.iter().all(|blob| {
                state
                    .blobs
                    .get(&blob.handle)
                    .is_some_and(|entry| entry.len == blob.len)
            });
            if !intact && !synced {
                report.corrupt_records += 1;
                remove_if_exists(&paths.records.join(id.file_name()))?;
                continue;
            }
            state.add_live(id, meta);
        }

        let State { blobs, protected, .. } = &mut state;
        stray_blobs.extend(
            blobs
                .extract_if(|handle, entry| entry.refs == 0 && !protected.contains(handle))
                .map(|(handle, _)| paths.blobs.join(handle.file_name())),
        );
        report.orphan_blobs = stray_blobs.len();
        for path in stray_blobs {
            remove_if_exists(&path)?;
        }
        sync_dir(&paths.records)?;
        sync_dir(&paths.blobs)?;

        state.total += state.blobs.values().map(|entry| entry.len).sum::<u64>();
        let store = Store {
            namespace: namespace.to_owned(),
            paths,
            keys,
            device,
            clock: self.clock.clone(),
            state: Mutex::new(state),
            report: Mutex::new(report),
            _lock: lock,
            #[cfg(test)]
            crash_before_rename: std::sync::atomic::AtomicBool::new(false),
            #[cfg(test)]
            crash_after_marking: std::sync::atomic::AtomicBool::new(false),
        };
        let expired = store.sweep()?;
        store
            .report
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .expired = expired;
        Ok(store)
    }

    pub fn exists(&self, namespace: &str) -> bool {
        validate_namespace(namespace).is_ok() && self.dir.join(namespace).is_dir()
    }

    pub fn discard(&self, namespace: &str) -> Result<(), Error> {
        validate_namespace(namespace)?;
        let dir = self.dir.join(namespace);
        if !dir.exists() {
            return Ok(());
        }
        let _lock = lock_namespace(&dir)?;
        fs::remove_dir_all(&dir)?;
        sync_dir(&self.dir)?;
        Ok(())
    }
}

struct Reseal<'a> {
    keys: &'a NamespaceKeys,
    paths: &'a Paths,
}

impl Reseal<'_> {
    fn run(
        &self,
        others: &[NamespaceKeys],
        foreign: Vec<(RecordId, PathBuf, KeySource)>,
        found: &mut Vec<(RecordId, Meta)>,
    ) -> Result<usize, Error> {
        let mut left = 0;
        let mut every_record_moved: HashMap<KeySource, bool> = HashMap::new();
        for (id, path, source) in foreign {
            let from = others
                .iter()
                .find(|other| other.source() == source)
                .expect("only held sources are collected");
            let moved = self.move_one(from, &id, &path, found)?;
            if !moved {
                left += 1;
            }
            let all = every_record_moved.entry(source).or_insert(true);
            *all &= moved;
        }
        for entry in fs::read_dir(&self.paths.blobs)? {
            let path = entry?.path();
            if let Some(source) = file_source(BLOB_MAGIC, &path)?
                && every_record_moved.get(&source) == Some(&true)
            {
                remove_if_exists(&path)?;
            }
        }
        Ok(left)
    }

    fn move_one(
        &self,
        from: &NamespaceKeys,
        id: &RecordId,
        path: &Path,
        found: &mut Vec<(RecordId, Meta)>,
    ) -> Result<bool, Error> {
        let Ok(bytes) = fs::read(path) else {
            return Ok(false);
        };
        let Ok(opened) = open_record(from, id, &bytes) else {
            return Ok(false);
        };
        let mut blobs = Vec::with_capacity(opened.header.blobs.len());
        for blob in &opened.header.blobs {
            let blob_path = self.paths.blobs.join(blob.handle.file_name());
            let Some(plain) = fs::read(&blob_path)
                .ok()
                .and_then(|bytes| open_blob(from, &blob.handle, &bytes).ok())
            else {
                return Ok(false);
            };
            blobs.push(plain);
        }
        let target = match (&opened.header.key, *id == RecordId::CLEAR_MARKER) {
            (Some(key), false) => RecordId(self.keys.key_id(key)),
            _ => *id,
        };
        let existing = found.iter().position(|(found_id, _)| *found_id == target);
        if existing.is_some_and(|index| found[index].1.stamp >= opened.header.stamp) {
            remove_if_exists(path)?;
            return Ok(true);
        }
        let mut refs = Vec::with_capacity(blobs.len());
        for plain in &blobs {
            let handle = BlobHandle(self.keys.blob_handle(plain));
            let dest = self.paths.blobs.join(handle.file_name());
            if file_source(BLOB_MAGIC, &dest)? != Some(self.keys.source()) {
                Staged::write(&self.paths.tmp, &seal_blob(self.keys, &handle, plain)?)?.commit(&dest)?;
            }
            refs.push(BlobRef {
                handle,
                len: plain.len() as u64,
            });
        }
        let header = Header {
            blobs: refs,
            ..opened.header
        };
        let file = RecordFile::encode(self.keys, &target, &header, &opened.body)?;
        Staged::write(&self.paths.tmp, &file)?.commit(&self.paths.records.join(target.file_name()))?;
        if target != *id {
            remove_if_exists(path)?;
        }
        if let Some(index) = existing {
            found.swap_remove(index);
        }
        found.push((target, Meta::from(&header)));
        Ok(true)
    }
}

struct NamespaceLock(File);

impl Drop for NamespaceLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

fn lock_namespace(dir: &Path) -> Result<NamespaceLock, Error> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let file = options.open(dir.join(LOCK))?;
    match file.try_lock() {
        Ok(()) => Ok(NamespaceLock(file)),
        Err(fs::TryLockError::WouldBlock) => Err(Error::Busy),
        Err(fs::TryLockError::Error(error)) => Err(error.into()),
    }
}

fn clear_dir(dir: &Path) -> io::Result<usize> {
    let mut removed = 0;
    for entry in fs::read_dir(dir)? {
        remove_if_exists(&entry?.path())?;
        removed += 1;
    }
    Ok(removed)
}

enum KeyCheck {
    Missing,
    Opens,
    Fails,
    Foreign,
}

fn read_key_check(keys: &NamespaceKeys, path: &Path) -> Result<KeyCheck, Error> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(KeyCheck::Missing),
        Err(error) => return Err(error.into()),
    };
    match bytes
        .get(..PREFIX_LEN)
        .map(|prefix| classify(CHECK_MAGIC, prefix, keys.source()))
    {
        Some(Prefix::Ours) => {}
        Some(Prefix::Skip) => return Ok(KeyCheck::Foreign),
        Some(Prefix::Damaged) | None => return Ok(KeyCheck::Fails),
    }
    let opened = parse_sealed(CHECK_MAGIC, &bytes)
        .and_then(|(_, nonce, ciphertext)| keys.open(&nonce, &keys.aad("check", &[]), ciphertext.to_vec()));
    Ok(match opened {
        Some(plaintext) if plaintext.as_slice() == CHECK_PLAINTEXT => KeyCheck::Opens,
        _ => KeyCheck::Fails,
    })
}

fn verify_key(
    keys: &NamespaceKeys,
    path: &Path,
    any_opened: bool,
    any_unreadable: bool,
) -> Result<bool, Error> {
    let unproved = !any_opened && any_unreadable;
    match read_key_check(keys, path)? {
        KeyCheck::Opens => Ok(false),
        KeyCheck::Fails if any_opened => Ok(true),
        KeyCheck::Fails => Err(Error::WrongKey),
        KeyCheck::Missing | KeyCheck::Foreign if unproved => Err(Error::WrongKey),
        KeyCheck::Missing => Ok(true),
        KeyCheck::Foreign => Ok(false),
    }
}

fn write_key_check(keys: &NamespaceKeys, path: &Path) -> Result<(), Error> {
    let (nonce, ciphertext) = keys.seal(&keys.aad("check", &[]), CHECK_PLAINTEXT)?;
    let file = framed(CHECK_MAGIC, keys.source(), &[&nonce, &ciphertext]);
    let tmp = path
        .parent()
        .expect("the check file is in the namespace")
        .join(TMP);
    Staged::write(&tmp, &file)?.commit(path)?;
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyEvidence {
    Proves,
    Contradicts,
    Unjudged,
    Empty,
}

fn key_evidence(keys: &NamespaceKeys, dir: &Path) -> Result<KeyEvidence, Error> {
    let check = read_key_check(keys, &dir.join(CHECK))?;
    if matches!(check, KeyCheck::Opens) {
        return Ok(KeyEvidence::Proves);
    }
    let mut evidence = match check {
        KeyCheck::Fails => KeyEvidence::Contradicts,
        KeyCheck::Foreign => KeyEvidence::Unjudged,
        KeyCheck::Opens | KeyCheck::Missing => KeyEvidence::Empty,
    };
    let entries = match fs::read_dir(dir.join(RECORDS)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(evidence),
        Err(error) => return Err(error.into()),
    };
    for entry in entries {
        let path = entry?.path();
        let Some(id) = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(".rec"))
            .and_then(|stem| stem.parse::<RecordId>().ok())
        else {
            continue;
        };
        match read_header(keys, &path, &id) {
            Ok(Some(_)) => return Ok(KeyEvidence::Proves),
            Ok(None) if evidence == KeyEvidence::Empty => evidence = KeyEvidence::Unjudged,
            Ok(None) => {}
            Err(Error::Corrupt(_)) => evidence = KeyEvidence::Contradicts,
            Err(error) => return Err(error),
        }
    }
    Ok(evidence)
}

fn framed(magic: &[u8; 4], source: KeySource, parts: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::with_capacity(PREFIX_LEN + parts.iter().map(|part| part.len()).sum::<usize>());
    out.extend_from_slice(magic);
    out.push(VERSION);
    out.extend_from_slice(&source.tag());
    for part in parts {
        out.extend_from_slice(part);
    }
    out
}

fn parse_sealed<'a>(
    magic: &[u8; 4],
    bytes: &'a [u8],
) -> Option<(Option<KeySource>, [u8; NONCE_LEN], &'a [u8])> {
    let rest = bytes.strip_prefix(magic.as_slice())?.strip_prefix(&[VERSION])?;
    let (tag, rest) = rest.split_first_chunk::<KEY_TAG_LEN>()?;
    let (nonce, ciphertext) = rest.split_first_chunk::<NONCE_LEN>()?;
    Some((KeySource::from_tag(tag), *nonce, ciphertext))
}

enum Prefix {
    Ours,
    Skip,
    Damaged,
}

fn classify(magic: &[u8; 4], prefix: &[u8], source: KeySource) -> Prefix {
    let Some(rest) = prefix.strip_prefix(magic.as_slice()) else {
        return Prefix::Damaged;
    };
    match rest[0] {
        version if version > VERSION => return Prefix::Skip,
        VERSION => {}
        _ => return Prefix::Damaged,
    }
    let tag: &[u8; KEY_TAG_LEN] = rest[1..].first_chunk().expect("prefix length");
    match KeySource::from_tag(tag) {
        Some(tagged) if tagged == source => Prefix::Ours,
        Some(_) => Prefix::Skip,
        None => Prefix::Damaged,
    }
}

fn read_prefix(magic: &[u8; 4], path: &Path, source: KeySource) -> Result<Prefix, Error> {
    let mut prefix = [0u8; PREFIX_LEN];
    match File::open(path)?.read_exact(&mut prefix) {
        Ok(()) => Ok(classify(magic, &prefix, source)),
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(Prefix::Damaged),
        Err(error) => Err(error.into()),
    }
}

struct RecordFile;

impl RecordFile {
    fn header_aad(keys: &NamespaceKeys, origin: &DeviceId, id: &RecordId) -> Vec<u8> {
        keys.aad("record-header", &[&origin.0, &id.0])
    }

    fn body_aad(
        keys: &NamespaceKeys,
        origin: &DeviceId,
        id: &RecordId,
        header_nonce: &[u8; NONCE_LEN],
    ) -> Vec<u8> {
        keys.aad("record-body", &[&origin.0, &id.0, header_nonce])
    }

    fn encode(keys: &NamespaceKeys, id: &RecordId, header: &Header, body: &[u8]) -> Result<Vec<u8>, Error> {
        let origin = header.stamp.device;
        let header_plain = secret::to_json(header)?;
        let (header_nonce, header_ct) = keys.seal(&Self::header_aad(keys, &origin, id), &header_plain)?;
        let header_len = u32::try_from(header_ct.len()).expect("headers are small");
        let body = match header.deleted {
            true => None,
            false => Some(keys.seal(&Self::body_aad(keys, &origin, id, &header_nonce), body)?),
        };
        let header_len = header_len.to_le_bytes();
        let mut parts: Vec<&[u8]> = vec![&origin.0, &header_len, &header_nonce, &header_ct];
        if let Some((body_nonce, body_ct)) = &body {
            parts.extend([body_nonce.as_slice(), body_ct]);
        }
        Ok(framed(RECORD_MAGIC, keys.source(), &parts))
    }
}

fn read_header(keys: &NamespaceKeys, path: &Path, id: &RecordId) -> Result<Option<Meta>, Error> {
    let corrupt = || Error::Corrupt(format!("record {id}"));
    let truncated = |error: io::Error| match error.kind() {
        io::ErrorKind::UnexpectedEof => corrupt(),
        _ => Error::Io(error),
    };
    let mut file = File::open(path)?;
    let file_len = file.metadata()?.len();
    let mut prefix = [0u8; RECORD_PREFIX_LEN];
    file.read_exact(&mut prefix).map_err(truncated)?;
    match classify(RECORD_MAGIC, &prefix, keys.source()) {
        Prefix::Ours => {}
        Prefix::Skip => return Ok(None),
        Prefix::Damaged => return Err(corrupt()),
    }
    let origin = DeviceId(*prefix[PREFIX_LEN..].first_chunk().expect("ID length"));
    let header_len = u32::from_le_bytes(*prefix.last_chunk().expect("4 bytes")) as usize;
    if header_len > MAX_HEADER_LEN {
        return Err(corrupt());
    }
    let mut nonce = [0u8; NONCE_LEN];
    file.read_exact(&mut nonce).map_err(truncated)?;
    let mut ciphertext = vec![0u8; header_len];
    file.read_exact(&mut ciphertext).map_err(truncated)?;
    let plain = keys
        .open(&nonce, &RecordFile::header_aad(keys, &origin, id), ciphertext)
        .ok_or_else(corrupt)?;
    let header: Header = serde_json::from_slice(&plain).map_err(|_| corrupt())?;
    let body = if header.deleted {
        0
    } else {
        (NONCE_LEN + TAG_LEN) as u64 + header.body_len
    };
    let expected = (RECORD_PREFIX_LEN + NONCE_LEN + header_len) as u64 + body;
    if file_len != expected || !header_consistent(&header, &origin, id) {
        return Err(corrupt());
    }
    Ok(Some(Meta::from(&header)))
}

struct State {
    limits: Limits,
    synced: bool,
    records: HashMap<RecordId, Meta>,
    order: BTreeSet<(Stamp, RecordId)>,
    blobs: HashMap<BlobHandle, BlobEntry>,
    protected: HashSet<BlobHandle>,
    total: u64,
    dead: HashMap<RecordId, Meta>,
    pending: HashMap<RecordId, Meta>,
}

impl State {
    fn insert(&mut self, id: RecordId, meta: Meta) {
        self.total += meta.body_len;
        self.order.insert((meta.stamp, id));
        self.records.insert(id, meta);
    }

    fn add_live(&mut self, id: RecordId, meta: Meta) {
        self.count_refs(&meta);
        self.place(id, meta);
    }

    fn count_refs(&mut self, meta: &Meta) {
        for blob in &meta.blobs {
            if let Some(entry) = self.blobs.get_mut(&blob.handle) {
                entry.refs += 1;
            }
        }
    }

    fn place(&mut self, id: RecordId, meta: Meta) {
        if self.missing_blobs(&meta) {
            self.pending.insert(id, meta);
        } else {
            self.insert(id, meta);
        }
    }

    fn missing_blobs(&self, meta: &Meta) -> bool {
        meta.blobs.iter().any(|blob| {
            self.blobs
                .get(&blob.handle)
                .is_none_or(|entry| entry.len != blob.len)
        })
    }

    fn forget(&mut self, id: &RecordId) -> Option<Meta> {
        let meta = self.records.remove(id)?;
        self.order.remove(&(meta.stamp, *id));
        self.total -= meta.body_len;
        Some(meta)
    }

    fn oldest(&self) -> Option<RecordId> {
        self.order.first().map(|(_, id)| *id)
    }

    fn current(&self, id: &RecordId) -> Option<&Meta> {
        self.records
            .get(id)
            .or_else(|| self.pending.get(id))
            .or_else(|| self.dead.get(id))
    }

    fn clear_before(&self) -> Option<Stamp> {
        self.dead
            .get(&RecordId::CLEAR_MARKER)
            .and_then(|meta| meta.clear_before)
    }
}

impl From<&Header> for Meta {
    fn from(header: &Header) -> Self {
        Self {
            stamp: header.stamp,
            created_at: header.created_at,
            deleted: header.deleted,
            clear_before: header.clear_before,
            body_len: header.body_len,
            blobs: header.blobs.clone(),
        }
    }
}

pub struct Store {
    namespace: String,
    paths: Paths,
    keys: NamespaceKeys,
    device: Arc<Device>,
    clock: Arc<dyn Clock>,
    state: Mutex<State>,
    report: Mutex<OpenReport>,
    _lock: NamespaceLock,
    #[cfg(test)]
    crash_before_rename: std::sync::atomic::AtomicBool,
    #[cfg(test)]
    crash_after_marking: std::sync::atomic::AtomicBool,
}

impl fmt::Debug for Store {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Store")
            .field("namespace", &self.namespace)
            .finish_non_exhaustive()
    }
}

impl Store {
    pub fn open_report(&self) -> OpenReport {
        *self.report.lock().unwrap_or_else(|poison| poison.into_inner())
    }

    pub fn device_id(&self) -> DeviceId {
        self.device.id()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poison| poison.into_inner())
    }

    pub fn set_limits(&self, limits: Limits) -> Result<usize, Error> {
        limits.validate()?;
        let mut state = self.state();
        if state.synced && limits.max_item_bytes > Limits::MAX_SYNC_ITEM_BYTES {
            return Err(Error::InvalidLimits(
                "max_item_bytes of a synced namespace can't exceed 64 MiB",
            ));
        }
        state.limits = limits;
        self.enforce(&mut state)
    }

    pub fn usage(&self) -> Usage {
        let state = self.state();
        Usage {
            entries: state.records.len(),
            bytes: state.total,
        }
    }

    pub fn key_id(&self, key: &str) -> RecordId {
        RecordId(self.keys.key_id(key))
    }

    pub fn is_stored_under(&self, id: RecordId, key: &str) -> bool {
        self.key_id(key) == id
    }

    pub fn host_tag(&self, purpose: &str, value: &str) -> String {
        hex(&self.keys.host_tag(purpose, value))
    }

    pub fn put(&self, record: NewRecord) -> Result<Record, Error> {
        self.write(RecordId::random()?, None, record, false)
    }

    pub fn put_within_limits(&self, record: NewRecord) -> Result<Record, Error> {
        self.write(RecordId::random()?, None, record, true)
    }

    pub fn upsert(&self, key: &str, record: NewRecord) -> Result<Record, Error> {
        self.write(self.key_id(key), Some(key), record, false)
    }

    pub fn upsert_within_limits(&self, key: &str, record: NewRecord) -> Result<Record, Error> {
        self.write(self.key_id(key), Some(key), record, true)
    }

    fn write(
        &self,
        id: RecordId,
        key: Option<&str>,
        record: NewRecord,
        within_limits: bool,
    ) -> Result<Record, Error> {
        let NewRecord { data, blobs } = record;
        let blobs: Vec<Zeroizing<Vec<u8>>> = blobs.into_iter().map(Zeroizing::new).collect();
        if blobs.len() > MAX_BLOBS_PER_RECORD {
            return Err(Error::TooManyBlobs {
                count: blobs.len(),
                limit: MAX_BLOBS_PER_RECORD,
            });
        }
        let body = secret::to_json(&data)?;
        drop(data);
        let mut state = self.state();
        let limit = state.limits.max_item_bytes;
        let bytes = body.len() as u64 + blobs.iter().map(|blob| blob.len() as u64).sum::<u64>();
        if bytes > limit {
            return Err(Error::TooLarge { bytes, limit });
        }
        let handles: Vec<BlobHandle> = blobs
            .iter()
            .map(|blob| BlobHandle(self.keys.blob_handle(blob)))
            .collect();
        if within_limits {
            self.enforce(&mut state)?;
            let mut new_blobs = HashSet::new();
            let new_blob_bytes: u64 = handles
                .iter()
                .zip(&blobs)
                .filter(|(handle, _)| !state.blobs.contains_key(handle) && new_blobs.insert(**handle))
                .map(|(_, blob)| blob.len() as u64)
                .sum();
            let replaced = state.records.get(&id);
            let entries = state.records.len() + usize::from(replaced.is_none());
            let freed: u64 = replaced.map_or(0, |meta| {
                meta.body_len
                    + meta
                        .blobs
                        .iter()
                        .filter(|blob| !handles.contains(&blob.handle))
                        .filter(|blob| state.blobs.get(&blob.handle).is_some_and(|entry| entry.refs == 1))
                        .map(|blob| blob.len)
                        .sum::<u64>()
            });
            let bytes = (state.total + body.len() as u64 + new_blob_bytes).saturating_sub(freed);
            if entries > state.limits.max_entries || bytes > state.limits.max_total_bytes {
                return Err(Error::QuotaExceeded { entries, bytes });
            }
        }

        let mut refs = Vec::with_capacity(blobs.len());
        let mut written = HashMap::new();
        for (blob, &handle) in blobs.iter().zip(&handles) {
            let len = blob.len() as u64;
            let stored = state.blobs.get(&handle).is_some_and(|entry| entry.len == len);
            if !stored && !written.contains_key(&handle) {
                Staged::write(&self.paths.tmp, &seal_blob(&self.keys, &handle, blob)?)?
                    .commit(&self.paths.blobs.join(handle.file_name()))?;
                written.insert(handle, len);
            }
            refs.push(BlobRef { handle, len });
        }
        drop(blobs);

        let now = unix_millis(self.clock.now());
        let stamp = self.device.stamp(now)?;
        let created_at = state
            .records
            .get(&id)
            .or_else(|| state.pending.get(&id))
            .map_or(now, |meta| meta.created_at);
        let header = Header {
            stamp,
            created_at,
            deleted: false,
            clear_before: None,
            body_len: body.len() as u64,
            blobs: refs.clone(),
            key: key.map(str::to_owned),
        };
        let file = RecordFile::encode(&self.keys, &id, &header, &body)?;
        let staged = Staged::write(&self.paths.tmp, &file)?;
        #[cfg(test)]
        if self.crash_before_rename.load(std::sync::atomic::Ordering::SeqCst) {
            std::mem::forget(staged);
            return Err(Error::Io(io::Error::other("simulated crash before rename")));
        }
        staged.commit(&self.paths.records.join(id.file_name()))?;

        for (handle, len) in written {
            if let Some(old) = state.blobs.insert(handle, BlobEntry { len, refs: 0 }) {
                state.total -= old.len;
            }
            state.total += len;
            self.recount_pending_refs(&mut state, &handle);
        }
        let meta = Meta::from(&header);
        state.count_refs(&meta);
        self.drop_version(&mut state, &id)?;
        state.place(id, meta);
        self.promote_pending(&mut state);
        let record = Record {
            id,
            data: serde_json::from_slice(&body)?,
            blobs: refs,
            stamp,
            created_at,
        };
        self.enforce(&mut state)?;
        Ok(record)
    }

    pub fn get(&self, id: &RecordId) -> Result<Option<Record>, Error> {
        let mut state = self.state();
        if !state.records.contains_key(id) {
            return Ok(None);
        }
        self.read_record(&mut state, id).map(Some)
    }

    pub fn list(&self, before: Option<&Cursor>, limit: usize) -> Result<Page, Error> {
        let limit = limit.clamp(1, MAX_PAGE);
        let mut state = self.state();
        let mut page = Page::default();
        let mut cursor = before.map(|cursor| (cursor.stamp, cursor.id));
        loop {
            let keys: Vec<(Stamp, RecordId)> = match cursor {
                Some(before) => state.order.range(..before),
                None => state.order.range(..),
            }
            .rev()
            .take(limit - page.records.len())
            .copied()
            .collect();
            let Some(&oldest) = keys.last() else {
                break;
            };
            for (_, id) in keys {
                match self.read_record(&mut state, &id) {
                    Ok(record) => page.records.push(record),
                    Err(Error::Corrupt(_)) => {}
                    Err(error) => return Err(error),
                }
            }
            cursor = Some(oldest);
            if page.records.len() == limit {
                break;
            }
        }
        page.next = match page.records.last() {
            Some(last) if state.order.range(..(last.stamp, last.id)).next().is_some() => Some(last.cursor()),
            _ => None,
        };
        Ok(page)
    }

    pub fn read_blob(&self, handle: &BlobHandle) -> Result<Zeroizing<Vec<u8>>, Error> {
        let mut state = self.state();
        let len = state
            .blobs
            .get(handle)
            .filter(|entry| entry.refs > 0)
            .ok_or(Error::NotFound)?
            .len;
        match self.decode_blob(handle, len) {
            Err(Error::Corrupt(what)) => {
                state.protected.remove(handle);
                let dependents: Vec<RecordId> = state
                    .records
                    .iter()
                    .filter(|(_, meta)| meta.blobs.iter().any(|blob| blob.handle == *handle))
                    .map(|(id, _)| *id)
                    .collect();
                for id in dependents {
                    self.remove(&mut state, &id)?;
                }
                Err(Error::Corrupt(what))
            }
            other => other,
        }
    }

    fn decode_blob(&self, handle: &BlobHandle, len: u64) -> Result<Zeroizing<Vec<u8>>, Error> {
        let path = self.paths.blobs.join(handle.file_name());
        let expected = BLOB_OVERHEAD + len;
        let corrupt = || Error::Corrupt(format!("blob {handle}"));
        let mut file = match File::open(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Err(corrupt()),
            other => other?,
        };
        if file.metadata()?.len() != expected {
            return Err(corrupt());
        }
        let mut bytes = Vec::with_capacity(expected as usize);
        file.read_to_end(&mut bytes)?;
        open_blob(&self.keys, handle, &bytes)
    }

    pub fn delete(&self, id: &RecordId) -> Result<bool, Error> {
        let mut state = self.state();
        let Some(created_at) = state
            .records
            .get(id)
            .or_else(|| state.pending.get(id))
            .map(|meta| meta.created_at)
        else {
            return Ok(false);
        };
        let tombstone = self.mark(id, created_at, false)?;
        #[cfg(test)]
        if self.crash_after_marking.load(std::sync::atomic::Ordering::SeqCst) {
            return Ok(true);
        }
        if state.synced {
            self.drop_version(&mut state, id)?;
            state.dead.insert(*id, tombstone);
        } else {
            self.remove(&mut state, id)?;
        }
        Ok(true)
    }

    pub fn clear(&self) -> Result<(), Error> {
        let mut state = self.state();
        let now = unix_millis(self.clock.now());
        let marker = RecordId::CLEAR_MARKER;
        let meta = self.mark(&marker, now, true)?;
        #[cfg(test)]
        if self.crash_after_marking.load(std::sync::atomic::Ordering::SeqCst) {
            return Ok(());
        }
        let before = meta.stamp;
        if state.synced {
            state.dead.insert(marker, meta);
            self.apply_clear(&mut state, before)?;
        } else {
            while let Some(id) = state.oldest().filter(|id| state.records[id].stamp < before) {
                self.remove(&mut state, &id)?;
            }
            remove_if_exists(&self.paths.records.join(marker.file_name()))?;
        }
        sync_dir(&self.paths.records)?;
        Ok(())
    }

    fn mark(&self, id: &RecordId, created_at: u64, clear: bool) -> Result<Meta, Error> {
        let stamp = self.device.stamp(unix_millis(self.clock.now()))?;
        let header = Header {
            stamp,
            created_at,
            deleted: true,
            clear_before: clear.then_some(stamp),
            body_len: 0,
            blobs: Vec::new(),
            key: None,
        };
        let file = RecordFile::encode(&self.keys, id, &header, &[])?;
        Staged::write(&self.paths.tmp, &file)?.commit(&self.paths.records.join(id.file_name()))?;
        Ok(Meta::from(&header))
    }

    pub fn sweep(&self) -> Result<usize, Error> {
        let mut state = self.state();
        self.enforce(&mut state)
    }

    fn age_start(state: &State, meta: &Meta) -> u64 {
        match state.synced {
            true => meta.stamp.hlc >> COUNTER_BITS,
            false => meta.created_at,
        }
    }

    fn enforce(&self, state: &mut State) -> Result<usize, Error> {
        let mut removed = 0;
        if let Some(cutoff) = self.age_cutoff(state) {
            let expired: Vec<RecordId> = state
                .records
                .iter()
                .chain(&state.pending)
                .filter(|(_, meta)| Self::age_start(state, meta) < cutoff)
                .map(|(id, _)| *id)
                .collect();
            for id in expired {
                self.remove(state, &id)?;
                removed += 1;
            }
        }
        while state.records.len() > state.limits.max_entries || state.total > state.limits.max_total_bytes {
            let Some(oldest) = state.oldest() else {
                break;
            };
            self.remove(state, &oldest)?;
            removed += 1;
        }
        Ok(removed)
    }

    fn age_cutoff(&self, state: &State) -> Option<u64> {
        let max_age = state.limits.max_age?;
        let now = unix_millis(self.clock.now());
        Some(now.saturating_sub(u64::try_from(max_age.as_millis()).unwrap_or(u64::MAX)))
    }

    fn read_record(&self, state: &mut State, id: &RecordId) -> Result<Record, Error> {
        match self.decode_record(state, id) {
            Err(Error::Corrupt(what)) => {
                self.remove(state, id)?;
                Err(Error::Corrupt(what))
            }
            other => other,
        }
    }

    fn decode_record(&self, state: &State, id: &RecordId) -> Result<Record, Error> {
        let meta = state.records.get(id).ok_or(Error::NotFound)?;
        let corrupt = || Error::Corrupt(format!("record {id}"));
        let bytes = match fs::read(self.paths.records.join(id.file_name())) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Err(corrupt()),
            other => other?,
        };
        let opened = open_record(&self.keys, id, &bytes).map_err(|error| match error {
            Error::NewerFormat => corrupt(),
            other => other,
        })?;
        let header = opened.header;
        if header.deleted
            || header.stamp != meta.stamp
            || header.body_len != meta.body_len
            || header.blobs != meta.blobs
        {
            return Err(corrupt());
        }
        Ok(Record {
            id: *id,
            data: serde_json::from_slice(&opened.body).map_err(|_| corrupt())?,
            blobs: header.blobs,
            stamp: header.stamp,
            created_at: header.created_at,
        })
    }

    fn remove(&self, state: &mut State, id: &RecordId) -> Result<(), Error> {
        if state.current(id).is_none() {
            return Ok(());
        }
        remove_if_exists(&self.paths.records.join(id.file_name()))?;
        self.drop_version(state, id)
    }

    fn drop_version(&self, state: &mut State, id: &RecordId) -> Result<(), Error> {
        if let Some(meta) = state.forget(id).or_else(|| state.pending.remove(id)) {
            self.release(state, meta.blobs)?;
        }
        state.dead.remove(id);
        Ok(())
    }

    fn release(&self, state: &mut State, blobs: Vec<BlobRef>) -> Result<(), Error> {
        for blob in blobs {
            let Some(entry) = state.blobs.get_mut(&blob.handle) else {
                continue;
            };
            entry.refs = entry.refs.saturating_sub(1);
            if entry.refs == 0 && !state.protected.contains(&blob.handle) {
                state.total -= entry.len;
                state.blobs.remove(&blob.handle);
                remove_if_exists(&self.paths.blobs.join(blob.handle.file_name()))?;
            }
        }
        Ok(())
    }

    fn recount_pending_refs(&self, state: &mut State, handle: &BlobHandle) {
        let refs = state
            .pending
            .values()
            .flat_map(|meta| &meta.blobs)
            .filter(|blob| blob.handle == *handle)
            .count();
        if let Some(entry) = state.blobs.get_mut(handle) {
            entry.refs += refs;
        }
    }

    fn promote_pending(&self, state: &mut State) {
        let ready: Vec<RecordId> = state
            .pending
            .iter()
            .filter(|(_, meta)| !state.missing_blobs(meta))
            .map(|(id, _)| *id)
            .collect();
        for id in ready {
            let meta = state.pending.remove(&id).expect("listed above");
            state.insert(id, meta);
        }
    }

    fn apply_clear(&self, state: &mut State, before: Stamp) -> Result<(), Error> {
        let cleared: Vec<RecordId> = state
            .records
            .iter()
            .chain(&state.pending)
            .chain(&state.dead)
            .filter(|(id, meta)| **id != RecordId::CLEAR_MARKER && meta.stamp < before)
            .map(|(id, _)| *id)
            .collect();
        for id in cleared {
            self.remove(state, &id)?;
        }
        Ok(())
    }

    #[cfg(test)]
    fn simulate_crash_before_rename(&self) {
        self.crash_before_rename
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    #[cfg(test)]
    fn simulate_crash_after_marking(&self) {
        self.crash_after_marking
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

struct Opened {
    header: Header,
    origin: DeviceId,
    body: Zeroizing<Vec<u8>>,
}

fn open_record(keys: &NamespaceKeys, id: &RecordId, bytes: &[u8]) -> Result<Opened, Error> {
    let corrupt = || Error::Corrupt(format!("record {id}"));
    let (prefix, rest) = bytes
        .split_first_chunk::<RECORD_PREFIX_LEN>()
        .ok_or_else(corrupt)?;
    match classify(RECORD_MAGIC, prefix, keys.source()) {
        Prefix::Ours => {}
        Prefix::Skip => return Err(Error::NewerFormat),
        Prefix::Damaged => return Err(corrupt()),
    }
    let origin = DeviceId(*prefix[PREFIX_LEN..].first_chunk().expect("ID length"));
    let header_len = u32::from_le_bytes(*prefix.last_chunk().expect("4 bytes")) as usize;
    if header_len > MAX_HEADER_LEN {
        return Err(corrupt());
    }
    let (header_nonce, rest) = rest.split_first_chunk::<NONCE_LEN>().ok_or_else(corrupt)?;
    let (header_ct, rest) = rest.split_at_checked(header_len).ok_or_else(corrupt)?;
    let header_plain = keys
        .open(
            header_nonce,
            &RecordFile::header_aad(keys, &origin, id),
            header_ct.to_vec(),
        )
        .ok_or_else(corrupt)?;
    let header: Header = serde_json::from_slice(&header_plain).map_err(|_| corrupt())?;
    if !header_consistent(&header, &origin, id) {
        return Err(corrupt());
    }
    let body = if header.deleted {
        if !rest.is_empty() {
            return Err(corrupt());
        }
        Zeroizing::new(Vec::new())
    } else {
        let (body_nonce, body_ct) = rest.split_first_chunk::<NONCE_LEN>().ok_or_else(corrupt)?;
        if body_ct.len() as u64 != header.body_len + TAG_LEN as u64 {
            return Err(corrupt());
        }
        keys.open(
            body_nonce,
            &RecordFile::body_aad(keys, &origin, id, header_nonce),
            body_ct.to_vec(),
        )
        .ok_or_else(corrupt)?
    };
    Ok(Opened { header, origin, body })
}

fn header_consistent(header: &Header, origin: &DeviceId, id: &RecordId) -> bool {
    let marker = *id == RecordId::CLEAR_MARKER;
    header.stamp.device == *origin
        && header.blobs.len() <= MAX_BLOBS_PER_RECORD
        && (!header.deleted || (header.body_len == 0 && header.blobs.is_empty()))
        && marker == header.clear_before.is_some()
        && (!marker || header.deleted)
}

fn seal_blob(keys: &NamespaceKeys, handle: &BlobHandle, plain: &[u8]) -> Result<Vec<u8>, Error> {
    let aad = keys.aad("blob", &[&handle.0]);
    let (nonce, ciphertext) = keys.seal_blob(&handle.0, &aad, plain)?;
    Ok(framed(BLOB_MAGIC, keys.source(), &[&nonce, &ciphertext]))
}

fn open_blob(keys: &NamespaceKeys, handle: &BlobHandle, bytes: &[u8]) -> Result<Zeroizing<Vec<u8>>, Error> {
    let corrupt = || Error::Corrupt(format!("blob {handle}"));
    let (source, nonce, ciphertext) = parse_sealed(BLOB_MAGIC, bytes).ok_or_else(corrupt)?;
    if source != Some(keys.source()) || nonce != keys.blob_nonce(&handle.0) {
        return Err(corrupt());
    }
    let plain = keys
        .open(&nonce, &keys.aad("blob", &[&handle.0]), ciphertext.to_vec())
        .ok_or_else(corrupt)?;
    if keys.blob_handle(&plain) != handle.0 {
        return Err(corrupt());
    }
    Ok(plain)
}

fn file_source(magic: &[u8; 4], path: &Path) -> Result<Option<KeySource>, Error> {
    let mut prefix = [0u8; PREFIX_LEN];
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    match file.read_exact(&mut prefix) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(error) => return Err(error.into()),
    }
    let Some(rest) = prefix.strip_prefix(magic.as_slice()) else {
        return Ok(None);
    };
    if rest[0] != VERSION {
        return Ok(None);
    }
    Ok(KeySource::from_tag(prefix.last_chunk().expect("prefix length")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MemoryKey;

    fn text(value: &str) -> NewRecord {
        NewRecord {
            data: serde_json::json!(value),
            blobs: Vec::new(),
        }
    }

    #[test]
    fn record_ids_and_cursors_round_trip() {
        let id = RecordId::random().unwrap();
        assert_eq!(id.to_string().parse::<RecordId>().unwrap(), id);
        assert_eq!(id.to_string().len(), 32);
        assert!("zz".parse::<RecordId>().is_err());
        let cursor = Cursor {
            stamp: Stamp {
                hlc: 0x0123_4567_89ab_cdef,
                device: DeviceId([5; ID_LEN]),
            },
            id,
        };
        assert_eq!(cursor.to_string().parse::<Cursor>().unwrap(), cursor);
    }

    #[test]
    fn a_crash_between_writing_and_renaming_leaves_no_trace() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::new(dir.path().join("storage"), MemoryKey::random());
        let store = storage.open("clipboard", Limits::default()).unwrap();
        let kept = store
            .put(NewRecord {
                data: serde_json::json!("kept"),
                blobs: vec![b"kept blob".to_vec()],
            })
            .unwrap();
        store.simulate_crash_before_rename();
        assert!(
            store
                .put(NewRecord {
                    data: serde_json::json!("lost"),
                    blobs: vec![b"lost blob".to_vec()],
                })
                .is_err()
        );
        let ns = dir.path().join("storage/clipboard");
        assert_eq!(fs::read_dir(ns.join("tmp")).unwrap().count(), 1);
        assert_eq!(fs::read_dir(ns.join("blobs")).unwrap().count(), 2);
        drop(store);

        let store = storage.open("clipboard", Limits::default()).unwrap();
        let report = store.open_report();
        assert_eq!(report.abandoned_writes, 1);
        assert_eq!(report.orphan_blobs, 1);
        assert_eq!(report.corrupt_records, 0);
        let page = store.list(None, 10).unwrap();
        assert_eq!(page.records, vec![kept.clone()]);
        assert_eq!(fs::read_dir(ns.join("tmp")).unwrap().count(), 0);
        assert_eq!(fs::read_dir(ns.join("blobs")).unwrap().count(), 1);
        assert_eq!(&**store.read_blob(&kept.blobs[0].handle).unwrap(), b"kept blob");
    }

    #[test]
    fn a_tombstone_left_by_a_crash_keeps_the_record_deleted_and_is_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::new(dir.path().join("storage"), MemoryKey::random());
        let store = storage.open("clipboard", Limits::default()).unwrap();
        let gone = store
            .put(NewRecord {
                data: serde_json::json!("gone"),
                blobs: vec![b"gone blob".to_vec()],
            })
            .unwrap();
        let kept = store.put(text("kept")).unwrap();
        store.simulate_crash_after_marking();
        assert!(store.delete(&gone.id).unwrap());
        let records = dir.path().join("storage/clipboard/records");
        assert_eq!(
            fs::read_dir(&records).unwrap().count(),
            2,
            "the tombstone is on disk"
        );
        drop(store);

        let store = storage.open("clipboard", Limits::default()).unwrap();
        assert_eq!(store.open_report().corrupt_records, 0);
        assert_eq!(store.open_report().orphan_blobs, 1);
        assert_eq!(store.list(None, 10).unwrap().records, vec![kept]);
        assert_eq!(fs::read_dir(&records).unwrap().count(), 1);
        assert_eq!(store.get(&gone.id).unwrap(), None);
    }

    #[test]
    fn a_clear_marker_left_by_a_crash_finishes_the_clear() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::new(dir.path().join("storage"), MemoryKey::random());
        let store = storage.open("clipboard", Limits::default()).unwrap();
        for value in ["one", "two"] {
            store.put(text(value)).unwrap();
        }
        store.simulate_crash_after_marking();
        store.clear().unwrap();
        let records = dir.path().join("storage/clipboard/records");
        assert!(records.join(RecordId::CLEAR_MARKER.file_name()).exists());
        drop(store);

        let store = storage.open("clipboard", Limits::default()).unwrap();
        assert_eq!(store.usage(), Usage::default());
        assert_eq!(fs::read_dir(&records).unwrap().count(), 0);
        let after = store.put(text("after")).unwrap();
        drop(store);
        let store = storage.open("clipboard", Limits::default()).unwrap();
        assert_eq!(store.list(None, 10).unwrap().records, vec![after]);
    }

    #[test]
    fn one_clock_orders_writes_across_namespaces_and_restarts() {
        let dir = tempfile::tempdir().unwrap();
        let key = MemoryKey::random();
        let storage = Storage::new(dir.path().join("storage"), key.clone());
        let first = storage
            .open("a", Limits::default())
            .unwrap()
            .put(text("a"))
            .unwrap();
        drop(storage);

        let storage = Storage::new(dir.path().join("storage"), key);
        let store = storage.open("b", Limits::default()).unwrap();
        let second = store.put(text("b")).unwrap();
        assert!(second.stamp > first.stamp);
        assert_eq!(second.device(), first.device());
        assert_eq!(store.device_id(), first.device());
        assert!(dir.path().join("storage.state").exists());
        assert!(!dir.path().join("storage").join("storage.state").exists());
    }

    #[test]
    fn a_closed_namespace_reopens_while_a_spawned_child_still_holds_its_descriptor() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::new(dir.path().join("storage"), MemoryKey::random());
        let store = storage.open("clipboard", Limits::default()).unwrap();
        let child = store._lock.0.try_clone().unwrap();
        drop(store);
        let store = storage.open("clipboard", Limits::default()).unwrap();
        let other_child = store._lock.0.try_clone().unwrap();
        drop(store);
        storage.discard("clipboard").unwrap();
        assert!(!dir.path().join("storage/clipboard").exists());
        drop((child, other_child));
    }
}
