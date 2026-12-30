//! An owned fixture. No external modules, address arithmetic or code patches.
use neo_game_enhancement::Options;
type Callback = fn() -> bool;
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Owner {
    Free,
    Neo,
    #[cfg(test)]
    Foreign,
}
#[derive(Clone, Copy)]
struct Slot {
    name: &'static str,
    callback: Callback,
    owner: Owner,
}
fn init() -> bool {
    true
}
fn tick() -> bool {
    true
}
fn fixture() -> [Slot; 2] {
    [
        Slot {
            name: "fixture_init",
            callback: init,
            owner: Owner::Free,
        },
        Slot {
            name: "fixture_tick",
            callback: tick,
            owner: Owner::Free,
        },
    ]
}

// Only the two synthetic interfaces below exist. The build id, exact names
// and their order must all match before a callback can be registered.
fn resolve(version: u32, slots: &[Slot]) -> Result<(), &'static str> {
    let expected = match version {
        1 => ["il2cpp_init", "il2cpp_runtime_invoke"],
        2 => ["fixture_init", "fixture_tick"],
        _ => return Err("build_unknown"),
    };
    if !slots.iter().map(|s| s.name).eq(expected) {
        return Err("export_mismatch");
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Event {
    Ready,
    Tick,
    Config,
    Stopping,
}
#[derive(Default)]
struct Bus {
    listeners: Vec<(Event, fn(&mut u32))>,
    count: u32,
}
impl Bus {
    fn publish(&mut self, event: Event) {
        for &(kind, callback) in &self.listeners {
            if kind == event {
                callback(&mut self.count);
            }
        }
    }
    fn subscribe(&mut self, event: Event, callback: fn(&mut u32)) {
        self.listeners.push((event, callback));
    }
}
struct HookRegistry {
    slots: [Slot; 2],
    installed: Vec<usize>,
}
impl HookRegistry {
    fn install(&mut self) -> Result<(), &'static str> {
        for i in 0..self.slots.len() {
            if self.slots[i].owner != Owner::Free {
                self.restore();
                return Err("hook_conflict");
            }
            self.slots[i].owner = Owner::Neo;
            self.installed.push(i);
        }
        Ok(())
    }
    fn restore(&mut self) -> bool {
        let mut complete = true;
        for i in self.installed.drain(..).rev() {
            let owner = &mut self.slots[i].owner;
            if *owner == Owner::Neo {
                *owner = Owner::Free;
            } else {
                complete = false;
            }
        }
        complete
    }
    fn invoke(&self, i: usize, enabled: bool, bus: &mut Bus) -> bool {
        let slot = self.slots[i];
        let ok = (slot.callback)();
        if ok && enabled && slot.owner == Owner::Neo {
            bus.publish([Event::Ready, Event::Tick][i]);
        }
        ok
    }
}
pub struct Runtime {
    hooks: HookRegistry,
    bus: Bus,
    enabled: bool,
    pub options: Options,
}
impl Runtime {
    pub fn start() -> Result<Self, &'static str> {
        Self::bind(2, fixture())
    }
    fn bind(version: u32, slots: [Slot; 2]) -> Result<Self, &'static str> {
        resolve(version, &slots)?;
        let mut hooks = HookRegistry {
            slots,
            installed: vec![],
        };
        hooks.install()?;
        let mut bus = Bus::default();
        for event in [Event::Ready, Event::Tick, Event::Config, Event::Stopping] {
            bus.subscribe(event, |n| *n = n.saturating_add(1));
        }
        if !hooks.invoke(0, true, &mut bus) {
            hooks.restore();
            return Err("init_failed");
        }
        Ok(Self {
            hooks,
            bus,
            enabled: true,
            options: Options::default(),
        })
    }
    pub fn tick(&mut self) -> bool {
        if self.enabled
            && self.options.self_check
            && self.hooks.slots.iter().any(|slot| slot.owner != Owner::Neo)
        {
            self.stop();
            return false;
        }
        self.hooks.invoke(1, self.enabled, &mut self.bus)
    }
    pub fn configure(&mut self, options: Options) -> bool {
        if !self.enabled || !options.valid() {
            return false;
        }
        self.options = options;
        self.bus.publish(Event::Config);
        true
    }
    pub fn events(&self) -> u32 {
        self.bus.count
    }
    pub fn stop(&mut self) -> bool {
        if !self.enabled {
            return true;
        }
        self.enabled = false;
        self.options = Options::default();
        self.bus.publish(Event::Stopping);
        self.bus.listeners.clear();
        self.hooks.restore()
    }
}
impl Drop for Runtime {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    #[test]
    fn contract_is_whole_and_versioned() {
        let mut slots = fixture();
        assert!(resolve(2, &slots).is_ok());
        assert!(resolve(3, &slots).is_err());
        assert!(resolve(2, &slots[..1]).is_err());
        slots.swap(0, 1);
        assert!(resolve(2, &slots).is_err());
        slots[0].name = "il2cpp_init";
        assert!(resolve(1, &slots).is_err());
        slots[1].name = "il2cpp_runtime_invoke";
        assert!(resolve(1, &slots).is_ok());
        slots[1] = slots[0];
        assert!(resolve(1, &slots).is_err());
    }
    #[test]
    fn framework_conflict_rolls_back_only_ours() {
        let mut h = HookRegistry {
            slots: fixture(),
            installed: vec![],
        };
        h.slots[1].owner = Owner::Foreign;
        assert!(h.install().is_err());
        assert_eq!(h.slots[0].owner, Owner::Free);
        assert_eq!(h.slots[1].owner, Owner::Foreign);
        let mut r = Runtime::start().unwrap();
        r.hooks.slots[0].owner = Owner::Foreign;
        assert!(!r.stop());
        assert_eq!(r.hooks.slots[0].owner, Owner::Foreign);
    }
    #[test]
    fn init_failure_does_not_tick() {
        let mut slots = fixture();
        slots[0].callback = || false;
        slots[1].callback = || panic!("must not tick");
        assert!(Runtime::bind(2, slots).is_err());
    }
    #[test]
    fn self_check_revokes_on_takeover() {
        let mut r = Runtime::start().unwrap();
        assert!(r.configure(Options {
            self_check: true,
            pace: 3,
            ..Default::default()
        }));
        r.hooks.slots[1].owner = Owner::Foreign;
        assert!(!r.tick());
        assert_eq!(r.options, Options::default());
        assert_eq!(r.hooks.slots[1].owner, Owner::Foreign);
        assert!(!r.configure(Options::default()));
    }
    #[test]
    fn once_per_call_and_passthrough() {
        static CALLS: AtomicU32 = AtomicU32::new(0);
        let mut slots = fixture();
        slots[1].callback = || {
            CALLS.fetch_add(1, Ordering::SeqCst);
            true
        };
        let mut r = Runtime::bind(2, slots).unwrap();
        r.bus.subscribe(Event::Tick, |n| *n += 10);
        assert!(r.tick());
        assert_eq!(r.events(), 12);
        assert!(r.stop() && r.stop() && r.tick());
        assert_eq!(r.events(), 13);
        assert_eq!(CALLS.load(Ordering::SeqCst), 2);
        assert!(!r.configure(Options::default()));
    }
}
