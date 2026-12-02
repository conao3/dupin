use std::sync::{Arc, RwLock};

use dupin_core::kind::Kinds;
use dupin_core::{Item, Provider, ProviderError, Request};

pub const SNAPSHOTS_SYMBOL: &str = "camera.viewfinder";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Names,
    Contents,
}

pub struct SpotlightProvider(());

impl SpotlightProvider {
    pub fn new(_target: Target, _kinds: Kinds) -> Self {
        Self(())
    }

    pub fn with_demotions(target: Target, _rules: Arc<RwLock<Vec<String>>>, kinds: Kinds) -> Self {
        Self::new(target, kinds)
    }
}

#[derive(Default)]
pub struct SettingsProvider(());

impl Provider for SpotlightProvider {
    fn search(&self, _: &Request, _: &mut dyn FnMut(Vec<Item>)) -> Result<(), ProviderError> {
        Ok(())
    }
}

impl Provider for SettingsProvider {
    fn search(&self, _: &Request, _: &mut dyn FnMut(Vec<Item>)) -> Result<(), ProviderError> {
        Ok(())
    }
}
