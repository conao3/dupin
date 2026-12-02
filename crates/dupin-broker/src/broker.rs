use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::manifest::Capabilities;
use crate::request::{Request, Resolved};
use crate::scope::{OsPermission, PackageId, Revision, Scope, ScopeKey};
use crate::store::{Base, BasePackage, Local, LocalPackage, LocalStore, Record, StoreError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    Background,
    Query,
    Activation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OsAccess {
    Allowed,
    NotDetermined,
    Denied,
    Restricted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Generation(u64);

impl Generation {
    fn next() -> Self {
        static LAST: AtomicU64 = AtomicU64::new(0);
        LAST.try_update(Ordering::Relaxed, Ordering::Relaxed, |last| last.checked_add(1))
            .map(|last| Self(last + 1))
            .expect("generations exhausted")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Permit {
    package: PackageId,
    revision: Revision,
    generation: Generation,
    scope: Scope,
    binding: Option<PathBuf>,
}

impl Permit {
    pub fn package(&self) -> &PackageId {
        &self.package
    }

    pub fn generation(&self) -> Generation {
        self.generation
    }

    pub fn scope(&self) -> &Scope {
        &self.scope
    }

    pub fn binding(&self) -> Option<&Path> {
        self.binding.as_deref()
    }
}

#[derive(Debug)]
#[must_use]
pub enum Decision {
    Allow(Permit),
    Deny(Denial),
    NeedsConsent(ConsentNeeded),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Denial {
    NotInstalled,
    StaleRevision,
    GrantsUnreadable,
    Disabled,
    Invalid(String),
    Undeclared(ScopeKey),
    OutOfScope { key: ScopeKey, reason: String },
    NeedsActivation,
    Revoked(ScopeKey),
    DeniedByBase(ScopeKey),
    OsDenied(OsPermission),
    OsRestricted(OsPermission),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsentNeeded {
    pub revision: Revision,
    pub scope: Scope,
    pub reason: ConsentReason,
    pub may_prompt: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsentReason {
    NotGranted,
    Changed,
    OsAccess(OsPermission),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrantSource {
    Local,
    Base,
    Bundled,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConsentState {
    Granted(GrantSource),
    Revoked,
    DeniedByBase,
    Changed,
    Undecided,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OsConsumer {
    pub permission: OsPermission,
    pub package: PackageId,
    pub scope: ScopeKey,
    pub enabled: bool,
    pub granted: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reconciliation {
    pub kept: Vec<ScopeKey>,
    pub changed: Vec<ScopeKey>,
    pub dropped: Vec<ScopeKey>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BrokerError {
    NotInstalled,
    StaleRevision,
    DeclarationChanged(ScopeKey),
    Undeclared(ScopeKey),
    DeniedByBase(ScopeKey),
    DisabledByBase,
    BindingRequired(ScopeKey),
    UnexpectedBinding(ScopeKey),
    RelativeBinding(ScopeKey),
    GrantsUnreadable,
}

impl fmt::Display for BrokerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotInstalled => f.write_str("the extension isn't installed"),
            Self::StaleRevision => f.write_str("the extension changed; review its request again"),
            Self::DeclarationChanged(key) => {
                write!(f, "the extension changed what `{key}` asks for; review it again")
            }
            Self::Undeclared(key) => write!(f, "the extension doesn't declare `{key}`"),
            Self::DeniedByBase(key) => write!(f, "`{key}` is denied by your declared configuration"),
            Self::DisabledByBase => f.write_str("the extension is turned off by your declared configuration"),
            Self::BindingRequired(key) => write!(f, "`{key}` needs a file, folder or program you pick"),
            Self::UnexpectedBinding(key) => write!(f, "`{key}` isn't bound to a path"),
            Self::RelativeBinding(key) => write!(f, "the path picked for `{key}` must be absolute"),
            Self::GrantsUnreadable => StoreError::Unreadable.fmt(f),
        }
    }
}

impl std::error::Error for BrokerError {}

#[derive(Debug)]
pub enum SaveError {
    Refused(BrokerError),
    Store(StoreError),
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(error) => error.fmt(f),
            Self::Store(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for SaveError {}

impl fmt::Display for Denial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotInstalled => f.write_str("The extension isn't installed."),
            Self::StaleRevision => f.write_str("The extension changed; try again."),
            Self::GrantsUnreadable => f.write_str(
                "Dupin couldn't read its saved extension permissions, so extensions have no access.",
            ),
            Self::Disabled => f.write_str("The extension is turned off."),
            Self::Invalid(reason) => write!(f, "The request is invalid: {reason}."),
            Self::Undeclared(key) => write!(f, "The extension doesn't declare `{key}`."),
            Self::OutOfScope { reason, .. } => write!(f, "Not allowed: {reason}."),
            Self::NeedsActivation => f.write_str("This needs you to choose the action."),
            Self::Revoked(key) => write!(f, "You turned off `{key}` for this extension."),
            Self::DeniedByBase(key) => write!(f, "Your declared configuration denies `{key}`."),
            Self::OsDenied(permission) | Self::OsRestricted(permission) => {
                let name = permission.name();
                let by = if matches!(self, Self::OsDenied(_)) {
                    "denied"
                } else {
                    "restricted"
                };
                write!(f, "macOS {by} {name} access for Dupin.")
            }
        }
    }
}

struct Bundled {
    revision: Revision,
    on: bool,
}

struct Installed {
    revision: Revision,
    capabilities: Capabilities,
    generation: Generation,
}

enum Effective {
    Granted {
        source: GrantSource,
        binding: Option<PathBuf>,
    },
    Revoked,
    DeniedByBase,
    Changed,
    Undecided,
    Unreadable,
}

pub struct Broker {
    base: Base,
    launch_ceiling: Base,
    local: Local,
    bundled: BTreeMap<PackageId, Bundled>,
    installed: BTreeMap<PackageId, Installed>,
    os: BTreeMap<OsPermission, OsAccess>,
}

impl Broker {
    pub fn new(base: Base, local: Local) -> Self {
        Self {
            launch_ceiling: base.clone(),
            base,
            local,
            bundled: BTreeMap::new(),
            installed: BTreeMap::new(),
            os: BTreeMap::new(),
        }
    }

    fn bump(&mut self, id: &PackageId) {
        let generation = Generation::next();
        if let Some(installed) = self.installed.get_mut(id) {
            installed.generation = generation;
        }
    }

    pub fn set_bundled(&mut self, id: PackageId, revision: Revision, on: bool) {
        self.bundled.insert(id, Bundled { revision, on });
    }

    pub fn install(
        &mut self,
        id: PackageId,
        revision: Revision,
        capabilities: Capabilities,
    ) -> Reconciliation {
        let report = self.reconcile(&id, &revision, &capabilities);
        let same = self
            .installed
            .get(&id)
            .filter(|installed| installed.revision == revision && installed.capabilities == capabilities)
            .map(|installed| installed.generation);
        let generation = match same {
            Some(generation) => generation,
            None => Generation::next(),
        };
        self.installed.insert(
            id,
            Installed {
                revision,
                capabilities,
                generation,
            },
        );
        report
    }

    fn reconcile(
        &mut self,
        id: &PackageId,
        revision: &Revision,
        capabilities: &Capabilities,
    ) -> Reconciliation {
        let mut report = Reconciliation::default();
        if let Some(package) = self
            .local
            .packages
            .as_mut()
            .and_then(|packages| packages.get_mut(id))
        {
            package.scopes.retain(|key, record| {
                let Some(declared) = capabilities.get(key) else {
                    let outlives_declaration = matches!(record, Record::Revoked);
                    if outlives_declaration {
                        return true;
                    }
                    report.dropped.push(key.clone());
                    return false;
                };
                if let Record::Granted {
                    revision: approved_at,
                    approved,
                    ..
                } = record
                {
                    if approved.covers(declared) {
                        *approved_at = revision.clone();
                        *approved = declared.clone();
                        report.kept.push(key.clone());
                    } else {
                        report.changed.push(key.clone());
                    }
                }
                true
            });
        }
        report
    }

    pub fn uninstall(&mut self, id: &PackageId) -> bool {
        let removed = self.installed.remove(id).is_some();
        if let Some(packages) = self.local.packages.as_mut() {
            packages.remove(id);
        }
        removed
    }

    pub fn set_enabled(&mut self, id: &PackageId, enabled: bool) -> Result<(), BrokerError> {
        let was = self.is_enabled(id);
        let Some(installed) = self.installed.get(id) else {
            return Err(BrokerError::NotInstalled);
        };
        if enabled && self.base_enabled(id, &installed.revision) == Some(false) {
            return Err(BrokerError::DisabledByBase);
        }
        let packages = self
            .local
            .packages
            .as_mut()
            .ok_or(BrokerError::GrantsUnreadable)?;
        packages.entry(id.clone()).or_default().enabled = Some(enabled);
        if was && !enabled {
            self.bump(id);
        }
        Ok(())
    }

    pub fn is_enabled(&self, id: &PackageId) -> bool {
        let Some(installed) = self.installed.get(id) else {
            return false;
        };
        let Some(packages) = &self.local.packages else {
            return false;
        };
        let local = packages.get(id).and_then(|package| package.enabled);
        let base = self.base_enabled(id, &installed.revision);
        match (local, base) {
            (Some(false), _) | (_, Some(false)) => false,
            (Some(true), _) | (_, Some(true)) => true,
            (None, None) => self.pristine(id, &installed.revision) && !self.off_until_chosen(id),
        }
    }

    pub fn ships_off(&self, id: &PackageId) -> bool {
        self.installed
            .get(id)
            .is_some_and(|installed| self.pristine(id, &installed.revision) && self.off_until_chosen(id))
    }

    pub fn is_turned_off(&self, id: &PackageId) -> bool {
        let Some(installed) = self.installed.get(id) else {
            return true;
        };
        let Some(packages) = &self.local.packages else {
            return true;
        };
        let local = packages.get(id).and_then(|package| package.enabled);
        let base = self.base_enabled(id, &installed.revision);
        match (local, base) {
            (Some(false), _) | (_, Some(false)) => true,
            (Some(true), _) | (_, Some(true)) => false,
            (None, None) => self.pristine(id, &installed.revision) && self.off_until_chosen(id),
        }
    }

    pub fn revision(&self, id: &PackageId) -> Option<&Revision> {
        self.installed.get(id).map(|installed| &installed.revision)
    }

    pub fn consent(
        &mut self,
        id: &PackageId,
        revision: &Revision,
        scope: &Scope,
        binding: Option<PathBuf>,
    ) -> Result<(), BrokerError> {
        let key = &scope.key();
        let installed = self.installed.get(id).ok_or(BrokerError::NotInstalled)?;
        if installed.revision != *revision {
            return Err(BrokerError::StaleRevision);
        }
        let declared = installed
            .capabilities
            .get(key)
            .ok_or_else(|| BrokerError::Undeclared(key.clone()))?;
        if declared != scope {
            return Err(BrokerError::DeclarationChanged(key.clone()));
        }
        if self.base_denies(id, key) {
            return Err(BrokerError::DeniedByBase(key.clone()));
        }
        match (&binding, declared.needs_binding()) {
            (None, true) => return Err(BrokerError::BindingRequired(key.clone())),
            (Some(_), false) => return Err(BrokerError::UnexpectedBinding(key.clone())),
            (Some(path), true) if !path.is_absolute() => {
                return Err(BrokerError::RelativeBinding(key.clone()));
            }
            _ => {}
        }
        let rebound = matches!(
            self.effective(id, installed, key, declared),
            Effective::Granted { binding: old, .. } if old != binding
        );
        let record = Record::Granted {
            revision: installed.revision.clone(),
            approved: declared.clone(),
            binding,
        };
        let packages = self
            .local
            .packages
            .as_mut()
            .ok_or(BrokerError::GrantsUnreadable)?;
        packages
            .entry(id.clone())
            .or_default()
            .scopes
            .insert(key.clone(), record);
        if rebound {
            self.bump(id);
        }
        Ok(())
    }

    pub fn revoke(&mut self, id: &PackageId, key: &ScopeKey) -> Result<(), BrokerError> {
        let installed = self.installed.get(id).ok_or(BrokerError::NotInstalled)?;
        if installed.capabilities.get(key).is_none() {
            return Err(BrokerError::Undeclared(key.clone()));
        }
        let packages = self
            .local
            .packages
            .as_mut()
            .ok_or(BrokerError::GrantsUnreadable)?;
        packages
            .entry(id.clone())
            .or_default()
            .scopes
            .insert(key.clone(), Record::Revoked);
        self.bump(id);
        Ok(())
    }

    pub fn replace_base(&mut self, base: Base) -> Vec<PackageId> {
        if base == self.base {
            return Vec::new();
        }
        self.base = base;
        let ids: Vec<_> = self.installed.keys().cloned().collect();
        for id in &ids {
            self.bump(id);
        }
        ids
    }

    pub fn replace_local(&mut self, local: Local) -> Vec<PackageId> {
        let previous = std::mem::replace(&mut self.local, local);
        let installed: Vec<_> = self
            .installed
            .iter()
            .map(|(id, installed)| {
                (
                    id.clone(),
                    installed.revision.clone(),
                    installed.capabilities.clone(),
                )
            })
            .collect();
        let mut changed = Vec::new();
        for (id, revision, capabilities) in installed {
            self.reconcile(&id, &revision, &capabilities);
            let decisions =
                |local: &Local| local.packages.as_ref().map(|packages| packages.get(&id).cloned());
            if decisions(&previous) != decisions(&self.local) {
                self.bump(&id);
                changed.push(id);
            }
        }
        changed
    }

    pub fn set_os_access(&mut self, permission: OsPermission, access: OsAccess) {
        let previous = self
            .os
            .insert(permission, access)
            .unwrap_or(OsAccess::NotDetermined);
        if previous != OsAccess::Allowed || access == OsAccess::Allowed {
            return;
        }
        let affected: Vec<_> = self
            .installed
            .iter()
            .filter(|(_, installed)| {
                installed
                    .capabilities
                    .scopes()
                    .any(|scope| scope.os_permission() == Some(permission))
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in affected {
            self.bump(&id);
        }
    }

    pub fn generation(&self, id: &PackageId) -> Option<Generation> {
        self.installed.get(id).map(|installed| installed.generation)
    }

    pub fn check(
        &self,
        id: &PackageId,
        revision: &Revision,
        request: &Request,
        trigger: Trigger,
    ) -> Decision {
        let Some(installed) = self.installed.get(id) else {
            return Decision::Deny(Denial::NotInstalled);
        };
        if installed.revision != *revision {
            return Decision::Deny(Denial::StaleRevision);
        }
        if self.local.packages.is_none() {
            return Decision::Deny(Denial::GrantsUnreadable);
        }
        if !self.is_enabled(id) {
            return Decision::Deny(Denial::Disabled);
        }
        let key = match request.key() {
            Resolved::Scope(key) => key,
            Resolved::Invalid(reason) => return Decision::Deny(Denial::Invalid(reason)),
        };
        let Some(declared) = installed.capabilities.get(&key) else {
            return Decision::Deny(Denial::Undeclared(key));
        };
        if let Some(reason) = request.exceeds(declared) {
            return Decision::Deny(Denial::OutOfScope { key, reason });
        }
        if request.needs_activation(declared) && trigger != Trigger::Activation {
            return Decision::Deny(Denial::NeedsActivation);
        }
        let needs = |reason| {
            Decision::NeedsConsent(ConsentNeeded {
                revision: installed.revision.clone(),
                scope: declared.clone(),
                reason,
                may_prompt: trigger == Trigger::Activation,
            })
        };
        let binding = match self.effective(id, installed, &key, declared) {
            Effective::Granted { binding, .. } => binding,
            Effective::Revoked => return Decision::Deny(Denial::Revoked(key)),
            Effective::DeniedByBase => return Decision::Deny(Denial::DeniedByBase(key)),
            Effective::Changed => return needs(ConsentReason::Changed),
            Effective::Undecided => return needs(ConsentReason::NotGranted),
            Effective::Unreadable => return Decision::Deny(Denial::GrantsUnreadable),
        };
        if let Some(permission) = declared.os_permission() {
            match self.os_access(permission) {
                OsAccess::Allowed => {}
                OsAccess::NotDetermined => return needs(ConsentReason::OsAccess(permission)),
                OsAccess::Denied => return Decision::Deny(Denial::OsDenied(permission)),
                OsAccess::Restricted => return Decision::Deny(Denial::OsRestricted(permission)),
            }
        }
        Decision::Allow(Permit {
            package: id.clone(),
            revision: revision.clone(),
            generation: installed.generation,
            scope: declared.clone(),
            binding,
        })
    }

    #[must_use]
    pub fn validate(&self, permit: &Permit) -> bool {
        let Some(installed) = self.installed.get(&permit.package) else {
            return false;
        };
        if installed.revision != permit.revision
            || installed.generation != permit.generation
            || !self.is_enabled(&permit.package)
        {
            return false;
        }
        let key = permit.scope.key();
        let Some(declared) = installed.capabilities.get(&key) else {
            return false;
        };
        let granted = matches!(
            self.effective(&permit.package, installed, &key, declared),
            Effective::Granted { binding, .. } if binding == permit.binding
        );
        granted
            && declared
                .os_permission()
                .is_none_or(|permission| self.os_access(permission) == OsAccess::Allowed)
    }

    pub fn consents(&self, id: &PackageId) -> Vec<(Scope, ConsentState)> {
        let Some(installed) = self.installed.get(id) else {
            return Vec::new();
        };
        installed
            .capabilities
            .scopes()
            .map(|scope| {
                let state = match self.effective(id, installed, &scope.key(), scope) {
                    Effective::Granted { source, .. } => ConsentState::Granted(source),
                    Effective::Revoked => ConsentState::Revoked,
                    Effective::DeniedByBase => ConsentState::DeniedByBase,
                    Effective::Changed => ConsentState::Changed,
                    Effective::Undecided | Effective::Unreadable => ConsentState::Undecided,
                };
                (scope.clone(), state)
            })
            .collect()
    }

    pub fn os_consumers(&self) -> Vec<OsConsumer> {
        self.installed
            .iter()
            .flat_map(|(id, installed)| {
                let enabled = self.is_enabled(id);
                installed.capabilities.scopes().filter_map(move |scope| {
                    let key = scope.key();
                    Some(OsConsumer {
                        permission: scope.os_permission()?,
                        package: id.clone(),
                        granted: matches!(
                            self.effective(id, installed, &key, scope),
                            Effective::Granted { .. }
                        ),
                        scope: key,
                        enabled,
                    })
                })
            })
            .collect()
    }

    pub fn decisions(&self) -> Local {
        self.local.clone()
    }

    pub fn save(&self, store: &mut dyn LocalStore, before: &Local) -> Result<(), StoreError> {
        let changes = self.local.changes(before)?;
        if changes.is_empty() {
            return Ok(());
        }
        store.write(changes).map_err(StoreError::Write)
    }

    pub fn change_saved<T>(
        &mut self,
        store: &mut dyn LocalStore,
        change: impl FnOnce(&mut Self) -> Result<T, BrokerError>,
    ) -> Result<T, SaveError> {
        let before = self.local.clone();
        let changed = change(self).map_err(SaveError::Refused).and_then(|value| {
            self.save(store, &before)
                .map(|()| value)
                .map_err(SaveError::Store)
        });
        if changed.is_err() {
            self.local = before;
        }
        changed
    }

    pub fn forget(&mut self, id: &PackageId) -> Result<(), BrokerError> {
        let packages = self
            .local
            .packages
            .as_mut()
            .ok_or(BrokerError::GrantsUnreadable)?;
        if packages.remove(id).is_some() {
            self.bump(id);
        }
        Ok(())
    }

    fn os_access(&self, permission: OsPermission) -> OsAccess {
        self.os
            .get(&permission)
            .copied()
            .unwrap_or(OsAccess::NotDetermined)
    }

    fn pristine(&self, id: &PackageId, revision: &Revision) -> bool {
        self.bundled
            .get(id)
            .is_some_and(|bundled| bundled.revision == *revision)
    }

    fn off_until_chosen(&self, id: &PackageId) -> bool {
        self.bundled.get(id).is_some_and(|bundled| !bundled.on)
    }

    fn base_packages<'a>(&'a self, id: &'a PackageId) -> impl Iterator<Item = &'a BasePackage> + 'a {
        [&self.base, &self.launch_ceiling]
            .into_iter()
            .filter_map(move |base| base.package(id))
    }

    fn base_rejects(&self, id: &PackageId) -> bool {
        self.base.rejects(id) || self.launch_ceiling.rejects(id)
    }

    fn base_denies(&self, id: &PackageId, key: &ScopeKey) -> bool {
        self.base_rejects(id) || self.base_packages(id).any(|package| package.deny.contains(key))
    }

    fn base_enabled(&self, id: &PackageId, revision: &Revision) -> Option<bool> {
        if self.base_rejects(id)
            || self
                .base_packages(id)
                .any(|package| package.enabled == Some(false))
        {
            return Some(false);
        }
        let enables = |base: &Base| {
            base.package(id).is_some_and(|package| {
                package.enabled == Some(true) && package.revision.as_ref().is_none_or(|r| r == revision)
            })
        };
        (enables(&self.base) && enables(&self.launch_ceiling)).then_some(true)
    }

    fn base_grant(&self, id: &PackageId, revision: &Revision, key: &ScopeKey) -> Option<Option<PathBuf>> {
        let grant = |base: &Base| {
            base.package(id)
                .filter(|package| package.revision.as_ref() == Some(revision) && package.grant.contains(key))
                .map(|package| package.bindings.get(key).cloned())
        };
        let current = grant(&self.base)?;
        (grant(&self.launch_ceiling)? == current).then_some(current)
    }

    fn effective(
        &self,
        id: &PackageId,
        installed: &Installed,
        key: &ScopeKey,
        declared: &Scope,
    ) -> Effective {
        let Some(packages) = &self.local.packages else {
            return Effective::Unreadable;
        };
        let record = packages
            .get(id)
            .and_then(|package: &LocalPackage| package.scopes.get(key));
        if matches!(record, Some(Record::Revoked)) {
            return Effective::Revoked;
        }
        if self.base_denies(id, key) {
            return Effective::DeniedByBase;
        }
        let mut changed = false;
        if let Some(Record::Granted {
            revision,
            approved,
            binding,
        }) = record
        {
            if *revision == installed.revision && approved.covers(declared) {
                return Effective::Granted {
                    source: GrantSource::Local,
                    binding: binding.clone(),
                };
            }
            changed = true;
        }
        if let Some(binding) = self.base_grant(id, &installed.revision, key) {
            return Effective::Granted {
                source: GrantSource::Base,
                binding,
            };
        }
        if self.pristine(id, &installed.revision) && !declared.needs_binding() && !self.base.is_unusable() {
            return Effective::Granted {
                source: GrantSource::Bundled,
                binding: None,
            };
        }
        if changed {
            Effective::Changed
        } else {
            Effective::Undecided
        }
    }
}
