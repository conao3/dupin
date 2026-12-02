use std::mem::DropGuard;
use std::sync::{Arc, Mutex};

use dupin_broker::OsAccess;

use super::{Content, FileRef, Limits, MAX_URL_BYTES, Pasteboard, Peek, SOURCE_TYPE, Watch, Write};
use crate::service::ServiceError;

type Watcher = Arc<dyn Fn(Peek) + Send + Sync>;

#[derive(Default)]
struct FixtureState {
    access: Option<OsAccess>,
    peek: Peek,
    source: Option<String>,
    content: Option<Content>,
    reads: usize,
    written: Vec<Write>,
}

#[derive(Default)]
pub struct Fixture {
    state: Mutex<FixtureState>,
    watchers: Arc<Mutex<Vec<(u64, Watcher)>>>,
    next: Mutex<u64>,
}

impl Fixture {
    pub fn new(access: OsAccess) -> Self {
        let fixture = Self::default();
        fixture.set_access(access);
        fixture
    }

    pub fn set_access(&self, access: OsAccess) {
        self.state.lock().unwrap().access = Some(access);
    }

    pub fn copy(&self, content: Content, types: &[&str], app: Option<&str>, source: Option<&str>) {
        let peek = {
            let mut state = self.state.lock().unwrap();
            let change = state.peek.change + 1;
            let mut all: Vec<String> = types.iter().map(|kind| (*kind).to_owned()).collect();
            if source.is_some() {
                all.push(SOURCE_TYPE.into());
            }
            state.peek = Peek {
                change,
                types: all,
                apps: Some(app.into_iter().map(str::to_owned).collect()),
            };
            state.source = source.map(str::to_owned);
            state.content = Some(content);
            state.peek.clone()
        };
        let watchers: Vec<Watcher> = self
            .watchers
            .lock()
            .unwrap()
            .iter()
            .map(|(_, watcher)| watcher.clone())
            .collect();
        for watcher in watchers {
            watcher(peek.clone());
        }
    }

    pub fn forget_apps(&self) {
        self.state.lock().unwrap().peek.apps = None;
    }

    pub fn reads(&self) -> usize {
        self.state.lock().unwrap().reads
    }

    pub fn written(&self) -> Vec<Write> {
        self.state.lock().unwrap().written.clone()
    }

    pub fn watches(&self) -> usize {
        self.watchers.lock().unwrap().len()
    }
}

impl Pasteboard for Fixture {
    fn access(&self) -> OsAccess {
        self.state
            .lock()
            .unwrap()
            .access
            .unwrap_or(OsAccess::NotDetermined)
    }

    fn peek(&self) -> Peek {
        self.state.lock().unwrap().peek.clone()
    }

    fn source(&self) -> Option<String> {
        self.state.lock().unwrap().source.clone()
    }

    fn read(&self, change: i64, limits: &Limits) -> Option<Content> {
        let mut state = self.state.lock().unwrap();
        state.reads += 1;
        if state.peek.change != change {
            return None;
        }
        let content = state.content.clone()?;
        let fits = match &content {
            Content::Text { text } => text.len() <= limits.text_bytes,
            Content::Url { url } => url.len() <= MAX_URL_BYTES,
            Content::Files { files } => files.len() <= limits.files,
            Content::Image { data, .. } => data.len() <= limits.image_bytes,
        };
        fits.then_some(content)
    }

    fn write(&self, content: &Write) -> Result<(), ServiceError> {
        let mut state = self.state.lock().unwrap();
        state.written.push(content.clone());
        state.peek = Peek {
            change: state.peek.change + 1,
            types: Vec::new(),
            apps: Some(Vec::new()),
        };
        state.source = None;
        state.content = Some(match content {
            Write::Text(text) => Content::Text { text: text.clone() },
            Write::Url(url) => Content::Url { url: url.clone() },
            Write::Image(image) => Content::Image {
                media_type: image.format.media_type().into(),
                width: 0,
                height: 0,
                data: image.bytes.clone(),
            },
            Write::Files(files) => Content::Files {
                files: files.paths().iter().map(|path| FileRef::new(path)).collect(),
            },
            Write::CopiedFiles(paths) => Content::Files {
                files: paths.iter().map(|path| FileRef::new(path)).collect(),
            },
        });
        Ok(())
    }

    fn watch(&self, changed: Box<dyn Fn(Peek) + Send + Sync>) -> Result<Watch, ServiceError> {
        let id = {
            let mut next = self.next.lock().unwrap();
            *next += 1;
            *next
        };
        self.watchers.lock().unwrap().push((id, Arc::from(changed)));
        Ok(Watch::new(DropGuard::new(
            Arc::downgrade(&self.watchers),
            move |watchers| {
                if let Some(watchers) = watchers.upgrade() {
                    watchers.lock().unwrap().retain(|(w, _)| *w != id);
                }
            },
        )))
    }
}
