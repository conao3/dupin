use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::time::Instant;

use dupin_core::session::{Results, Session};
use dupin_core::{CommandId, Item};

struct Probe {
    out: BufWriter<File>,
    sample: Option<Sample>,
}

struct Sample {
    t: f64,
    query: String,
    command: String,
    edited: Instant,
    dispatched: Option<Instant>,
    pending: BTreeMap<CommandId, u64>,
    packages: BTreeMap<String, String>,
    providers: BTreeMap<String, f64>,
    last_provider: Option<Instant>,
    done: Option<Instant>,
    shown: BTreeMap<String, usize>,
    composed: BTreeSet<String>,
}

thread_local! {
    static PROBE: RefCell<Option<Probe>> = RefCell::new(open());
}

fn may_log_queries() -> bool {
    rune::tooling::is_headless()
}

fn open() -> Option<Probe> {
    if !may_log_queries() {
        return None;
    }
    let path = std::env::var_os("DUPIN_LATENCY")?;
    let file =
        File::create(&path).unwrap_or_else(|error| panic!("DUPIN_LATENCY {}: {error}", path.display()));
    Some(Probe {
        out: BufWriter::new(file),
        sample: None,
    })
}

fn with(f: impl FnOnce(&mut Probe)) {
    PROBE.with_borrow_mut(|probe| {
        if let Some(probe) = probe {
            f(probe);
        }
    });
}

fn ms(from: Instant, to: Instant) -> f64 {
    to.saturating_duration_since(from).as_secs_f64() * 1000.0
}

pub fn edit_started(t: f64, query: &str) {
    with(|probe| {
        if let Some(stale) = probe.sample.take() {
            probe.write(&stale, None);
        }
        probe.sample = Some(Sample {
            t,
            query: query.to_owned(),
            command: String::new(),
            edited: Instant::now(),
            dispatched: None,
            pending: BTreeMap::new(),
            packages: BTreeMap::new(),
            providers: BTreeMap::new(),
            last_provider: None,
            done: None,
            shown: BTreeMap::new(),
            composed: BTreeSet::new(),
        });
    });
}

pub type RowPackage<'a> = &'a dyn Fn(&CommandId, &Item) -> Option<String>;

pub type Package<'a> = &'a dyn Fn(&str) -> Option<String>;

#[derive(Clone, Copy)]
pub struct Packages<'a> {
    pub row: RowPackage<'a>,
    pub extension: Package<'a>,
}

pub fn edit_applied(session: &Session, packages: Packages<'_>) {
    with(|probe| {
        let Some(sample) = &mut probe.sample else { return };
        let now = Instant::now();
        sample.command = session.command_id().as_str().to_owned();
        sample.dispatched = Some(now);
        let settled = !matches!(session.results(), Results::Searching { .. });
        if settled || sample.pending.is_empty() {
            sample.finish(now, session, packages);
        }
    });
}

pub fn search_started(provider: &CommandId, generation: u64, package: Option<&str>) {
    with(|probe| {
        if let Some(sample) = &mut probe.sample
            && sample.dispatched.is_none()
        {
            sample.pending.insert(provider.clone(), generation);
            if let Some(package) = package {
                sample
                    .packages
                    .insert(provider.as_str().to_owned(), package.to_owned());
            }
        }
    });
}

pub fn delivered(provider: &CommandId, sent: Instant, pending: impl Fn(u64) -> bool) {
    with(|probe| {
        let Some(sample) = &mut probe.sample else { return };
        let Some(&generation) = sample.pending.get(provider) else {
            return;
        };
        if pending(generation) || sample.providers.contains_key(provider.as_str()) {
            return;
        }
        let Some(dispatched) = sample.dispatched else {
            return;
        };
        sample
            .providers
            .insert(provider.as_str().to_owned(), ms(dispatched, sent));
        sample.last_provider = Some(sample.last_provider.map_or(sent, |last| last.max(sent)));
    });
}

pub fn results_done(session: &Session, packages: Packages<'_>) {
    with(|probe| {
        if let Some(sample) = &mut probe.sample
            && sample.dispatched.is_some()
            && sample.done.is_none()
        {
            sample.finish(Instant::now(), session, packages);
        }
    });
}

impl Sample {
    fn finish(&mut self, at: Instant, session: &Session, packages: Packages<'_>) {
        self.done = Some(at);
        self.shown.clear();
        self.composed.clear();
        for (origin, item) in session.origins().iter().zip(session.items()) {
            if crate::features::answered_by_feature(origin.as_str(), &item.id) {
                *self.shown.entry(origin.as_str().to_owned()).or_default() += 1;
            }
            if !self.packages.contains_key(origin.as_str())
                && let Some(package) = (packages.row)(origin, item)
            {
                self.packages.insert(origin.as_str().to_owned(), package);
            }
            for action in &item.actions {
                if let Some(dupin_core::Action::Extension {
                    extension,
                    request: dupin_core::ExtensionRequest::Kind { .. },
                }) = item.action(&action.id)
                    && let Some(package) = (packages.extension)(extension)
                {
                    self.composed.insert(package);
                }
            }
        }
    }
}

pub fn frame(f: &rune::FrameEncoded) {
    with(|probe| {
        if probe
            .sample
            .as_ref()
            .and_then(|sample| sample.done)
            .is_some_and(|done| f.at() >= done)
        {
            let sample = probe.sample.take().expect("checked above");
            probe.write(&sample, Some(f.at()));
        }
    });
}

impl Probe {
    fn write(&mut self, sample: &Sample, drawn: Option<Instant>) {
        let line = match (drawn, sample.dispatched, sample.done) {
            (Some(drawn), Some(dispatched), Some(done)) => {
                let provided = sample.last_provider.unwrap_or(dispatched).clamp(dispatched, done);
                serde_json::json!({
                    "t": sample.t,
                    "query": sample.query,
                    "command": sample.command,
                    "total_ms": ms(sample.edited, drawn),
                    "dispatch_ms": ms(sample.edited, dispatched),
                    "provider_ms": ms(dispatched, provided),
                    "merge_ms": ms(provided, done),
                    "layout_ms": ms(done, drawn),
                    "providers": sample.providers,
                    "searched": sample.pending.keys().map(CommandId::as_str).collect::<Vec<_>>(),
                    "packages": sample.packages,
                    "shown": sample.shown,
                    "composed": sample.composed,
                })
            }
            _ => serde_json::json!({
                "t": sample.t,
                "query": sample.query,
                "command": sample.command,
                "superseded": true,
            }),
        };
        let written = writeln!(self.out, "{line}").and_then(|()| self.out.flush());
        if let Err(error) = written {
            crate::log::warn(&format!("couldn't write a latency sample: {error}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::features::answered_by_feature as answers;

    #[test]
    fn a_ported_command_answers_only_with_its_package_rows() {
        for command in ["clipboard.history", "calendar.events", "dictionary.lookup"] {
            assert!(answers(command, "extension:clipboard-history/0123abcd"));
            assert!(answers(command, "2026-11-24T09:00:00Z/standup"));
            assert!(!answers(command, "unavailable"), "the package is off or missing");
            assert!(!answers(command, "extension-error"), "the package failed");
            assert!(
                !answers(command, "consent:turn-on"),
                "the package waits to be turned on"
            );
        }
        assert!(answers("apps.search", "unavailable"));
    }
}
