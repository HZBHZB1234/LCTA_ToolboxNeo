//! Replacement boundary for the runtime binding.
//!
//! `bind()` only succeeds inside a process where both `GameAssembly.dll` and
//! `UnityPlayer.dll` are already loaded and match an audited build. Binding
//! never calls any `il2cpp_*` API: it parses the on-disk images, validates the
//! ordered export pairing against the audited digests, installs an observer on
//! `il2cpp_init` by patching the entry bytes, and only then exposes a runtime
//! whose `wait_ready` probes metadata after init has returned.
//!
//! Handle contract: `Object` is the raw managed object address
//! (`Object.0.get()` is the pointer, so hook callbacks can wrap raw arguments
//! and pass `new_string`/`new_object` handles back as arguments); `Class`,
//! `Method` and `Field` are opaque nonzero session handles. `method_by_arity`
//! resolves by exact name, physical parameter count and optional return type,
//! requiring a unique match.
use crate::runtime::{Error, Result, Runtime};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub mod sha256;
mod pe;
#[cfg(all(windows, target_arch = "x86_64", target_env = "msvc"))]
mod api;
#[cfg(all(windows, target_arch = "x86_64", target_env = "msvc"))]
mod bound;
#[cfg(all(windows, target_arch = "x86_64", target_env = "msvc"))]
mod call;
#[cfg(all(windows, target_arch = "x86_64", target_env = "msvc"))]
mod exports;
#[cfg(all(windows, target_arch = "x86_64", target_env = "msvc"))]
mod gate;
#[cfg(all(test, windows, target_arch = "x86_64", target_env = "msvc"))]
mod tests;

/// Last resolution/validation diagnostic recorded by the active binding.
/// Contains candidate labels for ambiguous structural matches; suitable for
/// S09-style logs because it never includes game heap data.
pub fn last_diagnostic() -> String {
    DIAGNOSTIC
        .lock()
        .map(|text| text.clone())
        .unwrap_or_default()
}

static DIAGNOSTIC: Mutex<String> = Mutex::new(String::new());

pub(super) fn record_diagnostic(message: String) {
    if let Ok(mut slot) = DIAGNOSTIC.lock() {
        *slot = message;
    }
}

pub struct Unbound;

impl Runtime for Unbound {
    fn wait_ready(&self, _: Duration) -> Result<()> {
        Err(Error::RuntimeUnavailable)
    }
}

pub fn bind() -> Result<Arc<dyn Runtime>> {
    #[cfg(all(windows, target_arch = "x86_64", target_env = "msvc"))]
    {
        bound::bind()
    }
    #[cfg(not(all(windows, target_arch = "x86_64", target_env = "msvc")))]
    {
        Err(Error::RuntimeUnavailable)
    }
}
