use serde::{Deserialize, Serialize};

macro_rules! feature_ids {
    ($name:ident { $($id:ident $(=> $wire:literal)?),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        pub enum $name {
            $($(#[serde(rename = $wire)])? $id,)+
        }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$id,)+];
        }
    };
}

feature_ids!(DisplayId {
    E01,
    E02,
    E03,
    E04,
    E07,
    E08,
    M01
});

feature_ids!(ModId {
    M02,
    M04,
    M05,
    M06,
    M07,
    M08,
    M09,
    M10,
    M11,
    M12,
    M13,
    M14,
    M15,
    M16,
    M17,
    M18,
    M19,
    M20,
    M21,
    M22,
    M23,
    M24,
    M25,
    A07,
    A11,
    A12,
    A17,
    A18,
    A19,
    A20,
    A21,
    A24,
    A25,
    A29,
    A30,
    A31,
});

feature_ids!(SecurityId {
    X01,
    X02In => "X02-in",
    X02Battle => "X02-battle",
    X02Settle => "X02-settle",
    X02Stage => "X02-stage",
    X02Rpg => "X02-rpg",
    X02Other => "X02-other",
});

/// Receipt keys use the unqualified feature ID (for example, "M10").
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FeatureId {
    Display(DisplayId),
    Mod(ModId),
    Security(SecurityId),
}
