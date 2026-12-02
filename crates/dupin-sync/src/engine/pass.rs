use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use dupin_storage::{BlobHandle, DeviceId, Imported, RecordId, Stamp, Store, Version};

use super::{
    BLOB_UNREFERENCED_FOR, COUNTER_BITS, Engine, Found, MAX_BLOB_FILE, MAX_DRIFT, MAX_RECORD_FILE, Mode,
    Namespace, Report, Scan, TOMBSTONE_MIN_AGE, duration_ms, rec_name, record_id,
};
use crate::descriptor::{Ack, Descriptor};
use crate::error::Error;
use crate::folder::{BLOBS, NAMESPACES};
use crate::fsx::{Contents, Dir, id_name};

struct Pass<'a> {
    namespace: &'a Namespace<'a>,
    nsid: &'a str,
    me: DeviceId,
    others: &'a BTreeMap<DeviceId, Descriptor>,
    retired: &'a BTreeMap<DeviceId, u64>,
    ns_dir: Dir,
    own_dir: Dir,
    blobs_dir: Dir,
    staging: Dir,
    previous: Option<DeviceId>,
    scan: Scan,
    participants: BTreeSet<DeviceId>,
    leavers: BTreeSet<DeviceId>,
    ignored: BTreeSet<DeviceId>,
    files_outside_ignored_devices: Vec<usize>,
}

struct Exported {
    carried: HashSet<RecordId>,
    versions: Vec<Version>,
}

impl Engine {
    pub(super) fn sync_namespace(
        &mut self,
        namespace: &Namespace<'_>,
        nsid: &str,
        me: DeviceId,
        others: &BTreeMap<DeviceId, Descriptor>,
        retired: &BTreeMap<DeviceId, u64>,
        report: &mut Report,
    ) -> Result<(), Error> {
        let pass = self.open_pass(namespace, nsid, me, others, retired, report)?;
        let local: HashMap<RecordId, Stamp> = pass
            .store()
            .versions()
            .into_iter()
            .map(|v| (v.id, v.stamp))
            .collect();
        if pass.another_machine_writes_as_this_device(&local) {
            self.remint_for(namespace.name, me, report)?;
            return Ok(());
        }

        self.import(&pass, &local, report)?;
        self.import_blobs(&pass, report)?;

        let newest = pass.newest();
        if let Some(left) = self.storage.left_at(namespace.name)? {
            pass.rejoin(&newest, left)?;
            self.storage.set_left_at(namespace.name, None)?;
        }

        if report.newer_format {
            return Ok(());
        }

        let exported = pass.export(&newest, report)?;
        let now = self.share_blobs(&pass, &exported.versions)?;
        pass.collect_tombstones(&exported.carried, now, report)?;
        self.adopt_leavers(&pass, report)?;
        pass.drop_departed()?;
        Ok(())
    }

    fn open_pass<'a>(
        &mut self,
        namespace: &'a Namespace<'a>,
        nsid: &'a str,
        me: DeviceId,
        others: &'a BTreeMap<DeviceId, Descriptor>,
        retired: &'a BTreeMap<DeviceId, u64>,
        report: &mut Report,
    ) -> Result<Pass<'a>, Error> {
        let ns_root = self.folder.root().create_dir(NAMESPACES)?;
        let ns_dir = ns_root.create_dir(nsid)?;
        let own_dir = ns_dir.create_dir(&me.to_string())?;
        let blobs_dir = ns_dir.create_dir(BLOBS)?;
        let staging = self.folder.staging(me)?;
        let previous = self.storage.previous_device_id()?;
        let scan = self.scan(nsid, &ns_dir, me, namespace.store, report)?;

        let participants: BTreeSet<DeviceId> = others
            .iter()
            .filter(|(id, descriptor)| descriptor.takes_part(nsid) && !retired.contains_key(id))
            .map(|(id, _)| *id)
            .collect();
        let leavers: BTreeSet<DeviceId> = others
            .iter()
            .filter(|(_, descriptor)| descriptor.leaving.contains(nsid))
            .map(|(id, _)| *id)
            .chain(retired.keys().copied())
            .filter(|id| *id != me)
            .collect();
        let adopted = |descriptor: &Descriptor, device: &DeviceId| {
            descriptor
                .adopted
                .get(nsid)
                .is_some_and(|set| set.contains(device))
        };
        let ignored: BTreeSet<DeviceId> = leavers
            .iter()
            .filter(|device| {
                adopted(&self.own, device)
                    && participants
                        .iter()
                        .all(|participant| adopted(&others[participant], device))
            })
            .copied()
            .collect();
        let files_outside_ignored_devices = scan
            .files
            .iter()
            .enumerate()
            .filter(|(_, found)| !ignored.contains(&found.dir))
            .map(|(index, _)| index)
            .collect();
        Ok(Pass {
            namespace,
            nsid,
            me,
            others,
            retired,
            ns_dir,
            own_dir,
            blobs_dir,
            staging,
            previous,
            scan,
            participants,
            leavers,
            ignored,
            files_outside_ignored_devices,
        })
    }

    fn remint_for(&mut self, name: &str, old: DeviceId, report: &mut Report) -> Result<(), Error> {
        self.storage.remint_device_id()?;
        self.storage
            .set_left_at(name, Some(Stamp { hlc: 0, device: old }))?;
        self.own = Descriptor::default();
        self.descriptor_written = None;
        report.reminted = true;
        Ok(())
    }

    fn import(
        &mut self,
        pass: &Pass<'_>,
        local: &HashMap<RecordId, Stamp>,
        report: &mut Report,
    ) -> Result<(), Error> {
        let store = pass.store();
        let mut acks = BTreeSet::new();
        for found in pass.files() {
            if found.dir == pass.me {
                continue;
            }
            let version = &found.version;
            if version.deleted && !version.is_clear_marker() {
                acks.insert(Ack {
                    id: version.id,
                    stamp: version.stamp,
                });
            }
            if local.get(&version.id).is_some_and(|held| *held >= version.stamp) {
                continue;
            }
            let dir = pass.ns_dir.open_dir(&found.dir.to_string())?;
            let Some(Contents::Bytes(bytes)) = dir
                .map(|dir| dir.read(&found.name, MAX_RECORD_FILE))
                .transpose()?
            else {
                continue;
            };
            match store.import_record(&version.id, &bytes, MAX_DRIFT) {
                Ok(Imported::Applied | Imported::Pending) => {
                    report.imported += 1;
                    report.changed.insert(pass.namespace.name.to_owned());
                }
                Ok(Imported::Held) => {
                    report.clock_ahead.insert(version.stamp.device);
                }
                Ok(Imported::Stale | Imported::Expired) => {}
                Err(_) => report
                    .unreadable
                    .push(format!("{NAMESPACES}/{}/{}/{}", pass.nsid, found.dir, found.name)),
            }
        }
        self.own.acks.insert(pass.nsid.to_owned(), acks);
        Ok(())
    }

    fn import_blobs(&self, pass: &Pass<'_>, report: &mut Report) -> Result<(), Error> {
        let store = pass.store();
        for blob in store.wanted_blobs() {
            if !pass.scan.blobs.contains(&blob.handle) {
                continue;
            }
            let name = format!("{}.blob", blob.handle);
            let path = format!("{NAMESPACES}/{}/{BLOBS}/{name}", pass.nsid);
            match pass.blobs_dir.read(&name, MAX_BLOB_FILE)? {
                Contents::Bytes(bytes) => {
                    if store.import_blob(&blob.handle, &bytes).is_err() {
                        report.unreadable.push(path);
                    }
                }
                Contents::Unavailable => {
                    report.not_arrived += 1;
                    self.request_download(&path);
                }
                Contents::Missing => {}
            }
        }
        Ok(())
    }

    fn share_blobs(&mut self, pass: &Pass<'_>, versions: &[Version]) -> Result<u64, Error> {
        let store = pass.store();
        let mut referenced: HashSet<BlobHandle> = HashSet::new();
        for version in versions {
            for blob in &version.blobs {
                referenced.insert(blob.handle);
                if !pass.scan.blobs.contains(&blob.handle) && store.has_blob(&blob.handle) {
                    let name = format!("{}.blob", blob.handle);
                    match pass
                        .blobs_dir
                        .create_new(&name, &store.raw_blob(&blob.handle)?, &pass.staging)
                    {
                        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                        other => other?,
                    }
                }
            }
        }
        for found in pass.files() {
            referenced.extend(found.version.blobs.iter().map(|blob| blob.handle));
        }
        let now = self.now();
        for handle in &pass.scan.blobs {
            let key = (pass.nsid.to_owned(), *handle);
            if referenced.contains(handle) {
                self.unreferenced_since.remove(&key);
                continue;
            }
            let since = *self.unreferenced_since.entry(key.clone()).or_insert(now);
            if now.saturating_sub(since) >= duration_ms(BLOB_UNREFERENCED_FOR) {
                pass.blobs_dir.remove(&format!("{handle}.blob"))?;
                self.unreferenced_since.remove(&key);
            }
        }
        for junk in &pass.scan.blob_junk {
            if pass
                .scan
                .blobs
                .iter()
                .any(|handle| junk.starts_with(&handle.to_string()))
            {
                pass.blobs_dir.remove(junk)?;
            }
        }
        Ok(now)
    }

    fn adopt_leavers(&mut self, pass: &Pass<'_>, report: &mut Report) -> Result<(), Error> {
        for leaver in &pass.leavers {
            if self
                .own
                .adopted
                .get(pass.nsid)
                .is_some_and(|set| set.contains(leaver))
            {
                continue;
            }
            if pass.scan.damaged.contains(leaver) {
                report.blocked_adoption.insert(*leaver);
                continue;
            }
            let complete = match pass.namespace.mode {
                Mode::PerDevice => {
                    if pass.lowest_remaining() == Some(pass.me)
                        && let Some(fold) = pass.namespace.fold
                    {
                        fold.fold(pass.store(), pass.me, *leaver)?;
                    }
                    true
                }
                Mode::Lww => pass.take_over(*leaver, report)?,
            };
            if complete {
                self.own
                    .adopted
                    .entry(pass.nsid.to_owned())
                    .or_default()
                    .insert(*leaver);
            } else {
                report.blocked_adoption.insert(*leaver);
            }
        }
        Ok(())
    }
}

impl Pass<'_> {
    fn store(&self) -> &Store {
        self.namespace.store
    }

    fn files(&self) -> impl Iterator<Item = &Found> {
        self.files_outside_ignored_devices
            .iter()
            .map(|&index| &self.scan.files[index])
    }

    fn own_files(&self) -> HashMap<RecordId, &Found> {
        self.files()
            .filter(|found| found.dir == self.me)
            .map(|found| (found.version.id, found))
            .collect()
    }

    fn lowest_remaining(&self) -> Option<DeviceId> {
        self.participants.iter().copied().chain([self.me]).min()
    }

    fn another_machine_writes_as_this_device(&self, local: &HashMap<RecordId, Stamp>) -> bool {
        self.scan.own_conflict
            || self.files().any(|found| {
                found.dir == self.me
                    && found.version.stamp.device == self.me
                    && local
                        .get(&found.version.id)
                        .is_some_and(|held| *held < found.version.stamp)
            })
    }

    fn newest(&self) -> HashMap<RecordId, Stamp> {
        let mut newest: HashMap<RecordId, Stamp> = HashMap::new();
        for found in self.files() {
            let entry = newest.entry(found.version.id).or_insert(found.version.stamp);
            *entry = (*entry).max(found.version.stamp);
        }
        newest
    }

    fn rejoin(&self, newest: &HashMap<RecordId, Stamp>, left: Stamp) -> Result<(), Error> {
        let store = self.store();
        for version in store.versions() {
            let in_folder = newest
                .get(&version.id)
                .is_some_and(|newest| *newest >= version.stamp);
            let written_since = (version.stamp.device == self.me || version.stamp.device == left.device)
                && version.stamp.hlc > left.hlc;
            if !in_folder && !written_since {
                store.forget_version(&version.id, version.stamp)?;
            }
        }
        Ok(())
    }

    fn export(&self, newest: &HashMap<RecordId, Stamp>, report: &mut Report) -> Result<Exported, Error> {
        let store = self.store();
        let own_files = self.own_files();
        let versions = store.versions();
        let mut carried: HashSet<RecordId> = HashSet::new();
        for version in &versions {
            let ours = version.stamp.device == self.me;
            let adopted = own_files
                .get(&version.id)
                .is_some_and(|found| found.version.stamp == version.stamp);
            let orphaned_previous = self.previous == Some(version.stamp.device)
                && newest
                    .get(&version.id)
                    .is_none_or(|newest| *newest < version.stamp);
            if !(ours || adopted || orphaned_previous) {
                continue;
            }
            carried.insert(version.id);
            if adopted {
                continue;
            }
            let bytes = store.raw_record(&version.id)?;
            if bytes.len() as u64 > MAX_RECORD_FILE {
                continue;
            }
            self.own_dir
                .write_atomic(&rec_name(&version.id), &bytes, &self.staging)?;
            report.exported += 1;
        }
        for found in own_files.values() {
            if !carried.contains(&found.version.id) {
                self.own_dir.remove(&found.name)?;
                report.removed += 1;
            }
        }
        let own_prefix = format!("{NAMESPACES}/{}/{}/", self.nsid, self.me);
        let damaged_own: Vec<String> = report
            .unreadable
            .iter()
            .filter_map(|path| path.strip_prefix(&own_prefix))
            .map(str::to_owned)
            .collect();
        for name in damaged_own {
            if id_name::<16>(&name, ".rec")
                .map(record_id)
                .is_none_or(|id| !carried.contains(&id))
            {
                self.own_dir.remove(&name)?;
            }
        }
        Ok(Exported { carried, versions })
    }

    fn collect_tombstones(
        &self,
        carried: &HashSet<RecordId>,
        now: u64,
        report: &mut Report,
    ) -> Result<(), Error> {
        for found in self.own_files().values() {
            let version = &found.version;
            if !version.deleted || version.is_clear_marker() || !carried.contains(&version.id) {
                continue;
            }
            let old_enough =
                now.saturating_sub(version.stamp.hlc >> COUNTER_BITS) >= duration_ms(TOMBSTONE_MIN_AGE);
            let ack = Ack {
                id: version.id,
                stamp: version.stamp,
            };
            let acknowledged = self.participants.iter().all(|participant| {
                self.others[participant]
                    .acks
                    .get(self.nsid)
                    .is_some_and(|acks| acks.contains(&ack))
            });
            let no_older = self
                .files()
                .filter(|other| other.version.id == version.id)
                .all(|other| other.version.stamp >= version.stamp);
            if old_enough && acknowledged && no_older {
                self.own_dir.remove(&found.name)?;
                self.store().forget_version(&version.id, version.stamp)?;
                report.removed += 1;
            }
        }
        Ok(())
    }

    fn take_over(&self, leaver: DeviceId, report: &mut Report) -> Result<bool, Error> {
        let current: HashMap<RecordId, Stamp> = self
            .store()
            .versions()
            .into_iter()
            .map(|v| (v.id, v.stamp))
            .collect();
        let mut complete = true;
        for found in self.scan.files.iter().filter(|found| found.dir == leaver) {
            let version = &found.version;
            match current.get(&version.id) {
                Some(held) if *held == version.stamp => {}
                Some(held) if *held > version.stamp => continue,
                _ if version.is_clear_marker() => continue,
                _ => {
                    complete = false;
                    continue;
                }
            }
            let elsewhere = self.files().any(|other| {
                other.dir != leaver
                    && !self.leavers.contains(&other.dir)
                    && other.version.id == version.id
                    && other.version.stamp >= version.stamp
            });
            if elsewhere {
                continue;
            }
            let Some(dir) = self.ns_dir.open_dir(&leaver.to_string())? else {
                complete = false;
                continue;
            };
            match dir.read(&found.name, MAX_RECORD_FILE)? {
                Contents::Bytes(bytes) => {
                    self.own_dir.write_atomic(&found.name, &bytes, &self.staging)?;
                    report.exported += 1;
                }
                _ => complete = false,
            }
        }
        Ok(complete)
    }

    fn drop_departed(&self) -> Result<(), Error> {
        if self.namespace.mode == Mode::PerDevice {
            let store = self.store();
            for version in store.versions() {
                if self.ignored.contains(&version.stamp.device) {
                    store.forget_version(&version.id, version.stamp)?;
                }
            }
        }
        if self.lowest_remaining() == Some(self.me) {
            for device in self
                .ignored
                .iter()
                .filter(|device| self.retired.contains_key(device))
            {
                self.ns_dir.remove_tree(&device.to_string())?;
            }
        }
        Ok(())
    }
}
