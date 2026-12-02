use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{Accessory, Detail, Item, Page, form::Form};

pub trait Provider: Send + Sync + 'static {
    fn search(&self, request: &Request, emit: &mut dyn FnMut(Vec<Item>)) -> Result<(), ProviderError>;

    fn search_batches(&self, request: &Request, emit: &mut dyn FnMut(Batch)) -> Result<(), ProviderError> {
        self.search(request, &mut |items| emit(items.into()))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Batch {
    pub items: Vec<Item>,
    pub section: Option<String>,
    pub details: HashMap<String, Arc<Detail>>,
    pub details_when_selected: bool,
    pub accessories: HashMap<String, Vec<Accessory>>,
    pub empty_text: Option<String>,
    pub form: Option<Arc<Form>>,
}

impl Batch {
    pub fn section(title: impl Into<String>, items: Vec<Item>) -> Self {
        Self {
            items,
            section: Some(title.into()),
            ..Self::default()
        }
    }

    #[cfg(test)]
    pub(crate) fn with_detail(mut self, id: impl Into<String>, detail: Detail) -> Self {
        self.details.insert(id.into(), Arc::new(detail));
        self
    }

    pub(crate) fn is_plain(&self) -> bool {
        self.section.is_none()
            && self.details.is_empty()
            && self.accessories.is_empty()
            && self.empty_text.is_none()
            && self.form.is_none()
    }
}

impl From<Vec<Item>> for Batch {
    fn from(items: Vec<Item>) -> Self {
        Self {
            items,
            ..Self::default()
        }
    }
}

pub struct Request {
    pub query: String,
    pub folder: Option<PathBuf>,
    pub page: Option<Page>,
    pub limit: usize,
    generation: u64,
    current: Arc<AtomicU64>,
}

impl Request {
    pub(crate) fn new(
        query: String,
        folder: Option<PathBuf>,
        page: Option<Page>,
        limit: usize,
        generation: u64,
        current: Arc<AtomicU64>,
    ) -> Self {
        Request {
            query,
            folder,
            page,
            limit,
            generation,
            current,
        }
    }

    pub fn detached(query: impl Into<String>, limit: usize) -> Self {
        Request::new(query.into(), None, None, limit, 1, Arc::new(AtomicU64::new(1)))
    }

    pub fn detached_page(query: impl Into<String>, page: Page, limit: usize) -> Self {
        Request::new(
            query.into(),
            None,
            Some(page),
            limit,
            1,
            Arc::new(AtomicU64::new(1)),
        )
    }

    pub fn is_cancelled(&self) -> bool {
        self.current.load(Ordering::Acquire) != self.generation
    }

    pub fn cancellation(&self) -> Cancellation {
        Cancellation {
            generation: self.generation,
            current: self.current.clone(),
        }
    }
}

#[derive(Clone)]
pub struct Cancellation {
    generation: u64,
    current: Arc<AtomicU64>,
}

impl Cancellation {
    pub fn is_cancelled(&self) -> bool {
        self.current.load(Ordering::Acquire) != self.generation
    }
}

#[derive(Debug)]
pub struct ProviderError;
