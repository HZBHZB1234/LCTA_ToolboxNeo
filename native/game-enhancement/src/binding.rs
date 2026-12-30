//! Replacement boundary for the runtime binding.
use crate::runtime::{Error, Result, Runtime};
use std::{sync::Arc, time::Duration};

pub struct Unbound;

impl Runtime for Unbound {
    fn wait_ready(&self, _: Duration) -> Result<()> {
        Err(Error::RuntimeUnavailable)
    }
}

pub fn bind() -> Result<Arc<dyn Runtime>> {
    Err(Error::RuntimeUnavailable)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::*;
    use std::num::NonZeroUsize;

    #[test]
    fn no_fabricated_bindings_or_capabilities() {
        assert!(matches!(bind(), Err(Error::RuntimeUnavailable)));
        let r = Unbound;
        assert_eq!(
            r.wait_ready(Duration::ZERO).unwrap_err().code(),
            "runtime_unavailable"
        );
        assert_eq!(r.build(), Err(Error::RuntimeUnavailable));
        assert_eq!(r.class("", "Test"), Err(Error::RuntimeUnavailable));
        let class = Class(NonZeroUsize::MIN);
        assert_eq!(
            r.method(class, "test", &[], Type::Void),
            Err(Error::RuntimeUnavailable)
        );
        assert_eq!(r.field(class, "n"), Err(Error::RuntimeUnavailable));
        assert_eq!(
            crate::members::resolve(&r, "", "Test"),
            Err(Error::RuntimeUnavailable)
        );
    }
}
