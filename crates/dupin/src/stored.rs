use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock, PoisonError};

type Listener = Box<dyn Fn() + Send + Sync>;

static PROBLEMS: Mutex<BTreeMap<&'static str, String>> = Mutex::new(BTreeMap::new());
static LISTENER: OnceLock<Listener> = OnceLock::new();

pub fn report(store: &'static str, problem: Option<&str>) {
    let changed = {
        let mut problems = PROBLEMS.lock().unwrap_or_else(PoisonError::into_inner);
        match problem {
            Some(problem) => problems.insert(store, problem.to_owned()).as_deref() != Some(problem),
            None => problems.remove(store).is_some(),
        }
    };
    if changed && let Some(listener) = LISTENER.get() {
        listener();
    }
}

pub fn problems() -> Vec<String> {
    PROBLEMS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .map(|(store, problem)| {
            format!("{store} couldn't be opened, so nothing is saved there until it can: {problem}.")
        })
        .collect()
}

pub fn on_change(listener: impl Fn() + Send + Sync + 'static) {
    let _ = LISTENER.set(Box::new(listener));
}
