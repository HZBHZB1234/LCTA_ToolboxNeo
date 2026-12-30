//! Patch exclusion gates.
//!
//! `MethodGate` serializes binding-initiated direct calls with hook install/
//! restore and waits for those tracked in-flight calls to leave. External
//! game threads are not suspended (user-mode code cannot drain them without
//! suspending threads, which the hook layer forbids); callers needing a
//! stronger guarantee should only hook entries known to be quiescent, or use
//! a game-thread hook to schedule the install.
use crate::hooks::{PatchGate, PatchGuard};
use crate::runtime::{Error, Result};
use std::sync::{Condvar, Mutex};

struct GateState {
    exclusive: bool,
    active: usize,
}

pub struct MethodGate {
    state: Mutex<GateState>,
    ready: Condvar,
}

pub struct SharedGuard<'a> {
    gate: &'a MethodGate,
}

impl Drop for SharedGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut state) = self.gate.state.lock() {
            state.active = state.active.saturating_sub(1);
            self.gate.ready.notify_all();
        }
    }
}

struct ExclusiveGuard<'a> {
    gate: &'a MethodGate,
}

impl PatchGuard for ExclusiveGuard<'_> {}

impl Drop for ExclusiveGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut state) = self.gate.state.lock() {
            state.exclusive = false;
            self.gate.ready.notify_all();
        }
    }
}

impl MethodGate {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(GateState {
                exclusive: false,
                active: 0,
            }),
            ready: Condvar::new(),
        }
    }

    /// Track a direct call made through the binding so hook installation can
    /// wait for it to return. Never called from a hook callback that is
    /// already executing the target.
    pub fn shared(&self) -> Result<SharedGuard<'_>> {
        let mut state = self.state.lock().map_err(|_| Error::InvokeFailed)?;
        while state.exclusive {
            state = self.ready.wait(state).map_err(|_| Error::InvokeFailed)?;
        }
        state.active += 1;
        Ok(SharedGuard { gate: self })
    }
}

impl PatchGate for MethodGate {
    fn enter(&self) -> Result<Box<dyn PatchGuard + '_>> {
        let mut state = self.state.lock().map_err(|_| Error::HookFailed)?;
        while state.exclusive || state.active != 0 {
            state = self.ready.wait(state).map_err(|_| Error::HookFailed)?;
        }
        state.exclusive = true;
        Ok(Box::new(ExclusiveGuard { gate: self }))
    }
}

/// Gate for the short-lived `il2cpp_init` observation hook. Installation and
/// restoration happen on the binding thread; no callback acquires it.
pub struct SingleGate {
    busy: Mutex<bool>,
}

struct SingleGuard<'a> {
    gate: &'a SingleGate,
}

impl PatchGuard for SingleGuard<'_> {}

impl Drop for SingleGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut busy) = self.gate.busy.lock() {
            *busy = false;
        }
    }
}

impl SingleGate {
    pub fn new() -> Self {
        Self {
            busy: Mutex::new(false),
        }
    }
}

impl PatchGate for SingleGate {
    fn enter(&self) -> Result<Box<dyn PatchGuard + '_>> {
        let mut busy = self.busy.lock().map_err(|_| Error::HookFailed)?;
        if *busy {
            return Err(Error::HookConflict);
        }
        *busy = true;
        Ok(Box::new(SingleGuard { gate: self }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::thread;
    use std::time::Duration;

    #[test]
    fn gate_waits_for_tracked_call_before_exclusive() {
        let gate = Arc::new(MethodGate::new());
        let shared = gate.shared().unwrap();
        let waiter = {
            let gate = gate.clone();
            thread::spawn(move || {
                let _guard = gate.enter().unwrap();
            })
        };
        thread::sleep(Duration::from_millis(20));
        assert!(!waiter.is_finished());
        drop(shared);
        waiter.join().unwrap();
        // exclusive guard dropped -> shared can be taken again
        let _again = gate.shared().unwrap();
    }

    #[test]
    fn single_gate_rejects_overlap() {
        let gate = SingleGate::new();
        let first = gate.enter().unwrap();
        assert!(matches!(gate.enter(), Err(Error::HookConflict)));
        drop(first);
        assert!(gate.enter().is_ok());
    }
}
