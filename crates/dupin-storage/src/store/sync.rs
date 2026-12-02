use std::fs;
use std::time::Duration;

use super::{
    BlobHandle, BlobRef, Error, Meta, RecordFile, RecordId, Stamp, State, Store, header_consistent, hex,
    open_blob, open_record, unix_millis,
};
use crate::device::hlc_from_millis;
use crate::fs::Staged;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub id: RecordId,
    pub stamp: Stamp,
    pub deleted: bool,
    clear_before: Option<Stamp>,
    pub blobs: Vec<BlobRef>,
    pending: bool,
}

impl Version {
    fn new(id: RecordId, meta: &Meta, pending: bool) -> Self {
        Self {
            id,
            stamp: meta.stamp,
            deleted: meta.deleted,
            clear_before: meta.clear_before,
            blobs: meta.blobs.clone(),
            pending,
        }
    }

    pub fn is_clear_marker(&self) -> bool {
        self.id == RecordId::CLEAR_MARKER
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Imported {
    Applied,
    Pending,
    Stale,
    Held,
    Expired,
}

impl Store {
    pub fn namespace_id(&self) -> String {
        hex(self.keys.namespace_id())
    }

    pub fn versions(&self) -> Vec<Version> {
        let state = self.state();
        let live = state
            .records
            .iter()
            .map(|(id, meta)| Version::new(*id, meta, false));
        let pending = state
            .pending
            .iter()
            .map(|(id, meta)| Version::new(*id, meta, true));
        let dead = state.dead.iter().map(|(id, meta)| Version::new(*id, meta, false));
        live.chain(pending).chain(dead).collect()
    }

    pub fn raw_record(&self, id: &RecordId) -> Result<Vec<u8>, Error> {
        let state = self.state();
        if state.current(id).is_none() {
            return Err(Error::NotFound);
        }
        Ok(fs::read(self.paths.records.join(id.file_name()))?)
    }

    pub fn raw_blob(&self, handle: &BlobHandle) -> Result<Vec<u8>, Error> {
        let state = self.state();
        if !state.blobs.contains_key(handle) {
            return Err(Error::NotFound);
        }
        Ok(fs::read(self.paths.blobs.join(handle.file_name()))?)
    }

    pub fn has_blob(&self, handle: &BlobHandle) -> bool {
        self.state().blobs.contains_key(handle)
    }

    pub fn inspect(&self, id: &RecordId, bytes: &[u8]) -> Result<Version, Error> {
        let opened = open_record(&self.keys, id, bytes)?;
        Ok(Version::new(*id, &Meta::from(&opened.header), false))
    }

    pub fn wanted_blobs(&self) -> Vec<BlobRef> {
        let state = self.state();
        let mut wanted: Vec<BlobRef> = state
            .pending
            .values()
            .flat_map(|meta| &meta.blobs)
            .filter(|blob| !state.blobs.contains_key(&blob.handle))
            .copied()
            .collect();
        wanted.sort_by_key(|blob| blob.handle);
        wanted.dedup();
        wanted
    }

    pub fn import_record(&self, id: &RecordId, bytes: &[u8], max_drift: Duration) -> Result<Imported, Error> {
        let opened = open_record(&self.keys, id, bytes)?;
        if !header_consistent(&opened.header, &opened.origin, id) {
            return Err(Error::Corrupt(format!("record {id}")));
        }
        let meta = Meta::from(&opened.header);
        drop(opened);
        let mut state = self.state();
        if !state.synced {
            return Err(Error::InvalidLimits("only a synced namespace imports versions"));
        }
        let now = unix_millis(self.clock.now());
        let horizon =
            hlc_from_millis(now.saturating_add(u64::try_from(max_drift.as_millis()).unwrap_or(u64::MAX)));
        if meta.stamp.hlc > horizon {
            return Ok(Imported::Held);
        }
        if state.current(id).is_some_and(|held| held.stamp >= meta.stamp) {
            return Ok(Imported::Stale);
        }
        let marker = *id == RecordId::CLEAR_MARKER;
        if !marker && state.clear_before().is_some_and(|before| meta.stamp < before) {
            return Ok(Imported::Stale);
        }
        if !meta.deleted && !marker && self.evicted_at_once(&state, id, &meta) {
            return Ok(Imported::Expired);
        }

        Staged::write(&self.paths.tmp, bytes)?.commit(&self.paths.records.join(id.file_name()))?;
        self.device.observe(meta.stamp.hlc)?;
        let outcome = if meta.deleted {
            self.drop_version(&mut state, id)?;
            let clear_before = meta.clear_before;
            state.dead.insert(*id, meta);
            if let Some(before) = clear_before {
                self.apply_clear(&mut state, before)?;
            }
            Imported::Applied
        } else {
            let placed = meta;
            for blob in &placed.blobs {
                if let Some(entry) = state.blobs.get_mut(&blob.handle) {
                    entry.refs += 1;
                }
            }
            self.drop_version(&mut state, id)?;
            let pending = state.missing_blobs(&placed);
            if pending {
                state.pending.insert(*id, placed);
                Imported::Pending
            } else {
                state.insert(*id, placed);
                Imported::Applied
            }
        };
        self.enforce(&mut state)?;
        Ok(outcome)
    }

    fn evicted_at_once(&self, state: &State, id: &RecordId, meta: &Meta) -> bool {
        if self
            .age_cutoff(state)
            .is_some_and(|cutoff| Self::age_start(state, meta) < cutoff)
        {
            return true;
        }
        let replaces = state.records.contains_key(id);
        state.records.len() >= state.limits.max_entries
            && !replaces
            && state
                .order
                .first()
                .is_some_and(|oldest| (meta.stamp, *id) < *oldest)
    }

    pub fn import_blob(&self, handle: &BlobHandle, bytes: &[u8]) -> Result<bool, Error> {
        let mut state = self.state();
        let wanted = state
            .pending
            .values()
            .flat_map(|meta| &meta.blobs)
            .find(|blob| blob.handle == *handle)
            .map(|blob| blob.len);
        let Some(len) = wanted else {
            return Ok(false);
        };
        if state.blobs.contains_key(handle) {
            return Ok(false);
        }
        let plain = open_blob(&self.keys, handle, bytes)?;
        if plain.len() as u64 != len {
            return Err(Error::Corrupt(format!("blob {handle}")));
        }
        drop(plain);
        Staged::write(&self.paths.tmp, bytes)?.commit(&self.paths.blobs.join(handle.file_name()))?;
        state.blobs.insert(*handle, super::BlobEntry { len, refs: 0 });
        state.total += len;
        self.recount_pending_refs(&mut state, handle);
        self.promote_pending(&mut state);
        self.enforce(&mut state)?;
        Ok(true)
    }

    pub fn forget_version(&self, id: &RecordId, stamp: Stamp) -> Result<bool, Error> {
        let mut state = self.state();
        if state.current(id).is_none_or(|meta| meta.stamp != stamp) {
            return Ok(false);
        }
        self.remove(&mut state, id)?;
        Ok(true)
    }

    pub fn restamp_ahead(&self, max_drift: Duration) -> Result<Vec<RecordId>, Error> {
        let mut state = self.state();
        let now = unix_millis(self.clock.now());
        let horizon =
            hlc_from_millis(now.saturating_add(u64::try_from(max_drift.as_millis()).unwrap_or(u64::MAX)));
        let me = self.device.id();
        let ahead: Vec<RecordId> = state
            .records
            .iter()
            .chain(&state.pending)
            .chain(&state.dead)
            .filter(|(_, meta)| meta.stamp.device == me && meta.stamp.hlc > horizon)
            .map(|(id, _)| *id)
            .collect();
        for id in &ahead {
            let path = self.paths.records.join(id.file_name());
            let opened = open_record(&self.keys, id, &fs::read(&path)?)?;
            let mut header = opened.header;
            header.stamp = self.device.stamp(now)?;
            if header.clear_before.is_some() {
                header.clear_before = Some(header.stamp);
            }
            let file = RecordFile::encode(&self.keys, id, &header, &opened.body)?;
            Staged::write(&self.paths.tmp, &file)?.commit(&path)?;
            let meta = Meta::from(&header);
            if let Some(old) = state.forget(id) {
                state.insert(
                    *id,
                    Meta {
                        blobs: old.blobs,
                        ..meta
                    },
                );
            } else if let Some(old) = state.pending.get_mut(id) {
                old.stamp = meta.stamp;
            } else if let Some(old) = state.dead.get_mut(id) {
                *old = meta;
            }
        }
        Ok(ahead)
    }
}
