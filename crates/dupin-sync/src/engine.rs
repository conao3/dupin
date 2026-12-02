use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use dupin_storage::{
    BlobHandle, Clock, DeviceId, Error as StorageError, RecordId, Stamp, Storage, Store, VaultKey, Version,
};

use crate::descriptor::{self, Descriptor, MAX_DESCRIPTOR_BYTES};
use crate::error::Error;
use crate::folder::{BLOBS, DEVICES, Folder, NAMESPACES};
use crate::fsx::{Contents, Dir, Kind, id_name};
use crate::vault::{HEADER_NAME, VaultHeader};

mod pass;

pub const MAX_DRIFT: Duration = Duration::from_mins(5);
pub const TOMBSTONE_MIN_AGE: Duration = Duration::from_hours(30 * 24);
pub const INACTIVE_AFTER: Duration = Duration::from_hours(90 * 24);
pub const BLOB_UNREFERENCED_FOR: Duration = Duration::from_hours(7 * 24);
const DESCRIPTOR_INTERVAL: Duration = Duration::from_secs(60);
const MAX_RECORD_FILE: u64 = 64 * 1024 * 1024 + 128 * 1024;
const MAX_BLOB_FILE: u64 = 64 * 1024 * 1024 + 1024;
const COUNTER_BITS: u32 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Lww,
    PerDevice,
}

pub trait Fold: Send + Sync {
    fn fold(&self, store: &Store, own: DeviceId, leaving: DeviceId) -> Result<(), StorageError>;
}

pub struct Namespace<'a> {
    pub name: &'a str,
    pub store: &'a Store,
    pub mode: Mode,
    pub fold: Option<&'a dyn Fold>,
}

#[derive(Debug, Clone, Default)]
pub struct DeviceInfo {
    pub name: String,
    pub platform: String,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceStatus {
    pub id: DeviceId,
    pub name: String,
    pub seen_at: u64,
    pub inactive: bool,
    pub retired: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Report {
    pub exported: usize,
    pub imported: usize,
    pub removed: usize,
    pub clock_ahead: BTreeSet<DeviceId>,
    pub unreadable: Vec<String>,
    pub not_arrived: usize,
    pub losing_vault: bool,
    pub newer_format: bool,
    pub newer_epoch: bool,
    pub reminted: bool,
    pub left: Vec<String>,
    pub changed: BTreeSet<String>,
    pub blocked_adoption: BTreeSet<DeviceId>,
    pub devices: Vec<DeviceStatus>,
}

#[derive(Clone)]
struct Seen {
    len: u64,
    modified: SystemTime,
    version: Version,
}

#[derive(Clone)]
struct Found {
    dir: DeviceId,
    name: String,
    version: Version,
}

struct Scan {
    files: Vec<Found>,
    damaged: BTreeSet<DeviceId>,
    blobs: HashSet<BlobHandle>,
    blob_junk: Vec<String>,
    own_conflict: bool,
}

pub struct Engine {
    folder: Folder,
    storage: Arc<Storage>,
    vault: VaultKey,
    header: VaultHeader,
    info: DeviceInfo,
    clock: Arc<dyn Clock>,
    own: Descriptor,
    own_loaded: bool,
    descriptor_written: Option<(u64, Descriptor)>,
    cache: HashMap<(String, DeviceId, String), Seen>,
    unreferenced_since: HashMap<(String, BlobHandle), u64>,
    dataless: Option<DownloadRequest>,
    staging_cleared: Option<DeviceId>,
}

type DownloadRequest = Box<dyn Fn(&str) + Send + Sync>;

fn millis(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
}

fn duration_ms(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

fn rec_name(id: &RecordId) -> String {
    format!("{id}.rec")
}

impl Engine {
    pub fn new(
        folder: Folder,
        storage: Arc<Storage>,
        vault: VaultKey,
        header: VaultHeader,
        info: DeviceInfo,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, Error> {
        if !header.verify(&vault) {
            return Err(Error::BadHeader("the header is not this vault key's".into()));
        }
        storage.hold_vault_key(vault.clone());
        Ok(Self {
            folder,
            storage,
            vault,
            header,
            info,
            clock,
            own: Descriptor::default(),
            own_loaded: false,
            descriptor_written: None,
            cache: HashMap::new(),
            unreferenced_since: HashMap::new(),
            dataless: None,
            staging_cleared: None,
        })
    }

    pub fn on_dataless(&mut self, request: impl Fn(&str) + Send + Sync + 'static) {
        self.dataless = Some(Box::new(request));
    }

    pub fn folder_path(&self) -> &std::path::Path {
        self.folder.path()
    }

    pub fn key_mode(&self) -> crate::vault::KeyMode {
        self.header.mode
    }

    #[cfg(test)]
    pub(crate) fn vault(&self) -> &VaultKey {
        &self.vault
    }

    pub fn retire(&mut self, device: DeviceId) -> Result<(), Error> {
        let hlc = self.storage.clock_hlc()?;
        self.own.retired.insert(device, hlc);
        Ok(())
    }

    fn now(&self) -> u64 {
        millis(self.clock.now())
    }

    fn me(&self) -> Result<DeviceId, Error> {
        Ok(self.storage.device_id()?)
    }

    pub fn run(&mut self, namespaces: &[Namespace<'_>], leaving: &[&str]) -> Result<Report, Error> {
        let mut report = Report::default();
        if !self.check_vault(&mut report)? {
            return Ok(report);
        }
        let mut me = self.me()?;
        if self.staging_cleared != Some(me) {
            self.folder
                .root()
                .create_dir(crate::folder::STAGING)?
                .remove_tree(&me.to_string())?;
            self.staging_cleared = Some(me);
        }
        let devices_dir = self.folder.root().create_dir(DEVICES)?;
        let mut others = self.read_descriptors(&devices_dir, me, &mut report)?;

        let retired_by_others: Option<u64> = others
            .values()
            .filter_map(|descriptor| descriptor.retired.get(&me).copied())
            .max();
        if let Some(hlc) = retired_by_others {
            me = self.rejoin_as_new_device(me, hlc, namespaces)?;
            report.reminted = true;
            others.remove(&me);
        }

        if self.storage.reset_clock_if_ahead(MAX_DRIFT)? {
            for namespace in namespaces {
                namespace.store.restamp_ahead(MAX_DRIFT)?;
            }
        }

        let mut retired: BTreeMap<DeviceId, u64> = self.own.retired.clone();
        for descriptor in others.values() {
            for (device, hlc) in &descriptor.retired {
                retired.entry(*device).or_insert(*hlc);
            }
        }
        retired.remove(&me);
        self.own.retired = retired.clone();

        for namespace in namespaces {
            let nsid = namespace.store.namespace_id();
            self.own.namespaces.insert(nsid.clone());
            self.own.leaving.remove(&nsid);
            self.sync_namespace(namespace, &nsid, me, &others, &retired, &mut report)?;
            if report.reminted {
                break;
            }
        }
        if report.reminted {
            return Ok(report);
        }
        for name in leaving {
            self.leave(name, me, &others, &mut report)?;
        }
        self.collect_retired(me, &others, &retired, &devices_dir)?;

        self.own.format = descriptor::FORMAT;
        self.own.name = self.info.name.clone();
        self.own.platform = self.info.platform.clone();
        self.own.version = self.info.version.clone();
        self.own.epoch = self.vault.epoch();
        self.own.seen_at = self.storage.clock_hlc()?;
        self.write_descriptor(&devices_dir, me)?;

        let now = self.now();
        let mut devices: Vec<DeviceStatus> = others
            .iter()
            .map(|(id, descriptor)| {
                let seen = descriptor.seen_at >> COUNTER_BITS;
                DeviceStatus {
                    id: *id,
                    name: descriptor.name.clone(),
                    seen_at: seen,
                    inactive: now.saturating_sub(seen) > duration_ms(INACTIVE_AFTER),
                    retired: retired.contains_key(id),
                }
            })
            .collect();
        devices.sort_by_key(|device| device.id);
        report.devices = devices;
        Ok(report)
    }

    fn check_vault(&mut self, report: &mut Report) -> Result<bool, Error> {
        let headers = self.folder.headers()?;
        let parsed: Vec<(&String, &VaultHeader)> = headers
            .iter()
            .filter_map(|(name, header)| header.as_ref().ok().map(|header| (name, header)))
            .collect();
        if headers
            .iter()
            .any(|(_, header)| matches!(header, Err(Error::NewerFormat)))
        {
            report.newer_format = true;
            return Ok(false);
        }
        let winner = parsed.iter().map(|(_, header)| header.id).min();
        if winner.is_some_and(|winner| winner < self.vault.id()) {
            report.losing_vault = true;
            return Ok(false);
        }
        if parsed
            .iter()
            .any(|(_, header)| header.id == self.vault.id() && header.epoch > self.vault.epoch())
        {
            report.newer_epoch = true;
            return Ok(false);
        }
        let canonical_ours = parsed
            .iter()
            .any(|(name, header)| name.as_str() == HEADER_NAME && header.verify(&self.vault));
        let me = self.me()?;
        if !canonical_ours {
            let staging = self.folder.staging(me)?;
            self.folder
                .root()
                .write_atomic(HEADER_NAME, &self.header.encode(), &staging)?;
        }
        for (name, _) in &parsed {
            if name.as_str() != HEADER_NAME {
                self.folder.root().remove(name)?;
            }
        }
        Ok(true)
    }

    fn read_descriptors(
        &mut self,
        devices: &Dir,
        me: DeviceId,
        report: &mut Report,
    ) -> Result<BTreeMap<DeviceId, Descriptor>, Error> {
        let mut found = BTreeMap::new();
        for entry in devices.entries()? {
            let Some(id) = id_name::<16>(&entry.name, ".dev") else {
                continue;
            };
            if entry.kind != Kind::File {
                continue;
            }
            let device: DeviceId = dupin_storage_device(id);
            match devices.read(&entry.name, MAX_DESCRIPTOR_BYTES)? {
                Contents::Bytes(bytes) => match Descriptor::open(&bytes, &self.vault, device) {
                    Some(descriptor) if device == me => {
                        if !self.own_loaded {
                            self.own = descriptor;
                        }
                    }
                    Some(descriptor) => {
                        if descriptor.format > descriptor::FORMAT {
                            report.newer_format = true;
                        }
                        found.insert(device, descriptor);
                    }
                    None => report.unreadable.push(format!("{DEVICES}/{}", entry.name)),
                },
                Contents::Missing => {}
                Contents::Unavailable => {
                    report.not_arrived += 1;
                    self.request_download(&format!("{DEVICES}/{}", entry.name));
                }
            }
        }
        self.own_loaded = true;
        Ok(found)
    }

    fn request_download(&self, path: &str) {
        if let Some(request) = &self.dataless {
            request(path);
        }
    }

    fn write_descriptor(&mut self, devices: &Dir, me: DeviceId) -> Result<(), Error> {
        let now = self.now();
        let due = match &self.descriptor_written {
            None => true,
            Some((at, written)) => {
                let acted_on_by_others = |descriptor: &Descriptor| Descriptor {
                    seen_at: 0,
                    acks: BTreeMap::new(),
                    ..descriptor.clone()
                };
                let others_must_see_now = acted_on_by_others(written) != acted_on_by_others(&self.own);
                let routine_update_due =
                    *written != self.own && now.saturating_sub(*at) >= duration_ms(DESCRIPTOR_INTERVAL);
                others_must_see_now || routine_update_due
            }
        };
        if !due {
            return Ok(());
        }
        let staging = self.folder.staging(me)?;
        devices.write_atomic(&format!("{me}.dev"), &self.own.seal(&self.vault, me), &staging)?;
        self.descriptor_written = Some((now, self.own.clone()));
        Ok(())
    }

    fn rejoin_as_new_device(
        &mut self,
        old: DeviceId,
        retired_at: u64,
        namespaces: &[Namespace<'_>],
    ) -> Result<DeviceId, Error> {
        let new = self.storage.remint_device_id()?;
        for namespace in namespaces {
            self.storage.set_left_at(
                namespace.name,
                Some(Stamp {
                    hlc: retired_at,
                    device: old,
                }),
            )?;
        }
        self.own = Descriptor::default();
        self.descriptor_written = None;
        self.cache.retain(|(_, dir, _), _| *dir != old);
        Ok(new)
    }

    fn scan(
        &mut self,
        nsid: &str,
        ns_dir: &Dir,
        me: DeviceId,
        store: &Store,
        report: &mut Report,
    ) -> Result<Scan, Error> {
        let mut scan = Scan {
            files: Vec::new(),
            damaged: BTreeSet::new(),
            blobs: HashSet::new(),
            blob_junk: Vec::new(),
            own_conflict: false,
        };
        for entry in ns_dir.entries()? {
            if entry.kind != Kind::Dir {
                continue;
            }
            if entry.name == BLOBS {
                let Some(blobs) = ns_dir.open_dir(BLOBS)? else {
                    continue;
                };
                for blob in blobs.entries()? {
                    if blob.kind != Kind::File {
                        continue;
                    }
                    match id_name::<32>(&blob.name, ".blob") {
                        Some(handle) => {
                            scan.blobs.insert(handle_from(handle));
                        }
                        None if blob
                            .name
                            .get(..64)
                            .is_some_and(|prefix| id_name::<32>(prefix, "").is_some()) =>
                        {
                            scan.blob_junk.push(blob.name);
                        }
                        None => {}
                    }
                }
                continue;
            }
            let Some(device) = id_name::<16>(&entry.name, "").map(dupin_storage_device) else {
                continue;
            };
            let Some(dir) = ns_dir.open_dir(&entry.name)? else {
                continue;
            };
            for file in dir.entries()? {
                if file.kind != Kind::File {
                    continue;
                }
                let Some(id) = id_name::<16>(&file.name, ".rec").map(record_id) else {
                    if device == me && looks_like_a_copy(&file.name) {
                        scan.own_conflict = true;
                        let canonical = format!("{}.rec", file.name.get(..32).unwrap_or_default());
                        if dir.stat(&canonical)?.is_some() {
                            dir.remove(&file.name)?;
                        }
                    }
                    continue;
                };
                let key = (nsid.to_owned(), device, file.name.clone());
                if let Some(seen) = self.cache.get(&key)
                    && seen.len == file.len
                    && seen.modified == file.modified
                {
                    scan.files.push(Found {
                        dir: device,
                        name: file.name,
                        version: seen.version.clone(),
                    });
                    continue;
                }
                if file.dataless {
                    report.not_arrived += 1;
                    self.request_download(&format!("{NAMESPACES}/{nsid}/{device}/{}", file.name));
                    continue;
                }
                let bytes = match dir.read(&file.name, MAX_RECORD_FILE)? {
                    Contents::Bytes(bytes) => bytes,
                    Contents::Missing => continue,
                    Contents::Unavailable => {
                        report.not_arrived += 1;
                        continue;
                    }
                };
                match store.inspect(&id, &bytes) {
                    Ok(version) => {
                        self.cache.insert(
                            key,
                            Seen {
                                len: file.len,
                                modified: file.modified,
                                version: version.clone(),
                            },
                        );
                        scan.files.push(Found {
                            dir: device,
                            name: file.name,
                            version,
                        });
                    }
                    Err(StorageError::NewerFormat) => {
                        report.newer_format = true;
                        scan.damaged.insert(device);
                    }
                    Err(_) => {
                        report
                            .unreadable
                            .push(format!("{NAMESPACES}/{nsid}/{device}/{}", file.name));
                        scan.damaged.insert(device);
                    }
                }
            }
        }
        Ok(scan)
    }

    fn leave(
        &mut self,
        name: &str,
        me: DeviceId,
        others: &BTreeMap<DeviceId, Descriptor>,
        report: &mut Report,
    ) -> Result<(), Error> {
        let nsid = self.vault.namespace_id(name);
        let Some(ns_dir) = self
            .folder
            .root()
            .open_dir(NAMESPACES)?
            .and_then(|ns| ns.open_dir(&nsid).ok().flatten())
        else {
            self.own.namespaces.remove(&nsid);
            self.own.leaving.remove(&nsid);
            report.left.push(name.to_owned());
            return Ok(());
        };
        if ns_dir.open_dir(&me.to_string())?.is_none() {
            self.own.namespaces.remove(&nsid);
            self.own.leaving.remove(&nsid);
            report.left.push(name.to_owned());
            return Ok(());
        }
        if !self.own.leaving.contains(&nsid) {
            self.own.leaving.insert(nsid.clone());
            if self.storage.left_at(name)?.is_none() {
                let hlc = self.storage.clock_hlc()?;
                self.storage.set_left_at(name, Some(Stamp { hlc, device: me }))?;
            }
        }
        let remaining: Vec<&Descriptor> = others
            .iter()
            .filter(|(id, descriptor)| descriptor.takes_part(&nsid) && !self.own.retired.contains_key(id))
            .map(|(_, descriptor)| descriptor)
            .collect();
        let alone = remaining.is_empty();
        let taken_over = remaining
            .iter()
            .all(|descriptor| descriptor.adopted.get(&nsid).is_some_and(|set| set.contains(&me)));
        if taken_over {
            if !alone {
                ns_dir.remove_tree(&me.to_string())?;
                report.removed += 1;
            }
            self.own.namespaces.remove(&nsid);
            self.own.leaving.remove(&nsid);
            self.own.acks.remove(&nsid);
            report.left.push(name.to_owned());
        }
        Ok(())
    }

    fn collect_retired(
        &mut self,
        me: DeviceId,
        others: &BTreeMap<DeviceId, Descriptor>,
        retired: &BTreeMap<DeviceId, u64>,
        devices: &Dir,
    ) -> Result<(), Error> {
        let live_lowest = others
            .keys()
            .filter(|id| !retired.contains_key(id))
            .copied()
            .chain([me])
            .min();
        if live_lowest != Some(me) {
            return Ok(());
        }
        let Some(ns_root) = self.folder.root().open_dir(NAMESPACES)? else {
            return Ok(());
        };
        for device in retired.keys() {
            let mut left = false;
            for entry in ns_root.entries()? {
                if entry.kind == Kind::Dir
                    && let Some(ns) = ns_root.open_dir(&entry.name)?
                    && ns.open_dir(&device.to_string())?.is_some()
                {
                    left = true;
                }
            }
            if !left {
                devices.remove(&format!("{device}.dev"))?;
            }
        }
        Ok(())
    }
}

fn looks_like_a_copy(name: &str) -> bool {
    name.len() > 36
        && name
            .get(..32)
            .is_some_and(|prefix| id_name::<16>(prefix, "").is_some())
        && name.ends_with(".rec")
}

fn dupin_storage_device(bytes: [u8; 16]) -> DeviceId {
    crate::fsx::hex(&bytes)
        .parse()
        .expect("32 hex digits are a device ID")
}

fn record_id(bytes: [u8; 16]) -> RecordId {
    crate::fsx::hex(&bytes)
        .parse()
        .expect("32 hex digits are a record ID")
}

fn handle_from(bytes: [u8; 32]) -> BlobHandle {
    crate::fsx::hex(&bytes)
        .parse()
        .expect("64 hex digits are a blob handle")
}
