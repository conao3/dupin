use std::sync::Arc;

use dupin_broker::{ClipboardAccess, Request, StorageOp};
use dupin_host_services::clipboard::Write;
use serde::Deserialize;
use serde_json::Value;

use super::storage::{blob_handle, handle_for};
use super::{Nothing, Op, bounded};
use crate::services::Failure;
use crate::{Asker, Session};

const MAX_CLIPBOARD_TEXT_BYTES: usize = 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClipWrite {
    #[serde(rename = "type")]
    kind: Option<String>,
    text: Option<String>,
    blob: Option<String>,
    files: Option<Vec<FileWrite>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileWrite {
    path: String,
    handle: String,
}

impl Session {
    pub(super) fn clipboard(&self, op: &Op<'_>) -> Result<Value, Failure> {
        match op.method {
            "read" => {
                let Nothing {} = op.decode()?;
                let permit = self.permit(&Request::Clipboard(ClipboardAccess::Read), op.asker)?;
                let clip = self.bridge.services.clipboard.read()?;
                self.release(&permit, op.asker)?;
                Ok(clip.unwrap_or(Value::Null))
            }
            "write" => {
                self.write_clipboard(op.decode()?, op.asker)?;
                Ok(Value::Null)
            }
            _ => Err(op.unknown()),
        }
    }

    fn write_clipboard(&self, write: ClipWrite, asker: Asker<'_>) -> Result<(), Failure> {
        let clipboard = &self.bridge.services.clipboard;
        let shape = |kind: &str| {
            Failure::invalid(format!(
                "a `{kind}` copy takes only what `clipboard.write` documents for it"
            ))
        };
        match (write.kind.as_deref(), write.text, write.blob, write.files) {
            (None | Some("text"), Some(text), None, None) => {
                bounded(&text, "text", MAX_CLIPBOARD_TEXT_BYTES)?;
                if text.is_empty() {
                    return Err(Failure::invalid("the text is empty"));
                }
                let permit = self.permit(&Request::Clipboard(ClipboardAccess::Write), asker)?;
                self.perform(&permit, asker, || clipboard.write_text(&text))
            }
            (Some("image"), None, Some(blob), None) => {
                let permit = self.permit(&Request::Clipboard(ClipboardAccess::Write), asker)?;
                let handle = blob_handle(&blob, "`blob` is a stored blob's handle")?;
                let (read, namespace) = self.open_storage(StorageOp::Read, asker)?;
                let data = namespace.with(|store| store.read_blob(&handle))?;
                let image = Write::image(data.to_vec()).map_err(Failure::from)?;
                self.release(&read, asker)?;
                let Write::Image(image) = image else {
                    unreachable!("`Write::image` makes an image");
                };
                self.perform(&permit, asker, || clipboard.write_image(image))
            }
            (Some("files"), None, None, Some(files)) => {
                let permit = self.permit(&Request::Clipboard(ClipboardAccess::Write), asker)?;
                let (read, namespace) = self.open_storage(StorageOp::Read, asker)?;
                let paths = files
                    .iter()
                    .map(|file| {
                        let expected = namespace.with(|store| Ok(handle_for(store, &file.path)))?;
                        if expected != file.handle {
                            return Err(Failure::new(
                                "out-of-scope",
                                "only files a clipboard watch delivered, with their handles, can be copied",
                            ));
                        }
                        Ok(std::path::PathBuf::from(&file.path))
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let write = Write::copied_files(paths).map_err(Failure::from)?;
                self.release(&read, asker)?;
                let Write::CopiedFiles(paths) = write else {
                    unreachable!("`Write::copied_files` makes files");
                };
                self.perform(&permit, asker, || clipboard.write_files(&paths))
            }
            (Some(kind @ ("text" | "image" | "files")), ..) => Err(shape(kind)),
            _ => Err(Failure::invalid(
                "write `{ type: \"text\", text }`, `{ type: \"image\", blob }` or `{ type: \"files\", files }`",
            )),
        }
    }

    pub(super) fn clip(&self, token: &str) -> Result<Arc<Vec<u8>>, Failure> {
        self.bridge
            .clips
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(&self.package)
            .filter(|staged| staged.token == token)
            .map(|staged| staged.png.clone())
            .ok_or_else(|| {
                Failure::new(
                    "not-found",
                    "that clipboard image is gone; only the latest change's can be stored",
                )
            })
    }
}
