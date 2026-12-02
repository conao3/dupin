use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};

use dupin_core::{HostImage, HostImageSource};
use dupin_extension_bridge::{Bridge, ImageData, ImageRef, PackageId};
use rune::{AppHandle, Image};

use super::Ui;

const ROW_PIXELS: (u32, u32) = (64, 64);
const PREVIEW_PIXELS: (u32, u32) = (1280, 2 * PREVIEW_HEIGHT as u32);
pub const PREVIEW_HEIGHT: f32 = 200.0;
const MAX_PREVIEWS: usize = 3;
const MAX_FAILED: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Size {
    Row,
    Preview,
}

impl Size {
    fn pixels(self) -> (u32, u32) {
        match self {
            Size::Row => ROW_PIXELS,
            Size::Preview => PREVIEW_PIXELS,
        }
    }
}

type Key = (HostImage, Size);

pub enum Preview<'a> {
    Ready(&'a Image),
    Loading,
    Failed,
}

pub(super) struct Job {
    pub image: HostImage,
    pub size: Size,
    pub package: PackageId,
}

#[derive(Default)]
struct Queue {
    waiting: VecDeque<Job>,
    running: Option<Key>,
    worker: bool,
}

pub(crate) struct Thumbnails {
    queue: Arc<Mutex<Queue>>,
    previews: HashMap<HostImage, Image>,
    order: VecDeque<HostImage>,
    failed: HashSet<Key>,
}

impl Thumbnails {
    pub(super) fn new() -> Self {
        Self {
            queue: Arc::default(),
            previews: HashMap::new(),
            order: VecDeque::new(),
            failed: HashSet::new(),
        }
    }

    pub(crate) fn preview(&self, image: &HostImage) -> Preview<'_> {
        match self.previews.get(image) {
            Some(preview) => Preview::Ready(preview),
            None if self.failed.contains(&(image.clone(), Size::Preview)) => Preview::Failed,
            None => Preview::Loading,
        }
    }

    pub(super) fn has_preview(&self, image: &HostImage) -> bool {
        self.previews.contains_key(image)
    }

    pub(super) fn retry_failed(&mut self) {
        self.failed.clear();
    }

    pub(super) fn want(&mut self, jobs: Vec<Job>, bridge: &Bridge, me: &AppHandle<Ui>) {
        let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        queue.waiting = jobs
            .into_iter()
            .filter(|job| {
                let key = (job.image.clone(), job.size);
                !self.failed.contains(&key) && queue.running.as_ref() != Some(&key)
            })
            .collect();
        if queue.waiting.is_empty() || queue.worker {
            return;
        }
        queue.worker = true;
        drop(queue);
        let (queue, bridge, me) = (self.queue.clone(), bridge.clone(), me.clone());
        let spawned = std::thread::Builder::new()
            .name("thumbnails".into())
            .spawn(move || work(&queue, &bridge, &me));
        if spawned.is_err() {
            self.queue.lock().unwrap_or_else(PoisonError::into_inner).worker = false;
        }
    }

    pub(super) fn keep_preview(&mut self, image: HostImage, decoded: Image) {
        self.order.retain(|kept| *kept != image);
        self.order.push_back(image.clone());
        self.previews.insert(image, decoded);
        while self.order.len() > MAX_PREVIEWS {
            if let Some(oldest) = self.order.pop_front() {
                self.previews.remove(&oldest);
            }
        }
    }

    pub(super) fn failed(&mut self, image: HostImage, size: Size) {
        if self.failed.len() >= MAX_FAILED {
            self.failed.clear();
        }
        self.failed.insert((image, size));
    }
}

fn work(queue: &Mutex<Queue>, bridge: &Bridge, me: &AppHandle<Ui>) {
    loop {
        let job = {
            let mut queue = queue.lock().unwrap_or_else(PoisonError::into_inner);
            queue.running = None;
            let Some(job) = queue.waiting.pop_front() else {
                queue.worker = false;
                return;
            };
            queue.running = Some((job.image.clone(), job.size));
            job
        };
        let png = thumbnail(bridge, &job);
        let Job { image, size, .. } = job;
        me.update(move |ui, _| ui.thumbnail_made(image, size, png));
    }
}

fn thumbnail(bridge: &Bridge, job: &Job) -> Option<Vec<u8>> {
    let image = match &job.image.source {
        HostImageSource::Blob(handle) => ImageRef::Blob(handle),
        HostImageSource::File { path, handle } => ImageRef::File {
            path: path.to_str()?,
            handle,
        },
    };
    let fit = job.size.pixels();
    let made = bridge.read_image(&job.package, &image, |data| match data {
        ImageData::Bytes(bytes) => crate::platform::thumbnail::from_bytes(bytes, fit),
        ImageData::File(path) => crate::platform::thumbnail::from_file(path, fit),
    });
    match made {
        Ok(png) => png,
        Err(failure) => {
            if !matches!(failure.code(), "needs-consent" | "disabled" | "not-found") {
                crate::log::warn(&format!(
                    "extension {}: couldn't draw an image: {}",
                    job.image.extension,
                    failure.code()
                ));
            }
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preview_that_failed_keeps_no_space_until_access_changes() {
        let image = HostImage {
            extension: "clipboard-history".into(),
            source: HostImageSource::Blob("handle".into()),
        };
        let mut thumbnails = Thumbnails::new();
        assert!(matches!(thumbnails.preview(&image), Preview::Loading));
        thumbnails.failed(image.clone(), Size::Row);
        assert!(matches!(thumbnails.preview(&image), Preview::Loading));
        thumbnails.failed(image.clone(), Size::Preview);
        assert!(matches!(thumbnails.preview(&image), Preview::Failed));
        thumbnails.retry_failed();
        assert!(matches!(thumbnails.preview(&image), Preview::Loading));
    }
}
