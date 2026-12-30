//! The binding may delegate class resolution here after readiness.
//! Exact names, build-specific aliases and structural fallback stay private.
use crate::runtime::{Class, Error, Result, Runtime};

pub fn resolve(_runtime: &dyn Runtime, _namespace: &str, _name: &str) -> Result<Class> {
    Err(Error::RuntimeUnavailable)
}
