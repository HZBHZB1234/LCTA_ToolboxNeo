use super::Error;
use neo_game_enhancement::{validate, Options};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Preferences {
    pub options: Options,
    pub hotkey_enabled: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            options: Options::default(),
            hotkey_enabled: true,
        }
    }
}

// Each installation must obtain its own explicit grant. Only the last grant
// is kept. Missing, unreadable or malformed data can never enable a session.
#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Consent {
    installation: Option<PathBuf>,
    real_enabled: bool,
}

fn load<T: serde::de::DeserializeOwned + Default>(path: &Path) -> Result<T, Error> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(Error::storage),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(Error::storage(e)),
    }
}

impl Preferences {
    pub fn read(database: &Path) -> Result<Self, Error> {
        let prefs: Self = load(&database.join("options.json"))?;
        let errors = validate(&prefs.options);
        if !errors.is_empty() {
            return Err(Error::validation(errors));
        }
        Ok(prefs)
    }

    pub fn save(&self, database: &Path) -> Result<(), Error> {
        crate::storage::save(&database.join("options.json"), self).map_err(Error::storage)
    }
}

impl Consent {
    pub fn read(database: &Path) -> Result<Self, Error> {
        load(&database.join("real-consent.json"))
    }

    pub fn permits(&self, exe: Option<&Path>) -> bool {
        self.real_enabled && exe.is_some() && self.installation.as_deref() == exe
    }

    pub fn set(&mut self, database: &Path, exe: Option<&Path>) -> Result<(), Error> {
        let next = Self {
            installation: exe.map(Path::to_owned),
            real_enabled: exe.is_some(),
        };
        // Fail closed in memory even if saving a revocation fails.
        if exe.is_none() {
            *self = Self::default();
        }
        crate::storage::save(&database.join("real-consent.json"), &next).map_err(Error::storage)?;
        *self = next;
        Ok(())
    }
}
