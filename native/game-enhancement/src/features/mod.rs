//! Display-only modules. The control thread owns subscriptions. All object
//! access stays on the stack of a verified game callback.
mod access;
mod camera;
mod frames;
mod gifts;
mod inspect;
mod mods;
mod precise;
mod rpg;
mod security;
use crate::events::{EventBus, EventKind};
use crate::hooks::{HookAbi, HookCall, HookRegistry, HookSubscriber, Phase, Subscription};
use crate::members::{MemberResolver, TypeKind as K};
use access::Access;
use neo_game_enhancement::{display::Panel, Feedback, Options};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, Instant};
type Result<T> = std::result::Result<T, &'static str>;
type Restore = Box<dyn FnOnce()>;

#[derive(Default)]
struct View {
    data: Feedback,
    unit_at: Option<Instant>,
    gift_at: Option<Instant>,
    buff_at: Option<Instant>,
    owner: Option<i32>,
    rpg_at: Option<Instant>,
    points: Vec<(Instant, neo_game_enhancement::display::Point)>,
}
impl View {
    fn clear_scene(&mut self) {
        let keys = std::mem::take(&mut self.data.panel.keywords);
        self.data.panel = Panel::default();
        self.data.panel.keywords = keys;
        self.points.clear();
        self.owner = None;
    }
    fn snapshot(&mut self) -> Feedback {
        let p = &mut self.data.panel;
        if let Some(t) = self.unit_at {
            let age = t.elapsed().as_millis();
            if age > 6000 {
                p.unit = None
            } else if let Some(u) = p.unit.as_mut() {
                u.age_ms = age as u32
            }
        }
        if self
            .gift_at
            .is_some_and(|t| t.elapsed() > Duration::from_secs(5))
        {
            p.gift = None
        }
        if self
            .buff_at
            .is_some_and(|t| t.elapsed() > Duration::from_secs(6))
        {
            p.buffs.clear()
        }
        if self
            .rpg_at
            .is_some_and(|t| t.elapsed() > Duration::from_secs(2))
        {
            p.exploration = None
        }
        self.points
            .retain(|(t, _)| t.elapsed() < Duration::from_millis(650));
        p.map = self.points.iter().map(|(_, x)| x.clone()).collect();
        self.data.clone()
    }
}
struct Shared {
    view: Mutex<View>,
    events: Arc<EventBus>,
    epoch: AtomicU64,
    shutdown: Arc<AtomicBool>,
    fps: frames::Override,
    mods: mods::ModStore,
    security: security::SecStore,
}
pub struct Modules {
    shared: Arc<Shared>,
    tokens: Mutex<Vec<Subscription>>,
}
impl Modules {
    pub fn new(events: Arc<EventBus>, shutdown: Arc<AtomicBool>) -> Self {
        Self {
            shared: Arc::new(Shared {
                events,
                view: Mutex::default(),
                epoch: AtomicU64::new(0),
                shutdown,
                fps: Default::default(),
                mods: Default::default(),
                security: Default::default(),
            }),
            tokens: Mutex::default(),
        }
    }
    pub fn feedback(&self) -> Feedback {
        self.shared
            .view
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .snapshot()
    }
    pub fn configure(&self, hooks: &HookRegistry, members: Arc<MemberResolver>, o: Options) {
        let mut tokens = self.tokens.lock().unwrap_or_else(|e| e.into_inner());
        let epoch = self.shared.epoch.fetch_add(1, Ordering::AcqRel) + 1;
        for token in tokens.drain(..) {
            hooks.unsubscribe(&token);
        }
        let f = o.features;
        // Track that a modification was configured at any time this session,
        // even while the security module itself stays off.
        self.shared.security.mark_mods(&o.mods);
        let requests = [
            ("E01", o.display.precise),
            ("E02", o.display.shake < 100),
            ("E03", f.lock_zoom),
            ("E04", f.zoom_percent.is_some()),
            ("E05", f.combine),
            ("E06", f.shop),
            ("E07", f.hud != 0),
            ("E08", f.auto_fps),
            ("E09", f.units),
            ("E10", f.markers != 0),
            ("E11", f.minimap),
            ("A15", f.battle),
            ("A16", f.cards),
            ("A22", f.buffs),
            ("A23", f.keywords),
            ("A26", f.inventory),
            ("B14", f.exploration),
        ];
        {
            let mut view = self.shared.view.lock().unwrap_or_else(|e| e.into_inner());
            // Keep current readouts for independent modules during a config edit.
            if !f.units && !f.cards {
                view.data.panel.unit = None;
            }
            if !f.cards {
                if let Some(unit) = view.data.panel.unit.as_mut() {
                    unit.shield = None;
                    unit.speed = None
                }
            }
            if !f.battle {
                view.data.panel.turn = None
            }
            if !f.buffs {
                view.data.panel.buffs.clear()
            }
            if !f.inventory {
                view.data.panel.inventory.clear()
            }
            if !f.exploration {
                view.data.panel.exploration = None;
                view.rpg_at = None
            }
            if view
                .data
                .panel
                .gift
                .as_ref()
                .is_some_and(|g| if g.shop { !f.shop } else { !f.combine })
            {
                view.data.panel.gift = None
            }
            view.points.retain(|(_, p)| {
                if p.kind == 0 {
                    f.minimap
                } else {
                    f.markers & p.kind != 0 || f.minimap && f.markers == 0
                }
            });
            view.data.panel.keywords.clear();
            view.data.receipts.clear();
        }
        if !f.auto_fps {
            self.shared.fps.release();
            if !self.shared.fps.wait_restored() {
                let mut v = self.shared.view.lock().unwrap();
                v.data.receipts.entry("E08".into()).or_default().error =
                    Some("restore_incomplete".into());
            }
        }
        let mods_needed = o.mods.active()
            || o.mods.action.is_some()
            || self.shared.mods.needs_restore();
        let security_needed = o.security.active() || self.shared.security.needs_cleanup();
        if !requests.iter().any(|x| x.1) && !mods_needed && !security_needed {
            return;
        }
        if self.shared.shutdown.load(Ordering::Acquire) {
            return;
        }
        let attached = Access::attach(members);
        for (id, enabled) in requests {
            if !enabled {
                continue;
            }
            self.shared
                .view
                .lock()
                .unwrap()
                .data
                .receipts
                .entry(id.to_owned())
                .or_default();
            let start = tokens.len();
            let armed = Arc::new(AtomicBool::new(false));
            let oo = o.clone();
            let result = catch_unwind(AssertUnwindSafe(|| {
                let (a, _guard) = attached.as_ref().map_err(|e| *e)?;
                let mut binder = Binder {
                    a,
                    hooks,
                    tokens: &mut tokens,
                    shared: &self.shared,
                    id,
                    o: oo,
                    epoch,
                    armed: armed.clone(),
                };
                match id {
                    "E01" => precise::bind(&mut binder),
                    "E02" | "E03" | "E04" => camera::bind(&mut binder),
                    "E05" | "E06" => gifts::bind(&mut binder),
                    "E07" => Err("hud_groups_unverified"),
                    "E08" => frames::bind(&mut binder),
                    "E10" | "E11" | "B14" => rpg::bind(&mut binder),
                    _ => inspect::bind(&mut binder),
                }
            }))
            .unwrap_or(Err("bind_panic"));
            if let Err(error) = result {
                for token in tokens.drain(start..) {
                    hooks.unsubscribe(&token);
                }
                if id == "E08" {
                    self.shared.fps.release();
                }
                self.shared.fault(id, epoch, error);
            } else {
                armed.store(true, Ordering::Release);
            }
        }
        if mods_needed || o.mods.active() || o.mods.action.is_some() {
            let attach_error = attached
                .as_ref()
                .err()
                .copied()
                .unwrap_or("domain_unavailable");
            let access = attached.as_ref().ok().map(|(a, _)| a);
            let shared = self.shared.clone();
            let mods = o.mods.clone();
            if catch_unwind(AssertUnwindSafe(|| {
                mods::configure(
                    &shared,
                    hooks,
                    access,
                    attach_error,
                    mods.clone(),
                    epoch,
                    &mut tokens,
                )
            }))
            .is_err()
            {
                let mut view = self.shared.view.lock().unwrap_or_else(|e| e.into_inner());
                for id in o.mods.enabled_ids() {
                    view.data.receipts.entry(id.to_string()).or_default().error =
                        Some("mod_panic".into());
                }
                if let Some(act) = &o.mods.action {
                    view.data
                        .receipts
                        .entry(act.receipt_id().to_string())
                        .or_default()
                        .error = Some("mod_panic".into());
                }
            }
        }
        // Security modules: input-statistics detours are restored when the
        // option is off; outbound hooks bind independently per domain and
        // record their own receipts.
        if security_needed || o.security.active() {
            let attach_error = attached
                .as_ref()
                .err()
                .copied()
                .unwrap_or("domain_unavailable");
            let access = attached.as_ref().ok().map(|(a, _)| a);
            let shared = self.shared.clone();
            let security = o.security;
            let mods = o.mods;
            if catch_unwind(AssertUnwindSafe(|| {
                security::configure(
                    &shared,
                    hooks,
                    access.ok_or(attach_error),
                    &security,
                    &mods,
                    epoch,
                    &mut tokens,
                )
            }))
            .is_err()
            {
                let mut view = self.shared.view.lock().unwrap_or_else(|e| e.into_inner());
                for id in security.enabled_ids() {
                    view.data.receipts.entry(id.to_string()).or_default().error =
                        Some("security_panic".into());
                }
            }
        }
    }
    pub fn stop(&self, hooks: &HookRegistry, members: Arc<MemberResolver>) -> bool {
        self.shared.mods.cancel_pending();
        self.configure(hooks, members, Options::default());
        self.shared.fps.wait_restored()
    }
    /// Cancels armed one-shot effects without touching display settings
    /// (used when a real session is paused back to defaults).
    pub fn cancel_mods(&self) {
        self.shared.mods.cancel_pending();
    }
}
impl Shared {
    fn fault(&self, id: &str, epoch: u64, code: &str) {
        let mut view = self.view.lock().unwrap_or_else(|e| e.into_inner());
        if self.epoch.load(Ordering::Acquire) != epoch {
            return;
        }
        if let Some(row) = view.data.receipts.get_mut(id) {
            row.error = Some(code.into())
        }
        drop(view);
        if id == "E08" {
            self.fps.release();
        }
        self.events.publish(EventKind::FeatureFault);
    }
}
struct Binder<'a> {
    armed: Arc<AtomicBool>,
    a: &'a Access,
    hooks: &'a HookRegistry,
    tokens: &'a mut Vec<Subscription>,
    shared: &'a Arc<Shared>,
    id: &'static str,
    o: Options,
    epoch: u64,
}
type Handler = fn(&Source, &HookCall) -> Result<()>;
struct Source {
    armed: Arc<AtomicBool>,
    a: Access,
    shared: Arc<Shared>,
    epoch: u64,
    id: &'static str,
    o: Options,
    handler: Option<Handler>,
}
impl Binder<'_> {
    fn source(&self, handler: Option<Handler>) -> Arc<Source> {
        Arc::new(Source {
            armed: self.armed.clone(),
            a: self.a.clone(),
            shared: self.shared.clone(),
            epoch: self.epoch,
            id: self.id,
            o: self.o.clone(),
            handler,
        })
    }
    fn listen(
        &mut self,
        path: &str,
        name: &str,
        args: &[K],
        handler: Option<Handler>,
    ) -> Result<()> {
        let text = self.id == "E01";
        if !text
            && (args.len() > 2
                || args
                    .iter()
                    .any(|k| !matches!(k, K::Class | K::I4 | K::Boolean | K::Object | K::String)))
        {
            return Err("abi_mismatch");
        }
        let m = self.a.method(
            path,
            name,
            args,
            if text { K::String } else { K::Void },
            text,
        )?;
        let token = self
            .hooks
            .subscribe_abi(
                m.pointer,
                self.source(handler),
                if text { HookAbi::Text } else { HookAbi::Int },
            )
            .map_err(|e| e.code())?;
        self.tokens.push(token);
        self.shared
            .events
            .set_supported(EventKind::DisplayCallback, "il2cpp_member");
        Ok(())
    }
    fn scene(&mut self) -> Result<()> {
        self.listen(
            "GlobalGameManager",
            "SetFrameRateOnSceneLoaded",
            &[K::String],
            Some(clear_scene),
        )
    }
}
fn clear_scene(s: &Source, _: &HookCall) -> Result<()> {
    s.shared.mods.clear_scene();
    s.update(|v| {
        v.clear_scene();
        v.data.mods.selected_unit = 0;
        v.data.mods.allies = 0;
        v.data.mods.enemies = 0;
    });
    Ok(())
}
impl Source {
    fn active(&self) -> bool {
        self.armed.load(Ordering::Acquire)
            && !self.shared.shutdown.load(Ordering::Acquire)
            && self.shared.epoch.load(Ordering::Acquire) == self.epoch
            && self.shared.view.lock().is_ok_and(|v| {
                v.data
                    .receipts
                    .get(self.id)
                    .is_some_and(|r| r.error.is_none())
            })
    }
    fn update(&self, edit: impl FnOnce(&mut View)) {
        if let Ok(mut v) = self.shared.view.lock() {
            if self.shared.epoch.load(Ordering::Acquire) == self.epoch {
                edit(&mut v)
            }
        }
    }
    fn hit(&self) {
        self.update(|v| {
            if let Some(r) = v.data.receipts.get_mut(self.id) {
                r.hits = r.hits.saturating_add(1)
            }
        })
    }
    fn run<T>(&self, work: impl FnOnce() -> Result<T>) -> Option<T> {
        if !self.active() {
            return None;
        }
        match catch_unwind(AssertUnwindSafe(|| {
            if !self.a.current() {
                return Err("domain_or_thread");
            }
            if !self.shared.events.publish(EventKind::DisplayCallback) {
                return Err("source_unavailable");
            }
            work()
        }))
        .unwrap_or(Err("callback_panic"))
        {
            Ok(value) => Some(value),
            Err(e) => {
                self.shared.fault(self.id, self.epoch, e);
                None
            }
        }
    }
}
impl HookSubscriber for Source {
    fn on_phase(&self, call: &HookCall) {
        if call.phase == Phase::Return {
            if let Some(handler) = self.handler {
                self.run(|| handler(self, call));
            }
        }
    }
    fn scope(&self, call: &HookCall) -> Option<Restore> {
        if self.handler.is_some() {
            return None;
        }
        self.run(|| camera::begin(self, call.args[0])).flatten()
    }
    fn text(&self, rate: f32, _: usize) -> Option<usize> {
        self.run(|| precise::replace(self, rate)).flatten()
    }
}
