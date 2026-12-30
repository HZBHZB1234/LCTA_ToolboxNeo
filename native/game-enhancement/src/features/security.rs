//! Registration boundary only. The unbound module cannot enable any domain.
use super::{Feature, FeatureContext, Features};
use crate::runtime::{Error, Result};
use neo_game_enhancement::{FeatureId, Options, SecurityId};

pub fn register(features: &mut Features) -> Result<()> {
    for &id in SecurityId::ALL {
        features.register(Unbound(id))?;
    }
    Ok(())
}

struct Unbound(SecurityId);
impl Feature for Unbound {
    fn id(&self) -> FeatureId {
        FeatureId::Security(self.0)
    }
    fn configure(&mut self, _: &mut FeatureContext<'_>, options: &Options) -> Result<()> {
        let key = serde_json::to_value(self.0).expect("security ID");
        let key = key.as_str().expect("wire key");
        let proposed = serde_json::to_value(options.security).expect("security options");
        let defaults =
            serde_json::to_value(Options::default().security).expect("security defaults");
        if proposed[key] != defaults[key] {
            return Err(Error::RuntimeUnavailable);
        }
        Ok(())
    }
}
