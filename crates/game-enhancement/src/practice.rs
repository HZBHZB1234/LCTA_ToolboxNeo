//! Only the desktop supervisor for the owned fixture retains these choices.
//! Never part of Options, the native ABI, the real control file or Preferences.
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::OnceLock};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub value: i32,
    pub mode: u8,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    pub id: String,
    pub choice: Option<Choice>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Practice {
    pub settings: BTreeMap<String, Choice>,
    pub elapsed_ms: u64,
    pub started_ms: u64,
}

#[derive(Deserialize)]
struct Rule {
    id: String,
    #[serde(default)]
    min: i32,
    #[serde(default)]
    max: i32,
    #[serde(default)]
    modes: Vec<String>,
}
fn rules() -> &'static [Rule] {
    static RULES: OnceLock<Vec<Rule>> = OnceLock::new();
    RULES.get_or_init(|| {
        serde_json::from_str(include_str!("../data/practice.json")).unwrap_or_default()
    })
}

impl Edit {
    pub fn valid(&self, confirmed: bool) -> bool {
        rules().iter().any(|rule| {
            self.id == rule.id
                && match self.choice {
                    None => true,
                    Some(choice) => {
                        confirmed
                            && (rule.min..=rule.max).contains(&choice.value)
                            && usize::from(choice.mode) < rule.modes.len().max(1)
                    }
                }
        })
    }
}

impl Practice {
    // Only after a successful offline Config/Tick event. Config changes do
    // not advance time. One fixture heartbeat represents one source second.
    pub fn after_event(
        previous: Option<Self>,
        options: crate::Options,
        edit: Option<Edit>,
        tick: bool,
    ) -> Option<Self> {
        if !options.self_check {
            return None;
        }
        let mut run = previous.unwrap_or_default();
        if let Some(edit) = edit {
            run.started_ms = run.elapsed_ms;
            match edit.choice {
                Some(choice) => {
                    run.settings.insert(edit.id, choice);
                }
                None => {
                    run.settings.remove(&edit.id);
                }
            }
        }
        if tick {
            run.elapsed_ms = run
                .elapsed_ms
                .saturating_add(1000 * u64::from(options.pace));
        }
        Some(run)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Options, Snapshot, MAX_FRAME};

    #[test]
    fn all_rules_reject_unconfirmed_out_of_range_or_unknown_edits() {
        let mut ids = std::collections::HashSet::new();
        assert_eq!(rules().len(), 40);
        let options = Options {
            self_check: true,
            ..Default::default()
        };
        let mut state = None;
        for rule in rules() {
            assert!(ids.insert(&rule.id));
            let edit = |value, mode| Edit {
                id: rule.id.clone(),
                choice: Some(Choice { value, mode }),
            };
            let end = (rule.modes.len().max(1) - 1) as u8;
            assert!(!edit(rule.min, 0).valid(false));
            assert!(edit(rule.max, end).valid(true));
            assert!(!edit(rule.max + 1, 0).valid(true));
            assert!(!edit(rule.min - 1, 0).valid(true));
            assert!(!edit(rule.min, end + 1).valid(true));
            state = Practice::after_event(state, options, Some(edit(rule.max, end)), false);
        }
        for id in [
            "X01", "X02", "X03", "X05", "A13", "A35", "M25", "B13", "M02", "unknown",
        ] {
            assert!(!Edit {
                id: id.into(),
                choice: None
            }
            .valid(true));
        }
        let mut snapshot = Snapshot::loading("fixture".into());
        snapshot.practice = state;
        assert_eq!(snapshot.practice.as_ref().unwrap().settings.len(), 40);
        assert!(serde_json::to_vec(&snapshot).unwrap().len() < MAX_FRAME);
        assert!(serde_json::from_str::<Edit>(r#"{"id":"M01","choice":null,"extra":1}"#).is_err());
    }

    #[test]
    fn trial_requires_an_existing_checked_fixture_and_confirmation() {
        let mut change = crate::Change {
            session_id: "fixture".into(),
            expected_revision: 1,
            options: Options::default(),
            confirmed: true,
            trial: Some(Edit {
                id: "M16".into(),
                choice: Some(Choice { value: 0, mode: 0 }),
            }),
        };
        // Real sessions never permit self_check.
        assert!(!change.allowed(&Options::default()));
        change.options.self_check = true;
        assert!(!change.allowed(&Options::default()));
        let checked = change.options;
        assert!(change.allowed(&checked));
        change.confirmed = false;
        assert!(!change.allowed(&checked));
        change.trial.as_mut().unwrap().choice = None;
        assert!(change.allowed(&checked));
        change.options.pace = 11;
        assert!(!change.allowed(&checked));
    }

    #[test]
    fn removing_one_setting_preserves_the_other_and_elapsed_time() {
        let o = Options {
            self_check: true,
            ..Default::default()
        };
        let mut state = None;
        for id in ["M08", "M09"] {
            state = Practice::after_event(
                state,
                o,
                Some(Edit {
                    id: id.into(),
                    choice: Some(Choice { mode: 0, value: 0 }),
                }),
                false,
            );
        }
        state = Practice::after_event(state, o, None, true);
        let result = Practice::after_event(
            state,
            o,
            Some(Edit {
                id: "M08".into(),
                choice: None,
            }),
            false,
        )
        .unwrap();
        assert_eq!(result.settings.len(), 1);
        assert!(result.settings.contains_key("M09"));
        assert_eq!(result.elapsed_ms, 1000);
        assert_eq!(result.started_ms, 1000);
    }

    #[test]
    fn m02_heartbeat_only_and_full_reset() {
        let mut o = Options {
            pace: 3,
            self_check: true,
            ..Default::default()
        };
        let mut run = Practice::after_event(None, o, None, true);
        assert_eq!(run.as_ref().unwrap().elapsed_ms, 3000);
        o.pace = 10;
        run = Practice::after_event(run, o, None, false);
        assert_eq!(run.as_ref().unwrap().elapsed_ms, 3000);
        run = Practice::after_event(run, o, None, true);
        assert_eq!(run.as_ref().unwrap().elapsed_ms, 13000);
        assert_eq!(
            Practice::after_event(run, Options::default(), None, true),
            None
        );
    }
}
