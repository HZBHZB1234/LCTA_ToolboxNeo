//! Normalized event bus. Only events with a verified source are published;
//! everything else stays explicitly `unsupported` with a reason code.
#![cfg(windows)]
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EventKind {
    DisplayCallback,
    RuntimeInitReturned,
    RuntimeReady,
    RuntimeStopping,
    SceneChanged,
    MainTick,
    BattleEntered,
    BattleLeft,
    RoundStarted,
    RoundEnded,
    BattleValueChanged,
    ResourceChanged,
    UnitStateChanged,
    TimeScaleChanged,
    InputAction,
    InputStatsUpdated,
    ReportBuilding,
    ReportSending,
    ConnectivityChanged,
    RequestFinished,
    ConfigCommitted,
    FeatureFault,
    SessionStopping,
}

impl EventKind {
    pub const ALL: &'static [EventKind] = &[
        EventKind::DisplayCallback,
        EventKind::RuntimeInitReturned,
        EventKind::RuntimeReady,
        EventKind::RuntimeStopping,
        EventKind::SceneChanged,
        EventKind::MainTick,
        EventKind::BattleEntered,
        EventKind::BattleLeft,
        EventKind::RoundStarted,
        EventKind::RoundEnded,
        EventKind::BattleValueChanged,
        EventKind::ResourceChanged,
        EventKind::UnitStateChanged,
        EventKind::TimeScaleChanged,
        EventKind::InputAction,
        EventKind::InputStatsUpdated,
        EventKind::ReportBuilding,
        EventKind::ReportSending,
        EventKind::ConnectivityChanged,
        EventKind::RequestFinished,
        EventKind::ConfigCommitted,
        EventKind::FeatureFault,
        EventKind::SessionStopping,
    ];

    pub fn name(self) -> &'static str {
        match self {
            EventKind::DisplayCallback => "display_callback",
            EventKind::RuntimeInitReturned => "runtime_init_returned",
            EventKind::RuntimeReady => "runtime_ready",
            EventKind::RuntimeStopping => "runtime_stopping",
            EventKind::SceneChanged => "scene_changed",
            EventKind::MainTick => "main_tick",
            EventKind::BattleEntered => "battle_entered",
            EventKind::BattleLeft => "battle_left",
            EventKind::RoundStarted => "round_started",
            EventKind::RoundEnded => "round_ended",
            EventKind::BattleValueChanged => "battle_value_changed",
            EventKind::ResourceChanged => "resource_changed",
            EventKind::UnitStateChanged => "unit_state_changed",
            EventKind::TimeScaleChanged => "time_scale_changed",
            EventKind::InputAction => "input_action",
            EventKind::InputStatsUpdated => "input_stats_updated",
            EventKind::ReportBuilding => "report_building",
            EventKind::ReportSending => "report_sending",
            EventKind::ConnectivityChanged => "connectivity_changed",
            EventKind::RequestFinished => "request_finished",
            EventKind::ConfigCommitted => "config_committed",
            EventKind::FeatureFault => "feature_fault",
            EventKind::SessionStopping => "session_stopping",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventSupport {
    Supported,
    Unsupported(&'static str),
}

impl EventSupport {
    pub fn code(self) -> &'static str {
        match self {
            EventSupport::Supported => "supported",
            EventSupport::Unsupported(reason) => reason,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventCapability {
    pub kind: EventKind,
    pub name: &'static str,
    pub support: EventSupport,
    pub source: Option<String>,
}

struct State {
    counts: HashMap<EventKind, u32>,
    capabilities: HashMap<EventKind, (EventSupport, Option<String>)>,
}

pub struct EventBus {
    state: Mutex<State>,
    total: AtomicU32,
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new()
    }
}

impl EventBus {
    pub fn new() -> Self {
        let mut capabilities = HashMap::new();
        for kind in EventKind::ALL {
            capabilities.insert(*kind, (EventSupport::Unsupported("event_unproven"), None));
        }
        let mut counts = HashMap::new();
        for kind in EventKind::ALL {
            counts.insert(*kind, 0);
        }
        Self {
            state: Mutex::new(State {
                counts,
                capabilities,
            }),
            total: AtomicU32::new(0),
        }
    }

    /// Marks a source verified for this session. Host control events and
    /// observed init/shutdown hooks are the only sources enabled by default.
    pub fn set_supported(&self, kind: EventKind, source: &str) {
        if let Ok(mut state) = self.state.lock() {
            state
                .capabilities
                .insert(kind, (EventSupport::Supported, Some(source.to_string())));
        }
    }

    pub fn set_unsupported(&self, kind: EventKind, reason: &'static str) {
        if let Ok(mut state) = self.state.lock() {
            state
                .capabilities
                .insert(kind, (EventSupport::Unsupported(reason), None));
        }
    }

    /// Publishes an event only if a verified source was registered for it.
    pub fn publish(&self, kind: EventKind) -> bool {
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        let supported = matches!(
            state.capabilities.get(&kind).map(|(support, _)| *support),
            Some(EventSupport::Supported)
        );
        if !supported {
            return false;
        }
        *state.counts.entry(kind).or_insert(0) += 1;
        self.total.fetch_add(1, Ordering::Relaxed);
        true
    }

    pub fn count(&self, kind: EventKind) -> u32 {
        self.state
            .lock()
            .ok()
            .and_then(|state| state.counts.get(&kind).copied())
            .unwrap_or(0)
    }

    pub fn total(&self) -> u32 {
        self.total.load(Ordering::Relaxed)
    }

    pub fn capabilities(&self) -> Vec<EventCapability> {
        let Ok(state) = self.state.lock() else {
            return Vec::new();
        };
        EventKind::ALL
            .iter()
            .map(|kind| {
                let (support, source) = state
                    .capabilities
                    .get(kind)
                    .cloned()
                    .unwrap_or((EventSupport::Unsupported("event_unproven"), None));
                EventCapability {
                    kind: *kind,
                    name: kind.name(),
                    support,
                    source,
                }
            })
            .collect()
    }

    pub fn capability(&self, kind: EventKind) -> EventSupport {
        self.state
            .lock()
            .ok()
            .and_then(|state| state.capabilities.get(&kind).map(|(s, _)| *s))
            .unwrap_or(EventSupport::Unsupported("event_unproven"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unverified_events_stay_unsupported() {
        let bus = EventBus::new();
        assert_eq!(
            bus.capability(EventKind::BattleEntered),
            EventSupport::Unsupported("event_unproven")
        );
        assert!(!bus.publish(EventKind::BattleEntered));
        assert_eq!(bus.total(), 0);
        assert_eq!(bus.count(EventKind::BattleEntered), 0);
        // Verify one source; only that kind publishes.
        bus.set_supported(EventKind::RuntimeInitReturned, "il2cpp_init");
        assert!(bus.publish(EventKind::RuntimeInitReturned));
        assert!(!bus.publish(EventKind::MainTick));
        assert_eq!(bus.count(EventKind::RuntimeInitReturned), 1);
        assert_eq!(bus.total(), 1);
        let caps = bus.capabilities();
        assert_eq!(caps.len(), EventKind::ALL.len());
        let init = caps
            .iter()
            .find(|c| c.kind == EventKind::RuntimeInitReturned)
            .unwrap();
        assert_eq!(init.support, EventSupport::Supported);
        assert_eq!(init.source.as_deref(), Some("il2cpp_init"));
        let battle = caps
            .iter()
            .find(|c| c.kind == EventKind::BattleEntered)
            .unwrap();
        assert_eq!(battle.support, EventSupport::Unsupported("event_unproven"));
        // Revoking a capability stops further publishing.
        bus.set_unsupported(EventKind::RuntimeInitReturned, "hook_removed");
        assert!(!bus.publish(EventKind::RuntimeInitReturned));
        assert_eq!(bus.total(), 1);
    }
}
