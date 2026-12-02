use std::sync::Mutex;

use dupin_broker::{OsAccess, OsPermission};
use serde::{Deserialize, Serialize};

use crate::service::{Authority, ServiceError, bounded};

pub const PERMISSION: OsPermission = OsPermission::Accessibility;
pub const MAX_DISPLAYS: usize = 32;
pub const MAX_COORDINATE: f64 = 1_000_000.0;
pub const MAX_LENGTH: f64 = 100_000.0;
pub const MAX_NAME_BYTES: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Frame {
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self { x, y, width, height }
    }

    pub fn is_valid(self) -> bool {
        [self.x, self.y, self.width, self.height]
            .into_iter()
            .all(f64::is_finite)
            && self.x.abs() <= MAX_COORDINATE
            && self.y.abs() <= MAX_COORDINATE
            && self.width > 0.0
            && self.height > 0.0
            && self.width <= MAX_LENGTH
            && self.height <= MAX_LENGTH
    }

    fn overlaps(self, other: Self) -> bool {
        let width = (self.x + self.width).min(other.x + other.width) - self.x.max(other.x);
        let height = (self.y + self.height).min(other.y + other.height) - self.y.max(other.y);
        width > 0.0 && height > 0.0
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Display {
    pub frame: Frame,
    pub visible_frame: Frame,
    pub scale: f64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct App {
    pub name: String,
    #[serde(default)]
    pub bundle_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Window {
    pub frame: Frame,
    pub app: App,
}

pub trait Windows: Send + Sync {
    fn access(&self) -> OsAccess;
    fn displays(&self) -> Result<Vec<Display>, ServiceError>;
    fn focused(&self) -> Result<Option<Window>, ServiceError>;
    fn set_frame(&self, frame: Frame, authority: Authority<'_>) -> Result<Frame, ServiceError>;
}

pub struct Service<W> {
    backend: W,
}

impl<W: Windows> Service<W> {
    pub fn new(backend: W) -> Self {
        Self { backend }
    }

    pub fn backend(&self) -> &W {
        &self.backend
    }

    pub fn displays(&self) -> Result<Vec<Display>, ServiceError> {
        let mut displays: Vec<Display> = self
            .backend
            .displays()?
            .into_iter()
            .filter(|display| {
                display.frame.is_valid()
                    && display.visible_frame.is_valid()
                    && display.scale.is_finite()
                    && display.scale > 0.0
            })
            .collect();
        displays.truncate(MAX_DISPLAYS);
        Ok(displays)
    }

    pub fn focused(&self) -> Result<Option<Window>, ServiceError> {
        self.allowed()?;
        Ok(self
            .backend
            .focused()?
            .filter(|window| window.frame.is_valid())
            .map(|window| Window {
                app: App {
                    name: bounded(window.app.name, MAX_NAME_BYTES),
                    bundle_id: window.app.bundle_id.filter(|id| id.len() <= MAX_NAME_BYTES),
                },
                ..window
            }))
    }

    pub fn set_frame(&self, frame: Frame, authority: Authority<'_>) -> Result<Frame, ServiceError> {
        if !frame.is_valid() {
            return Err(ServiceError::Invalid(format!(
                "a frame is finite, within {MAX_COORDINATE} points of the primary display and \
                 from above 0 to {MAX_LENGTH} points wide and tall"
            )));
        }
        let displays = self.displays()?;
        if !displays.iter().any(|display| display.frame.overlaps(frame)) {
            return Err(ServiceError::OutOfScope(
                "the frame lies off every display".into(),
            ));
        }
        self.allowed()?;
        self.backend.set_frame(frame, authority)
    }

    fn allowed(&self) -> Result<(), ServiceError> {
        match ServiceError::from_access(PERMISSION, self.backend.access()) {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

#[derive(Debug)]
pub struct Fixture {
    pub access: OsAccess,
    pub displays: Vec<Display>,
    pub focused: Mutex<Option<Window>>,
    pub moves: Mutex<Vec<Frame>>,
}

impl Fixture {
    pub fn new(displays: Vec<Display>, focused: Option<Window>) -> Self {
        Self {
            access: OsAccess::Allowed,
            displays,
            focused: Mutex::new(focused),
            moves: Mutex::default(),
        }
    }
}

impl Windows for Fixture {
    fn access(&self) -> OsAccess {
        self.access
    }

    fn displays(&self) -> Result<Vec<Display>, ServiceError> {
        Ok(self.displays.clone())
    }

    fn focused(&self) -> Result<Option<Window>, ServiceError> {
        Ok(self
            .focused
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone())
    }

    fn set_frame(&self, frame: Frame, authority: Authority<'_>) -> Result<Frame, ServiceError> {
        let mut focused = self
            .focused
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let window = focused
            .as_mut()
            .ok_or_else(|| ServiceError::Failed("There is no focused window to arrange.".into()))?;
        authority.check()?;
        window.frame = frame;
        self.moves
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(frame);
        Ok(frame)
    }
}

#[cfg(test)]
mod tests;
