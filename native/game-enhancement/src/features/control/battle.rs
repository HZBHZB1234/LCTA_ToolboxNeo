use super::*;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

const MAX_UNITS: usize = 128;
const DELAY: Duration = Duration::from_millis(200);
const REFILL: Duration = Duration::from_millis(100);

#[derive(Clone, Copy)]
struct FieldUnits {
    units: Units,
    manager: Class,
    instance: Field,
    alive: Method,
    dead: Method,
    retreated: Method,
}

impl FieldUnits {
    fn bind(rt: &dyn Runtime) -> Result<Self> {
        let units = Units::bind(rt)?;
        let manager = rt.class("", "BattleObjectManager")?;
        let check = |name| rt.method(units.class, name, &[], Type::Bool);
        Ok(Self {
            units,
            manager,
            instance: rt.field(manager, "_instance")?,
            alive: check("IsAliveOnBattleField")?,
            dead: check("IsDead")?,
            retreated: check("IsRetreated")?,
        })
    }

    fn manager(self, rt: &dyn Runtime) -> Result<Object> {
        singleton(rt, self.manager, self.instance)
    }

    fn valid(self, rt: &dyn Runtime, unit: Object, side: Side) -> Result<bool> {
        let check = |method| flag(invoke(rt, method, unit, &[])?);
        Ok(self.units.matches(rt, unit, side)?
            && !check(self.dead)?
            && check(self.alive)?
            && !check(self.retreated)?
            && number(rt, self.units.hp, unit)? > 0)
    }

    fn by_id(self, rt: &dyn Runtime) -> Result<Method> {
        rt.method(
            self.manager,
            "GetModel",
            &[Type::I32],
            Type::Object(self.units.class),
        )
    }
}

enum Source {
    List(Method),
    Ids { next: Method, get: Method },
}

struct Roster {
    field: FieldUnits,
    source: Source,
}

impl Roster {
    fn bind(rt: &dyn Runtime) -> Result<Self> {
        let field = FieldUnits::bind(rt)?;
        let source = match rt.method_by_arity(field.manager, "GetAliveList", 2, None) {
            Ok(method) => Source::List(method),
            // Some bindings cannot marshal GENERICINST List<BattleUnitModel>.
            // D 21170, 21513. IDs start at 1 and the upper bound is exclusive.
            Err(Error::AbiUnsupported) => Source::Ids {
                next: rt.method(
                    field.manager,
                    "get_NextBattleUnitInstanceID",
                    &[],
                    Type::I32,
                )?,
                get: field.by_id(rt)?,
            },
            Err(e) => return Err(e),
        };
        Ok(Self { field, source })
    }

    fn snapshot(&self, rt: &dyn Runtime, side: Side) -> Result<Vec<Option<Object>>> {
        let manager = self.field.manager(rt)?;
        let mut members = Vec::new();
        let mut push = |value: Result<Value>| -> Result<()> {
            let unit = match value.and_then(reference) {
                Err(Error::InstanceType) => None,
                other => other?,
            };
            members.push(unit.filter(|_| !members.contains(&unit)));
            Ok(())
        };
        match self.source {
            Source::List(get) => {
                let args = [
                    Value::Bool(true),
                    enum_value(self.field.units.faction, side as i32),
                ];
                let list =
                    reference(invoke(rt, get, manager, &args)?)?.ok_or(Error::FeatureFailed)?;
                let list = Collection::List(list);
                let len = rt.len(list)?;
                if len > MAX_UNITS {
                    return Err(Error::StateLimit);
                }
                for i in 0..len {
                    push(rt.element(list, i))?;
                }
            }
            Source::Ids { next, get } => {
                let end = number(rt, next, manager)?;
                if !(1..=MAX_UNITS as i32 + 1).contains(&end) {
                    return Err(Error::StateLimit);
                }
                for id in 1..end {
                    push(invoke(rt, get, manager, &[Value::I32(id)]))?;
                }
            }
        }
        Ok(members)
    }
}

struct Death {
    method: Method,
    source: Class,
    timing: Class,
}

impl Death {
    fn bind(rt: &dyn Runtime, units: Units) -> Result<Self> {
        let source = rt.class("", "DAMAGE_SOURCE_TYPE")?;
        let timing = rt.class("", "BATTLE_EVENT_TIMING")?;
        let method = rt.method(
            units.class,
            "InstantDeath",
            &[
                Type::ValueType(source),
                Type::ValueType(timing),
                Type::Object(units.class),
                Type::Object(rt.class("", "BattleActionModel")?),
            ],
            Type::Void,
        )?;
        Ok(Self {
            method,
            source,
            timing,
        })
    }

    fn apply(&self, rt: &dyn Runtime, field: FieldUnits, unit: Object) -> Result<bool> {
        if !field.valid(rt, unit, Side::Enemy)? {
            return Ok(false);
        }
        // FORCED, NONE. Keep the normal immortal/script handling.
        let result = invoke(
            rt,
            self.method,
            unit,
            &[
                enum_value(self.source, 9),
                enum_value(self.timing, 39),
                Value::Object(None),
                Value::Object(None),
            ],
        )?;
        if result != Value::Void {
            return Err(Error::FieldType);
        }
        if !flag(invoke(rt, field.dead, unit, &[])?)? && number(rt, field.units.hp, unit)? > 0 {
            return Err(Error::StateConflict);
        }
        Ok(true)
    }
}

struct Clear;

impl Clear {
    fn run(rt: &dyn Runtime, receipt: &mut Receipt) -> Result<()> {
        let scene = rt.method(
            rt.class("Utils", "UnityUtils")?,
            "IsBattleScene",
            &[],
            Type::Bool,
        )?;
        if !flag(rt.call(scene, Receiver::Static, &[], CallMode::Invoke)?)? {
            receipt.message = Some("当前不在战斗场景".into());
            return Err(Error::FeatureFailed);
        }
        let roster = Roster::bind(rt)?;
        let death = Death::bind(rt, roster.field.units)?;
        // No more reads of the live list after the first InstantDeath.
        let members = roster.snapshot(rt, Side::Enemy)?;
        let mut skipped = 0;
        let mut failed = 0;
        let mut first = None;
        for unit in members {
            let result = unit.map_or(Ok(false), |u| death.apply(rt, roster.field, u));
            match result {
                Ok(true) => receipt.hits += 1,
                Ok(false) | Err(Error::InstanceType) => skipped += 1,
                Err(e) => {
                    first.get_or_insert(e);
                    failed += 1;
                }
            }
        }
        receipt.value = Some(receipt.hits.into());
        receipt.message = Some(format!(
            "当场清敌成功 {}，跳过 {skipped}，失败 {failed}。仅处理本次快照，不保证后续波次或结算",
            receipt.hits
        ));
        if let Some(e) = first {
            return Err(e);
        }
        if receipt.hits == 0 {
            return Err(Error::FeatureFailed);
        }
        Ok(())
    }
}

impl Feature for Clear {
    fn id(&self) -> FeatureId {
        FeatureId::Mod(ModId::A07)
    }
    fn configure(&mut self, _: &mut FeatureContext<'_>, _: &Options) -> Result<()> {
        Ok(())
    }
    fn action(&mut self, ctx: &mut FeatureContext<'_>, action: &Action) -> Result<()> {
        let receipt = &mut *ctx.out.receipt;
        *receipt = Receipt::default();
        if !matches!(action, Action::A07 {}) {
            return Err(Error::InvalidArgument);
        }
        Self::run(ctx.runtime.as_ref(), receipt).inspect_err(|e| {
            receipt
                .message
                .get_or_insert_with(|| format!("无法取得当前战斗敌方快照或解析即死方法（{e}）"));
        })
    }
}

// Object is an identity token only. Never invoke through a queued handle.
#[derive(Clone, Copy, PartialEq)]
struct Spawn {
    unit: Object,
    id: i32,
}

#[derive(Default)]
struct Queue {
    waiting: VecDeque<(Spawn, Instant)>,
    done: VecDeque<Spawn>,
}

impl Queue {
    fn push(&mut self, spawn: Spawn, now: Instant) -> Result<()> {
        if self.done.contains(&spawn) || self.waiting.iter().any(|(s, _)| *s == spawn) {
            return Ok(());
        }
        if self.waiting.len() >= 64 {
            return Err(Error::StateLimit);
        }
        self.waiting.push_back((spawn, now));
        Ok(())
    }

    fn pop(&mut self, now: Instant) -> Option<Spawn> {
        if now.saturating_duration_since(self.waiting.front()?.1) < DELAY {
            return None;
        }
        let (spawn, _) = self.waiting.pop_front()?;
        if self.done.len() >= MAX_UNITS {
            self.done.pop_front();
        }
        self.done.push_back(spawn);
        Some(spawn)
    }
}

struct Spawns {
    field: FieldUnits,
    death: Death,
    instance_id: Method,
    get: Method,
    queue: Mutex<Queue>,
    reset: AtomicBool,
    stats: Stats,
}

impl Spawns {
    fn bind(rt: &dyn Runtime) -> Result<Self> {
        let field = FieldUnits::bind(rt)?;
        Ok(Self {
            field,
            death: Death::bind(rt, field.units)?,
            instance_id: rt.method(field.units.class, "get_InstanceID", &[], Type::I32)?,
            get: field.by_id(rt)?,
            queue: Mutex::default(),
            reset: AtomicBool::default(),
            stats: Stats::default(),
        })
    }

    fn queue(&self) -> Result<std::sync::MutexGuard<'_, Queue>> {
        let mut queue = self.queue.try_lock().map_err(|_| Error::StateConflict)?;
        if self.reset.swap(false, Ordering::AcqRel) {
            *queue = Queue::default();
        }
        Ok(queue)
    }

    fn enqueue(&self, rt: &dyn Runtime, unit: Object) -> Result<bool> {
        if self.field.units.matches(rt, unit, Side::Enemy)?
            && !flag(invoke(rt, self.field.dead, unit, &[])?)?
        {
            let id = number(rt, self.instance_id, unit)?;
            self.queue()?.push(Spawn { unit, id }, Instant::now())?;
        }
        Ok(false)
    }

    fn tick(&self, rt: &dyn Runtime, now: Instant) -> Result<bool> {
        // At most one call per update. Mark done before invoking any managed code.
        let Some(spawn) = self.queue()?.pop(now) else {
            return Ok(false);
        };
        let manager = self.field.manager(rt)?;
        let Some(unit) = reference(invoke(rt, self.get, manager, &[Value::I32(spawn.id)])?)? else {
            return Ok(false);
        };
        if unit != spawn.unit {
            return Ok(false);
        }
        self.death.apply(rt, self.field, unit)
    }
}

struct Sanity {
    roster: Roster,
    has: Method,
    current: Method,
    max: Method,
    change: Method,
    last: Mutex<Option<Instant>>,
    stats: Stats,
}

impl Sanity {
    fn bind(rt: &dyn Runtime) -> Result<Self> {
        let roster = Roster::bind(rt)?;
        let unit = roster.field.units.class;
        Ok(Self {
            roster,
            has: rt.method(unit, "HasMp", &[], Type::Bool)?,
            current: rt.method(unit, "get_Mp", &[], Type::I32)?,
            max: rt.method(unit, "GetMaxMp", &[], Type::I32)?,
            change: rt.method(unit, "ChangeMp", &[Type::I32], Type::I32)?,
            last: Mutex::default(),
            stats: Stats::default(),
        })
    }

    fn clamp(&self, rt: &dyn Runtime, unit: Object) -> Result<bool> {
        if !self.roster.field.valid(rt, unit, Side::Ally)?
            || !flag(invoke(rt, self.has, unit, &[])?)?
        {
            return Ok(false);
        }
        let max = number(rt, self.max, unit)?;
        if number(rt, self.current, unit)? == max {
            return Ok(false);
        }
        integer(invoke(rt, self.change, unit, &[Value::I32(max)])?)?;
        if number(rt, self.current, unit)? != max {
            return Err(Error::StateConflict);
        }
        Ok(true)
    }

    fn tick(&self, rt: &dyn Runtime, now: Instant) -> Result<bool> {
        {
            let Ok(mut last) = self.last.try_lock() else {
                return Ok(false);
            };
            if last.is_some_and(|t| now.saturating_duration_since(t) < REFILL) {
                return Ok(false);
            }
            *last = Some(now);
        }
        for unit in self.roster.snapshot(rt, Side::Ally)?.into_iter().flatten() {
            match self.clamp(rt, unit) {
                Err(Error::InstanceType) => continue,
                result => self.stats.record(result),
            }
        }
        Ok(false)
    }
}

#[derive(Default, Clone)]
struct Work {
    spawns: Option<Arc<Spawns>>,
    sanity: Option<Arc<Sanity>>,
}

#[derive(Default)]
struct Tick {
    work: Mutex<Work>,
    installed: AtomicBool,
    running: AtomicBool,
}

impl Tick {
    fn run(&self, rt: &dyn Runtime) {
        if self.running.swap(true, Ordering::AcqRel) {
            return;
        }
        struct Reset<'a>(&'a AtomicBool);
        impl Drop for Reset<'_> {
            fn drop(&mut self) {
                self.0.store(false, Ordering::Release);
            }
        }
        let _reset = Reset(&self.running);
        let Ok(work) = self.work.try_lock().map(|w| w.clone()) else {
            return;
        };
        let now = Instant::now();
        if let Some(spawns) = work.spawns {
            spawns.stats.record(spawns.tick(rt, now));
        }
        if let Some(sanity) = work.sanity {
            sanity.stats.record(sanity.tick(rt, now));
        }
    }
}

pub(super) fn register(features: &mut Features) -> Result<()> {
    let tick = Arc::<Tick>::default();
    for role in [Role::Spawn, Role::Sanity] {
        features.register(Battle {
            role,
            tick: tick.clone(),
            timer: Hooks::default(),
            adds: Hooks::default(),
        })?;
    }
    features.register(Clear)
}

#[derive(Clone, Copy)]
enum Role {
    Spawn,
    Sanity,
}

struct Battle {
    role: Role,
    tick: Arc<Tick>,
    timer: Hooks,
    adds: Hooks,
}

impl Battle {
    fn work(&self) -> Result<std::sync::MutexGuard<'_, Work>> {
        self.tick.work.lock().map_err(|_| Error::FeatureFailed)
    }

    fn start(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        let rt = ctx.runtime.clone();
        if !self.tick.installed.load(Ordering::Acquire) {
            let update = rt.method(
                rt.class("", "StageController")?,
                "FixedUpdate",
                &[Type::F32],
                Type::Void,
            )?;
            let tick = self.tick.clone();
            let runtime = rt.clone();
            // SAFETY: D 245734, observe only after the battle update returns.
            unsafe {
                self.timer.add(ctx, update, move |call| {
                    if call.phase() == Phase::After {
                        tick.run(runtime.as_ref());
                    }
                })?;
            }
            self.tick.installed.store(true, Ordering::Release);
        }
        match self.role {
            Role::Spawn if self.work()?.spawns.is_none() => {
                let spawns = Arc::new(Spawns::bind(rt.as_ref())?);
                let timing = Type::ValueType(rt.class("", "BATTLE_EVENT_TIMING")?);
                for name in [
                    "BattleUnitModel",
                    "BattleUnitModel_Enemy",
                    "BattleUnitModel_Abnormality",
                ] {
                    let add = rt.method(rt.class("", name)?, "OnAddUnit", &[timing], Type::Void)?;
                    let queue = spawns.clone();
                    let runtime = rt.clone();
                    // SAFETY: D 647747/652365/650922. Slot 0 is the unit. Slot 1 is timing.
                    unsafe {
                        self.adds.add(ctx, add, move |call| {
                            if call.phase() == Phase::After {
                                queue.stats.record(
                                    this(call).and_then(|u| queue.enqueue(runtime.as_ref(), u)),
                                );
                            }
                        })?;
                    }
                }
                let queue = spawns.clone();
                self.adds.events = Some(ctx.subscribe(move |event| {
                    if matches!(
                        event,
                        Event::BattleExited | Event::SceneChanged | Event::BattleEntered
                    ) {
                        queue.reset.store(true, Ordering::Release);
                    }
                }));
                self.work()?.spawns = Some(spawns);
            }
            Role::Sanity if self.work()?.sanity.is_none() => {
                let sanity = Arc::new(Sanity::bind(rt.as_ref())?);
                self.work()?.sanity = Some(sanity);
            }
            _ => {}
        }
        Ok(())
    }

    fn disable(&mut self, ctx: &mut FeatureContext<'_>, release_timer: bool) -> Result<()> {
        match self.role {
            Role::Spawn => self.work()?.spawns = None,
            Role::Sanity => self.work()?.sanity = None,
        }
        self.adds.remove(ctx)?;
        if release_timer && self.timer.installed() {
            self.timer.remove(ctx)?;
            self.tick.installed.store(false, Ordering::Release);
        }
        ctx.restore()
    }
}

impl Feature for Battle {
    fn id(&self) -> FeatureId {
        FeatureId::Mod(match self.role {
            Role::Spawn => ModId::M15,
            Role::Sanity => ModId::A12,
        })
    }

    fn configure(&mut self, ctx: &mut FeatureContext<'_>, options: &Options) -> Result<()> {
        let m = &options.mods;
        let (enabled, note) = match self.role {
            Role::Spawn => (m.kill_on_spawn, "敌方登场后延迟处理，脚本保护可能阻止即死"),
            Role::Sanity => (
                m.max_sanity,
                "持续补至我方各自理智上限，指定理智后也会再次补满",
            ),
        };
        ctx.out.receipt.value = Some(enabled.into());
        ctx.out.receipt.message = enabled.then(|| note.into());
        if !enabled {
            return self.disable(ctx, !m.kill_on_spawn && !m.max_sanity);
        }
        if let Err(e) = self.start(ctx) {
            self.stop(ctx)?;
            return Err(e);
        }
        Ok(())
    }

    fn feedback(&self, out: Output<'_>) {
        if let Ok(work) = self.work() {
            let stats = match self.role {
                Role::Spawn => work.spawns.as_ref().map(|s| &s.stats),
                Role::Sanity => work.sanity.as_ref().map(|s| &s.stats),
            };
            if let Some(stats) = stats {
                stats.report(out.receipt);
            }
        }
    }

    fn stop(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        self.disable(ctx, true)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{obj, Game};
    use super::*;

    #[test]
    fn sanity_uses_individual_cap_and_throttles_rescans() {
        let rt = Game::default();
        let sanity = Sanity::bind(&rt).unwrap();
        let now = Instant::now();
        sanity.tick(&rt, now).unwrap();
        assert_eq!(number(&rt, sanity.current, obj(10)), Ok(37));
        assert_eq!(sanity.stats.hits.load(Ordering::Relaxed), 1);
        invoke(&rt, sanity.change, obj(10), &[Value::I32(-10)]).unwrap();
        sanity.tick(&rt, now).unwrap();
        assert_eq!(number(&rt, sanity.current, obj(10)), Ok(-10));
        sanity.tick(&rt, now + REFILL).unwrap();
        assert_eq!(number(&rt, sanity.current, obj(10)), Ok(37));
        sanity.tick(&rt, now + REFILL * 2).unwrap();
        assert_eq!(sanity.stats.hits.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn delay_and_dedup_include_the_processing_window() {
        let mut q = Queue::default();
        let t = Instant::now();
        let s = Spawn {
            unit: object(9).unwrap(),
            id: 4,
        };
        q.push(s, t).unwrap();
        q.push(s, t + Duration::from_millis(100)).unwrap();
        assert!(q.pop(t + DELAY - Duration::from_millis(1)).is_none());
        assert!(q.pop(t + DELAY) == Some(s));
        q.push(s, t + DELAY).unwrap();
        assert!(q.pop(t + DELAY * 2).is_none());
        let other = Spawn {
            unit: object(10).unwrap(),
            id: 4,
        };
        q.push(other, t).unwrap();
        assert!(q.pop(t + DELAY) == Some(other));
    }
}
