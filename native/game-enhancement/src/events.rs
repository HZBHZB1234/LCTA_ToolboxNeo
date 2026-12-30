use neo_game_enhancement::{FeatureId, UnitTarget};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Ready,
    SceneChanged,
    BattleEntered,
    BattleExited,
    Turn(u32),
    UnitRegistered(UnitTarget),
}

type Listener = Arc<dyn Fn(Event) + Send + Sync>;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Subscription(u64);

#[derive(Default)]
struct Subscribers {
    next: u64,
    listeners: Arc<Vec<(Subscription, FeatureId, Listener)>>,
}

/// Dispatch uses a snapshot. Removal takes effect on the next dispatch.
/// Listeners should only update counters or enqueue lightweight work.
#[derive(Clone, Default)]
pub struct EventBus(Arc<Mutex<Subscribers>>);

impl EventBus {
    pub fn subscribe(
        &self,
        owner: FeatureId,
        f: impl Fn(Event) + Send + Sync + 'static,
    ) -> Subscription {
        let mut state = self.0.lock().unwrap();
        state.next += 1;
        let id = Subscription(state.next);
        Arc::make_mut(&mut state.listeners).push((id, owner, Arc::new(f)));
        id
    }
    pub fn unsubscribe(&self, id: Subscription) {
        Arc::make_mut(&mut self.0.lock().unwrap().listeners).retain(|s| s.0 != id);
    }
    pub fn remove_owner(&self, owner: FeatureId) {
        Arc::make_mut(&mut self.0.lock().unwrap().listeners).retain(|s| s.1 != owner);
    }
    pub fn emit(&self, event: Event) {
        let listeners = self.0.lock().unwrap().listeners.clone();
        for (_, _, callback) in listeners.iter() {
            callback(event);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neo_game_enhancement::DisplayId;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn dispatch_allows_removal_from_a_callback() {
        let bus = EventBus::default();
        let count = Arc::new(AtomicU32::new(0));
        let owner = FeatureId::Display(DisplayId::E01);
        let b = bus.clone();
        let c = count.clone();
        bus.subscribe(owner, move |event| {
            if let Event::Turn(n) = event {
                c.fetch_add(n, Ordering::Relaxed);
                b.remove_owner(owner);
            }
        });
        let other = bus.subscribe(FeatureId::Display(DisplayId::E02), |_| panic!("removed"));
        bus.unsubscribe(other);
        bus.emit(Event::Ready);
        bus.emit(Event::Turn(2));
        bus.emit(Event::Turn(4));
        assert_eq!(count.load(Ordering::Relaxed), 2);
    }
}
