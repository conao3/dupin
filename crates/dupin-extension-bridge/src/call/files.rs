use dupin_broker::{ConsentState, FilesAccess, FilesKind, Request, Scope, ScopeKey, ScopeName};
use dupin_host_services::files;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Op, bounded, scope_name};
use crate::services::Failure;
use crate::{Asker, Session};

const MAX_PATH_BYTES: usize = 4096;
const DEFAULT_READ_BYTES: usize = 256 * 1024;
const MAX_READ_BYTES: usize = 2 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FilesArgs {
    scope: String,
    #[serde(default)]
    path: String,
    limit: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RootArgs {
    scope: String,
}

impl Session {
    pub(super) fn files(&self, op: &Op<'_>) -> Result<Value, Failure> {
        match op.method {
            "read" => self.access(op.decode()?, FilesAccess::Read, op.asker),
            "list" => self.access(op.decode()?, FilesAccess::List, op.asker),
            "root" => self.root(op.decode()?, op.asker),
            _ => Err(op.unknown()),
        }
    }

    fn missing_declared(&self, name: &ScopeName) -> Result<(), Failure> {
        let key = ScopeKey::Files(name.clone());
        let declared = self
            .bridge
            .lock()
            .broker
            .consents(&self.package)
            .into_iter()
            .find(|(scope, state)| scope.key() == key && *state == ConsentState::Undecided)
            .and_then(|(scope, _)| scope.declared_path().cloned());
        let (Some(declared), Some(home)) = (declared, self.bridge.home()) else {
            return Ok(());
        };
        if declared.resolve(&home).symlink_metadata().is_err() {
            return Err(Failure::new("not-found", format!("{declared} doesn't exist")));
        }
        Ok(())
    }

    fn access(&self, args: FilesArgs, access: FilesAccess, asker: Asker<'_>) -> Result<Value, Failure> {
        let name = scope_name(&args.scope)?;
        bounded(&args.path, "path", MAX_PATH_BYTES)?;
        self.missing_declared(&name)?;
        let permit = self.permit(
            &Request::Files {
                scope: name.clone(),
                access,
                path: args.path.clone(),
            },
            asker,
        )?;
        let (Scope::Files { kind, .. }, Some(binding)) = (permit.scope(), permit.binding()) else {
            return Err(Failure::new(
                "failed",
                "the permit doesn't name a picked file or folder",
            ));
        };
        let kind = match kind {
            FilesKind::File => files::ScopeKind::File,
            FilesKind::Directory => files::ScopeKind::Directory,
        };
        let generation = permit.generation();
        let table = self.bridge.files(&self.package);
        let mut table = table.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let table = &mut *table;
        let table = table.get_or_insert_with(|| (generation, files::Files::new()));
        if table.0 != generation {
            *table = (generation, files::Files::new());
        }
        let table = &mut table.1;
        let picked = table
            .scopes()
            .find(|scope| scope.name() == name.as_str())
            .is_some_and(|scope| scope.kind() == kind);
        if !picked {
            let scope = files::Scope::pick(name.as_str(), kind, binding).map_err(file_failure)?;
            table.grant(scope);
        }
        let target = files::Target::Path {
            scope: name.as_str(),
            path: &args.path,
        };
        let value = match access {
            FilesAccess::Read => {
                let limit = args
                    .limit
                    .map_or(DEFAULT_READ_BYTES, |limit| (limit as usize).min(MAX_READ_BYTES));
                let contents = table.read(target, limit).map_err(file_failure)?;
                json!({
                    "text": String::from_utf8_lossy(&contents.bytes),
                    "size": contents.size,
                    "truncated": contents.truncated,
                    "handle": contents.handle.to_string(),
                })
            }
            FilesAccess::List => {
                let limit = args
                    .limit
                    .map_or(files::DEFAULT_LIST_ENTRIES, |limit| limit as usize);
                let listing = table.list(target, limit).map_err(file_failure)?;
                let entries: Vec<_> = listing
                    .entries
                    .iter()
                    .map(|entry| {
                        json!({
                            "name": entry.name,
                            "kind": match entry.kind {
                                files::EntryKind::File => "file",
                                files::EntryKind::Directory => "directory",
                                files::EntryKind::Symlink => "symlink",
                                files::EntryKind::Other => "other",
                            },
                            "size": entry.size,
                            "handle": entry.handle.map(|handle| handle.to_string()),
                        })
                    })
                    .collect();
                json!({ "entries": entries, "truncated": listing.truncated })
            }
        };
        self.release(&permit, asker)?;
        Ok(value)
    }

    fn root(&self, args: RootArgs, asker: Asker<'_>) -> Result<Value, Failure> {
        let name = scope_name(&args.scope)?;
        self.missing_declared(&name)?;
        let key = ScopeKey::Files(name.clone());
        let access = self
            .bridge
            .lock()
            .broker
            .consents(&self.package)
            .into_iter()
            .find_map(|(scope, _)| match scope {
                Scope::Files { access, .. } if scope.key() == key => access.first().copied(),
                _ => None,
            })
            .unwrap_or(FilesAccess::Read);
        let permit = self.permit(
            &Request::Files {
                scope: name,
                access,
                path: String::new(),
            },
            asker,
        )?;
        let binding = permit
            .binding()
            .ok_or_else(|| Failure::new("failed", "the permit doesn't name a file or folder"))?;
        let shown = self
            .bridge
            .shown_roots
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(binding)
            .cloned();
        let path = match shown {
            Some(shown) => shown,
            None => binding
                .to_str()
                .ok_or_else(|| Failure::new("failed", "the bound path isn't UTF-8"))?
                .to_owned(),
        };
        self.release(&permit, asker)?;
        Ok(json!({ "path": path }))
    }
}

fn file_failure(error: files::FileError) -> Failure {
    let code = match error {
        files::FileError::InvalidPath(_) | files::FileError::InvalidScopeName => "invalid",
        files::FileError::NotFound => "not-found",
        files::FileError::ScopeChanged => "scope-changed",
        _ => "failed",
    };
    Failure::new(code, error.to_string())
}
