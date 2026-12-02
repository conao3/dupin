use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use dupin_broker::{Permit, Request, Scope, StorageOp};
use serde::Deserialize;
use serde_json::{Value, json};

use super::authority::revoked;
use super::{Nothing, Op};
use crate::services::Failure;
use crate::{Asker, Session, failure_for};

const MAX_KEY_BYTES: usize = 256;
const MAX_BLOBS: usize = 16;
const DEFAULT_PAGE: usize = 50;
const MAX_PAGE: usize = 200;
const MAX_PAGE_BYTES: u64 = 2 * 1024 * 1024;
const FILE_HANDLE_PURPOSE: &str = "clipboard file";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Put {
    data: Value,
    #[serde(default)]
    blobs: Vec<BlobArg>,
    key: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum BlobArg {
    Bytes(String),
    Clip { clip: String },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Id {
    id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListArgs {
    before: Option<String>,
    limit: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Handle {
    handle: String,
}

impl Session {
    pub(super) fn storage(&self, op: &Op<'_>) -> Result<Value, Failure> {
        let asker = op.asker;
        match op.method {
            "put" => {
                let Put { data, blobs, key } = op.decode()?;
                if let Some(key) = &key
                    && (key.is_empty() || key.len() > MAX_KEY_BYTES)
                {
                    return Err(Failure::invalid(format!("a key is 1–{MAX_KEY_BYTES} bytes")));
                }
                let record = new_record(data, blobs, |token| self.clip(token))?;
                let (permit, namespace) = self.open_storage(StorageOp::Write, asker)?;
                let record = self.perform(&permit, asker, || {
                    namespace.with(|store| match &key {
                        Some(key) => store.upsert_within_limits(key, record),
                        None => store.put_within_limits(record),
                    })
                })?;
                Ok(record_json(record))
            }
            "get" => {
                let Id { id } = op.decode()?;
                let id = record_id(&id)?;
                let (permit, namespace) = self.open_storage(StorageOp::Read, asker)?;
                let record = namespace.with(|store| store.get(&id))?;
                self.release(&permit, asker)?;
                Ok(record.map_or(Value::Null, record_json))
            }
            "list" => {
                let ListArgs { before, limit } = op.decode()?;
                let before = before.as_deref().map(cursor).transpose()?;
                let limit = limit.map_or(DEFAULT_PAGE, |limit| (limit as usize).clamp(1, MAX_PAGE));
                let (permit, namespace) = self.open_storage(StorageOp::Read, asker)?;
                let page = namespace.with(|store| store.list(before.as_ref(), limit))?;
                self.release(&permit, asker)?;
                Ok(page_json(page))
            }
            "readBlob" => {
                let Handle { handle } = op.decode()?;
                let handle = blob_handle(&handle, "not a blob handle")?;
                let (permit, namespace) = self.open_storage(StorageOp::Read, asker)?;
                let bytes = namespace.with(|store| store.read_blob(&handle))?;
                self.release(&permit, asker)?;
                Ok(json!({ "data": BASE64.encode(&*bytes) }))
            }
            "delete" => {
                let Id { id } = op.decode()?;
                let id = record_id(&id)?;
                let (permit, namespace) = self.open_storage(StorageOp::Delete, asker)?;
                let deleted = self.perform(&permit, asker, || namespace.with(|store| store.delete(&id)))?;
                Ok(json!({ "deleted": deleted }))
            }
            "clear" => {
                let Nothing {} = op.decode()?;
                let (permit, namespace) = self.open_storage(StorageOp::Delete, asker)?;
                self.perform(&permit, asker, || namespace.with(dupin_storage::Store::clear))?;
                Ok(Value::Null)
            }
            "usage" => {
                let Nothing {} = op.decode()?;
                let (permit, namespace) = self.open_storage(StorageOp::Read, asker)?;
                let usage = namespace.with(|store| Ok(store.usage()))?;
                self.release(&permit, asker)?;
                let limits = storage_limits(&permit)?;
                Ok(json!({
                    "entries": usage.entries,
                    "bytes": usage.bytes,
                    "quotaBytes": limits.max_total_bytes,
                    "retentionDays": limits.max_age.map(|age| age.as_secs() / (24 * 60 * 60)),
                }))
            }
            _ => Err(op.unknown()),
        }
    }

    pub(super) fn open_storage(
        &self,
        op: StorageOp,
        asker: Asker<'_>,
    ) -> Result<(Permit, Arc<crate::storage::Namespace>), Failure> {
        let permit = self.permit(&Request::Storage { op }, asker)?;
        let store = self.open_namespace(&permit)?;
        Ok((permit, store))
    }

    fn open_namespace(&self, permit: &Permit) -> Result<Arc<crate::storage::Namespace>, Failure> {
        let storage = &self.bridge.services.storage;
        let synced = storage.synced_name(&self.package).filter(|_| {
            let state = self.bridge.lock();
            matches!(
                state
                    .broker
                    .check(&self.package, &self.revision, &Request::StorageSync, self.trigger),
                dupin_broker::Decision::Allow(_)
            )
        });
        storage.open(&self.namespace, storage_limits(permit)?, synced.as_deref())
    }

    pub(crate) fn file_handle(&self, path: &str) -> Option<String> {
        let permit = {
            let state = self.bridge.lock();
            match state.broker.check(
                &self.package,
                &self.revision,
                &Request::Storage { op: StorageOp::Read },
                self.trigger,
            ) {
                dupin_broker::Decision::Allow(permit) => permit,
                _ => return None,
            }
        };
        let namespace = self.open_namespace(&permit).ok()?;
        namespace.with(|store| Ok(handle_for(store, path))).ok()
    }

    pub(crate) fn read_image<R>(
        &self,
        image: &crate::ImageRef<'_>,
        read: impl FnOnce(crate::ImageData<'_>) -> R,
    ) -> Result<R, Failure> {
        let permit = {
            let state = self.bridge.lock();
            if state.broker.generation(&self.package) != Some(self.generation) {
                return Err(revoked());
            }
            match state.broker.check(
                &self.package,
                &self.revision,
                &Request::Storage { op: StorageOp::Read },
                self.trigger,
            ) {
                dupin_broker::Decision::Allow(permit) => permit,
                dupin_broker::Decision::Deny(denial) => return Err(failure_for(&denial)),
                dupin_broker::Decision::NeedsConsent(_) => {
                    return Err(
                        Failure::new("needs-consent", "the package may not read its storage yet")
                            .scope("storage"),
                    );
                }
            }
        };
        let namespace = self.open_namespace(&permit)?;
        let result = match image {
            crate::ImageRef::Blob(handle) => {
                let handle = blob_handle(handle, "not a blob handle")?;
                let bytes = namespace.with(|store| store.read_blob(&handle))?;
                self.release(&permit, Asker::dupin())?;
                read(crate::ImageData::Bytes(&bytes))
            }
            crate::ImageRef::File { path, handle } => {
                let expected = namespace.with(|store| Ok(handle_for(store, path)))?;
                if expected != *handle {
                    return Err(Failure::new(
                        "out-of-scope",
                        "only files a clipboard watch delivered, with their handles, can be drawn",
                    ));
                }
                self.release(&permit, Asker::dupin())?;
                read(crate::ImageData::File(std::path::Path::new(path)))
            }
        };
        Ok(result)
    }
}

pub(super) fn handle_for(store: &dupin_storage::Store, path: &str) -> String {
    store.host_tag(FILE_HANDLE_PURPOSE, path)
}

pub(super) fn blob_handle(text: &str, invalid: &'static str) -> Result<dupin_storage::BlobHandle, Failure> {
    text.parse().map_err(|_| Failure::invalid(invalid))
}

fn new_record(
    data: Value,
    blobs: Vec<BlobArg>,
    clip: impl Fn(&str) -> Result<Arc<Vec<u8>>, Failure>,
) -> Result<dupin_storage::NewRecord, Failure> {
    if blobs.len() > MAX_BLOBS {
        return Err(Failure::new(
            "too-large",
            format!("a record carries at most {MAX_BLOBS} blobs"),
        ));
    }
    let too_large = || {
        Failure::new(
            "too-large",
            format!(
                "a record's JSON and blobs are at most {} bytes",
                crate::storage::MAX_ITEM_BYTES
            ),
        )
    };
    let mut sent = data.to_string().len();
    let blobs = blobs
        .into_iter()
        .map(|blob| match blob {
            BlobArg::Bytes(blob) => {
                let bytes = BASE64
                    .decode(blob)
                    .map_err(|_| Failure::invalid("a blob must be Base64"))?;
                sent += bytes.len();
                Ok(bytes)
            }
            BlobArg::Clip { clip: token } => Ok(clip(&token)?.as_ref().clone()),
        })
        .collect::<Result<Vec<_>, Failure>>()?;
    if sent as u64 > crate::storage::MAX_ITEM_BYTES {
        return Err(too_large());
    }
    Ok(dupin_storage::NewRecord { data, blobs })
}

fn storage_limits(permit: &Permit) -> Result<dupin_storage::Limits, Failure> {
    match permit.scope() {
        Scope::Storage {
            quota_bytes,
            retention_days,
        } => Ok(crate::storage::limits(*quota_bytes, *retention_days)),
        _ => Err(Failure::new("failed", "the permit isn't for storage")),
    }
}

fn record_id(id: &str) -> Result<dupin_storage::RecordId, Failure> {
    id.parse().map_err(|_| Failure::invalid("not a record ID"))
}

fn cursor(text: &str) -> Result<dupin_storage::Cursor, Failure> {
    text.parse().map_err(|_| Failure::invalid("not a page cursor"))
}

fn record_json(record: dupin_storage::Record) -> Value {
    let created_at = record
        .created_at()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64);
    let blobs: Vec<Value> = record
        .blobs
        .iter()
        .map(|blob| json!({ "handle": blob.handle.to_string(), "size": blob.len }))
        .collect();
    json!({
        "id": record.id.to_string(),
        "createdAt": created_at,
        "data": record.data,
        "blobs": blobs,
    })
}

fn page_json(page: dupin_storage::Page) -> Value {
    let total = page.records.len();
    let mut bytes = 0;
    let mut records = Vec::new();
    let mut next = page.next;
    for record in page.records {
        bytes += record.data.to_string().len() as u64;
        if !records.is_empty() && bytes > MAX_PAGE_BYTES {
            break;
        }
        records.push(record);
    }
    if records.len() < total {
        next = records.last().map(dupin_storage::Record::cursor);
    }
    json!({
        "records": records.into_iter().map(record_json).collect::<Vec<_>>(),
        "next": next.map(|cursor| cursor.to_string()),
    })
}
