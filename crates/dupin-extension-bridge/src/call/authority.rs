use std::cell::RefCell;

use dupin_broker::{Permit, Request};
use dupin_host_services::{Authority, ServiceError};

use crate::services::Failure;
use crate::{Ask, Asker, Session, failure_for};

impl Session {
    pub(crate) fn permit(&self, request: &Request, asker: Asker<'_>) -> Result<Permit, Failure> {
        self.bridge.sync();
        let mut state = self.bridge.lock();
        if asker.has_ended(&state) {
            return Err(call_ended());
        }
        if state.broker.generation(&self.package) != Some(self.generation) {
            return Err(revoked());
        }
        match state
            .broker
            .check(&self.package, &self.revision, request, self.trigger)
        {
            dupin_broker::Decision::Allow(permit) => Ok(permit),
            dupin_broker::Decision::Deny(denial) => {
                if let dupin_broker::Denial::OsDenied(permission)
                | dupin_broker::Denial::OsRestricted(permission) = denial
                    && asker.request.is_some()
                {
                    state.os_refused.insert((self.package.clone(), permission));
                    self.refused
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .insert(permission);
                }
                if denial == dupin_broker::Denial::Disabled {
                    let up = !state.asked_while_off.insert(self.package.clone());
                    state.asked(&self.package, Ask::TurnOn, up, asker.request);
                    if !up {
                        drop(state);
                        self.bridge
                            .notify(crate::Notice::ConsentNeeded(self.package.clone()));
                    }
                }
                Err(failure_for(&denial))
            }
            dupin_broker::Decision::NeedsConsent(needed) => {
                let failure = self
                    .bridge
                    .needs_consent(&mut state, &self.package, needed, asker.request);
                drop(state);
                self.bridge
                    .notify(crate::Notice::ConsentNeeded(self.package.clone()));
                Err(failure)
            }
        }
    }

    pub(super) fn effect<T>(
        &self,
        permit: &Permit,
        asker: Asker<'_>,
        change: impl FnOnce(Authority<'_>) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let withdrawn = RefCell::new(None);
        let result = {
            let check = || {
                self.release(permit, asker).map_err(|failure| {
                    *withdrawn.borrow_mut() = Some(failure);
                    ServiceError::Withdrawn
                })
            };
            change(Authority::new(&check))
        };
        if let Some(failure) = withdrawn.into_inner() {
            return Err(failure);
        }
        self.release(permit, asker)?;
        result
    }

    pub(super) fn perform<T, E>(
        &self,
        permit: &Permit,
        asker: Asker<'_>,
        effect: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, Failure>
    where
        Failure: From<E>,
    {
        self.release(permit, asker)?;
        Ok(effect()?)
    }

    pub(super) fn release(&self, permit: &Permit, asker: Asker<'_>) -> Result<(), Failure> {
        self.bridge.sync();
        let state = self.bridge.lock();
        if asker.has_ended(&state) {
            return Err(call_ended());
        }
        if permit.generation() != self.generation || !state.broker.validate(permit) {
            return Err(revoked());
        }
        Ok(())
    }
}

fn call_ended() -> Failure {
    Failure::new("cancelled", "the call ended before the request finished")
}

pub(super) fn revoked() -> Failure {
    Failure::new(
        "revoked",
        "The extension's access changed while the request ran, so its result was dropped.",
    )
}
