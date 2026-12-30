//! Offline host contract and the shared runtime-resolution / attach ABI.
//! No process identifiers, executable paths or game data are persisted.
pub mod attach;
pub mod display;
pub use display::{Features, Feedback};
pub mod mapping;
pub mod mods;
pub use mods::{Action, ActionKind, Mods};
pub mod pe;
#[cfg(windows)]
pub mod pipe;
pub mod practice;
pub mod resolve;
pub mod sanitize;
pub mod security;
pub use security::{InputStats, Outbound, Security};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::io::{self, Read, Write};

pub const ABI: u32 = 1;
pub const MAX_FRAME: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Display {
    pub precise: bool,
    pub shake: u8,
}
impl Default for Display {
    fn default() -> Self {
        Self {
            precise: false,
            shake: 100,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Options {
    #[serde(default)]
    pub features: Features,
    pub display: Display,
    pub pace: u8,
    pub self_check: bool,
    /// Real modification controls; absent/empty means nothing is changed.
    #[serde(default)]
    pub mods: Mods,
    /// Security controls (input statistics and outbound normalisation); all
    /// off by default and never accepted by offline demo sessions.
    #[serde(default)]
    pub security: Security,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            features: Features::default(),
            display: Display::default(),
            pace: 1,
            self_check: false,
            mods: Mods::default(),
            security: Security::default(),
        }
    }
}
impl Options {
    pub fn valid(&self) -> bool {
        self.features.valid()
            && self.display.shake <= 100
            && (1..=10).contains(&self.pace)
            && (self.pace == 1 || self.self_check)
            && self.mods.valid()
            && self.security.valid()
    }
    /// True when a real modification option is requested (offline sessions
    /// never accept these).
    pub fn has_mods(&self) -> bool {
        self.mods.active() || self.mods.action.is_some()
    }
    /// True when any security option is requested (offline sessions never
    /// accept these either).
    pub fn has_security(&self) -> bool {
        self.security.active()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Change {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trial: Option<practice::Edit>,
    pub session_id: String,
    pub expected_revision: u32,
    pub options: Options,
    pub confirmed: bool,
}
impl Change {
    pub fn allowed(&self, previous: &Options) -> bool {
        self.options.valid()
            && self.trial.as_ref().is_none_or(|edit| {
                self.options.self_check && previous.self_check && edit.valid(self.confirmed)
            })
            && (self.options.pace == 1 || self.options.pace == previous.pace || self.confirmed)
            // Enabling or changing real modification options needs an
            // explicit confirmation; returning to the restore state does not.
            && (self.options.mods == previous.mods
                || self.options.mods == Mods::default()
                || self.confirmed)
            // Enabling or changing security options likewise needs explicit
            // confirmation; returning to all-off does not.
            && (self.options.security == previous.security
                || self.options.security == Security::default()
                || self.confirmed)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Loading,
    Ready,
    Active,
    Stopping,
    Inert,
    Fault,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Snapshot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub practice: Option<practice::Practice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feedback: Option<Feedback>,
    pub session_id: String,
    pub phase: Phase,
    pub seq: u32,
    pub revision: u32,
    pub options: Options,
    pub events: u32,
    pub error: Option<String>,
}
impl Snapshot {
    pub fn loading(session_id: String) -> Self {
        Self {
            practice: None,
            feedback: None,
            session_id,
            phase: Phase::Loading,
            seq: 0,
            revision: 0,
            options: Options::default(),
            events: 0,
            error: None,
        }
    }
    pub fn live(&self) -> bool {
        matches!(self.phase, Phase::Ready | Phase::Active)
    }
    pub fn finished(&self) -> bool {
        matches!(self.phase, Phase::Inert | Phase::Fault)
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Request {
    pub abi: u32,
    pub session_id: String,
    pub seq: u32,
    pub revision: u32,
    pub command: Command,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub enum Command {
    Hello,
    Heartbeat,
    Apply(Options),
    Pause,
    Stop,
}

pub fn send(w: &mut impl Write, data: &impl Serialize) -> io::Result<()> {
    let body = serde_json::to_vec(data)?;
    if body.len() > MAX_FRAME {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    w.write_all(&(body.len() as u32).to_le_bytes())?;
    w.write_all(&body)?;
    w.flush()
}
pub fn receive<T: DeserializeOwned>(r: &mut impl Read) -> io::Result<T> {
    let mut size = [0; 4];
    r.read_exact(&mut size)?;
    let len = u32::from_le_bytes(size) as usize;
    if !(1..=MAX_FRAME).contains(&len) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut data = vec![0; len];
    r.read_exact(&mut data)?;
    Ok(serde_json::from_slice(&data)?)
}

// Private ABI between the bundled DLL and its own isolated host. Only fixed
// width integers cross it, including booleans and the operation discriminant.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Start {
    pub size: u32,
    pub abi: u32,
    pub instance: u32,
}
pub type Entry = extern "C" fn(Start) -> Option<Dispatch>;
pub type Dispatch = extern "C" fn(Input) -> Output;
pub const TICK: u32 = 0;
pub const APPLY: u32 = 1;
pub const PAUSE: u32 = 2;
pub const STOP: u32 = 3;
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Input {
    pub instance: u32,
    pub op: u32,
    pub revision: u32,
    pub precise: u8,
    pub shake: u8,
    pub pace: u8,
    pub self_check: u8,
}
impl Input {
    pub fn new(instance: u32, op: u32, revision: u32, o: Options) -> Self {
        Self {
            instance,
            op,
            revision,
            precise: o.display.precise as u8,
            shake: o.display.shake,
            pace: o.pace,
            self_check: o.self_check as u8,
        }
    }
    pub fn options(self) -> Option<Options> {
        let o = Options {
            features: Features::default(),
            display: Display {
                precise: self.precise == 1,
                shake: self.shake,
            },
            pace: self.pace,
            self_check: self.self_check == 1,
            mods: Mods::default(),
            security: Security::default(),
        };
        (self.precise <= 1 && self.self_check <= 1 && o.valid()).then_some(o)
    }
}
#[repr(C)]
#[derive(Default)]
pub struct Output {
    pub ok: u32,
    pub events: u32,
    pub state: Input,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn research_index_keeps_every_source_id() {
        let rows: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../data/catalog.json")).unwrap();
        let mut ids = std::collections::HashSet::new();
        for row in &rows {
            assert!(ids.insert(row["id"].as_str().unwrap()));
            assert!(!row["title"].as_str().unwrap().is_empty());
            assert!(matches!(
                row["category"].as_str(),
                Some("增强" | "修改" | "安全")
            ));
        }
        for (prefix, count) in [
            ('S', 11),
            ('E', 12),
            ('M', 25),
            ('X', 6),
            ('A', 35),
            ('B', 13),
        ] {
            for n in 1..=count {
                assert!(ids.contains(format!("{prefix}{n:02}").as_str()));
            }
        }
    }
    #[test]
    fn frame_limits_and_truncation() {
        for n in [0, 65537, u32::MAX] {
            assert_eq!(
                receive::<Request>(&mut n.to_le_bytes().as_slice())
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::InvalidData
            );
        }
        let mut buf = Vec::new();
        send(&mut buf, &Snapshot::loading("test".into())).unwrap();
        assert_eq!(
            receive::<Snapshot>(&mut buf.as_slice()).unwrap().session_id,
            "test"
        );
        buf.pop();
        assert!(receive::<Snapshot>(&mut buf.as_slice()).is_err());
        assert!(send(&mut Vec::new(), &"x".repeat(MAX_FRAME)).is_err());
    }
    #[test]
    fn strict_input_and_consent() {
        let mut change = Change {
            trial: None,
            session_id: "test".into(),
            expected_revision: 0,
            options: Options::default(),
            confirmed: false,
        };
        change.options.pace = 2;
        assert!(!change.allowed(&Options::default()));
        change.options.self_check = true;
        assert!(!change.allowed(&Options::default()));
        change.confirmed = true;
        assert!(change.allowed(&Options::default()));
        change.options.display.shake = 101;
        assert!(!change.allowed(&Options::default()));
        assert!(
            serde_json::from_str::<Display>(r#"{"precise":true,"shake":50,"extra":1}"#).is_err()
        );
    }
    #[test]
    fn mods_need_confirmation_and_roundtrip() {
        use crate::mods::ActionKind;
        let previous = Options::default();
        let mut change = Change {
            trial: None,
            session_id: "test".into(),
            expected_revision: 0,
            options: previous,
            confirmed: false,
        };
        change.options.mods.damage_dealt = Some(200);
        assert!(!change.allowed(&previous), "enabling a mod needs confirmation");
        change.confirmed = true;
        assert!(change.allowed(&previous));
        // Returning to the full restore state needs no confirmation.
        change.options.mods = Mods::default();
        change.confirmed = false;
        assert!(change.allowed(&previous));
        // Out-of-range values are rejected even with confirmation.
        change.options.mods.time_scale = 1001;
        change.confirmed = true;
        assert!(!change.allowed(&previous));
        change.options.mods = Mods::default();
        assert!(change.options.valid());
        // Action JSON round-trip and unknown field rejection.
        let action = Action::new(7, ActionKind::AddBuff)
            .with_name("Agility");
        let mut action = action;
        action.target = 0;
        action.value = 2;
        action.turn = 1;
        let text = serde_json::to_string(&action).unwrap();
        let back: Action = serde_json::from_str(&text).unwrap();
        assert_eq!(back, action);
        assert!(serde_json::from_str::<Action>(
            r#"{"id":1,"kind":"healAll","extra":true}"#
        )
        .is_err());
        assert!(serde_json::from_str::<Action>(
            r#"{"id":1,"kind":"addBuff","name":"非ascii"}"#
        )
        .is_err());
        let mods: Mods = serde_json::from_str(
            r#"{"storySkip":true,"action":{"id":9,"kind":"healAll"}}"#,
        )
        .unwrap();
        assert!(mods.story_skip && mods.action.is_some());
        assert!(serde_json::from_str::<Mods>(r#"{"unknown":1}"#).is_err());
    }
}
