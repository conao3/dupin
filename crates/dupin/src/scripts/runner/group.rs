use std::collections::HashMap;
use std::io;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use super::{Clock, RunId, Signal, lock};

#[derive(Default)]
pub(super) struct LifecycleState {
    pub(super) shutting_down: bool,
    pub(super) groups: HashMap<RunId, Group>,
}

pub(super) struct Group {
    pub(super) pgid: i32,
    pub(super) terminated: bool,
    pub(super) killed: bool,
    pub(super) contained: bool,
}

pub(super) struct Lifecycle {
    pub(super) state: Mutex<LifecycleState>,
    pub(super) signal: Signal,
    pub(super) clock: Clock,
}

impl Group {
    fn terminate(&mut self, signal: &Signal) {
        signal(self.pgid, libc::SIGTERM);
        self.terminated = true;
    }

    fn kill(&mut self, signal: &Signal) {
        signal(self.pgid, libc::SIGKILL);
        self.killed = true;
    }
}

impl Lifecycle {
    pub(super) fn spawn<T>(
        &self,
        id: RunId,
        cancelled: &AtomicBool,
        spawn: impl FnOnce() -> io::Result<(T, i32)>,
    ) -> io::Result<Option<T>> {
        let mut state = lock(&self.state);
        if state.shutting_down || cancelled.load(Ordering::Acquire) {
            return Ok(None);
        }
        let (child, pgid) = spawn()?;
        state.groups.insert(
            id,
            Group {
                pgid,
                terminated: false,
                killed: false,
                contained: false,
            },
        );
        Ok(Some(child))
    }

    pub(super) fn contain(&self, id: RunId) {
        if let Some(group) = lock(&self.state).groups.get_mut(&id) {
            group.contained = true;
        }
    }

    pub(super) fn cancel(&self, id: RunId, force: bool) {
        let mut state = lock(&self.state);
        if let Some(group) = state.groups.get_mut(&id) {
            if force && !group.killed {
                group.kill(&self.signal);
            } else if !force && !group.terminated && !group.killed {
                group.terminate(&self.signal);
            }
        }
    }

    pub(super) fn kill_all_now(&self) {
        let mut state = lock(&self.state);
        state.shutting_down = true;
        for group in state.groups.values_mut() {
            group.terminated = true;
            if !group.killed {
                group.kill(&self.signal);
            }
        }
    }

    pub(super) fn reaped(&self, id: RunId) {
        lock(&self.state).groups.remove(&id);
    }

    pub(super) fn reap<T>(
        &self,
        id: RunId,
        leader_exited: impl FnOnce(i32) -> io::Result<bool>,
        poll: impl FnOnce() -> io::Result<Option<T>>,
    ) -> io::Result<Option<(T, bool)>> {
        let mut state = lock(&self.state);
        let mut cancelled = false;
        if let Some(group) = state.groups.get_mut(&id) {
            if (group.terminated || group.contained) && !group.killed {
                if !leader_exited(group.pgid)? {
                    return Ok(None);
                }
                group.kill(&self.signal);
            }
            cancelled = group.terminated;
        }
        let result = poll()?;
        if result.is_some() {
            state.groups.remove(&id);
        }
        Ok(result.map(|status| (status, cancelled)))
    }
}

pub(super) fn signal_group(pgid: i32, signal: i32) {
    if unsafe { libc::killpg(pgid, signal) } != 0 {
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(libc::ESRCH) {
            eprintln!("script process group: {error}");
        }
    }
}

pub(super) fn leader_exited(pid: i32) -> io::Result<bool> {
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let result = unsafe {
        libc::waitid(
            libc::P_PID,
            pid as libc::id_t,
            &mut info,
            libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
        )
    };
    if result == 0 {
        return Ok(unsafe { info.si_pid() } == pid);
    }
    let error = io::Error::last_os_error();
    if error.kind() == io::ErrorKind::Interrupted {
        return Ok(false);
    }
    Err(error)
}
