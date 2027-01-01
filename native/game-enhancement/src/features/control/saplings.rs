use super::*;
use std::{cell::Cell, thread::ThreadId};

mod lists;
use lists::Lists;

struct Count {
    class: Class,
    from_int: Method,
    to_int: Method,
}

impl Count {
    fn bind(rt: &dyn Runtime) -> Result<Self> {
        let class = rt.class("CodeStage.AntiCheat.ObscuredTypes", "ObscuredInt")?;
        // D 2317450-70. Do not assume Trainer's old 4 x Int32 layout.
        for name in [
            "currentCryptoKey",
            "hiddenValue",
            "fakeValue",
            "fakeValueActive",
            "inited",
        ] {
            rt.field(class, name)?;
        }
        let ty = Type::ValueType(class);
        Ok(Self {
            class,
            from_int: rt.method(class, "op_Implicit", &[Type::I32], ty)?,
            to_int: rt.method(class, "op_Implicit", &[ty], Type::I32)?,
        })
    }

    fn decode(&self, rt: &dyn Runtime, value: &Value) -> Result<i32> {
        match value {
            Value::ValueType(c, bytes) if *c == self.class && bytes.len() == 16 => {
                integer(rt.call(
                    self.to_int,
                    Receiver::Static,
                    std::slice::from_ref(value),
                    CallMode::Invoke,
                )?)
            }
            _ => Err(Error::FieldType),
        }
    }

    fn encode(&self, rt: &dyn Runtime, n: i32) -> Result<Value> {
        let value = rt.call(
            self.from_int,
            Receiver::Static,
            &[Value::I32(n)],
            CallMode::Invoke,
        )?;
        if self.decode(rt, &value)? != n {
            return Err(Error::StateConflict);
        }
        Ok(value)
    }

    fn write(&self, ctx: &mut FeatureContext<'_>, slot: Slot, n: i32) -> Result<()> {
        let rt = ctx.runtime.as_ref();
        self.decode(rt, &rt.read(slot)?)?;
        let value = self.encode(rt, n)?;
        ctx.write(slot, value.clone())?;
        let actual = rt.read(slot)?;
        if !actual.same(&value) || self.decode(rt, &actual)? != n {
            return Err(Error::StateConflict);
        }
        Ok(())
    }
}

pub(super) struct SetCount;

impl SetCount {
    fn apply(ctx: &mut FeatureContext<'_>, n: i32) -> Result<()> {
        let rt = ctx.runtime.as_ref();
        let stage = rt.class("", "StageController")?;
        let manager = rt.class("", "DanteAbilityManager")?;
        let controller = singleton(rt, stage, rt.field(stage, "_instance")?)?;
        let get = rt.method(stage, "get_DanteAbilityManager", &[], Type::Object(manager))?;
        let obj = reference(invoke(rt, get, controller, &[])?)?.ok_or(Error::FeatureFailed)?;
        if !rt.is_instance(obj, manager)? {
            return Err(Error::InstanceType);
        }
        let remained = slot(rt.field(manager, "_sRemainedCount")?, obj);
        let count = Count::bind(rt)?;
        count.write(ctx, remained, n)
    }
}

impl Feature for SetCount {
    fn id(&self) -> FeatureId {
        FeatureId::Mod(ModId::M17)
    }
    fn configure(&mut self, _: &mut FeatureContext<'_>, _: &Options) -> Result<()> {
        Ok(())
    }

    fn action(&mut self, ctx: &mut FeatureContext<'_>, action: &Action) -> Result<()> {
        *ctx.out.receipt = Receipt::default();
        let &Action::M17 {
            value: value @ 0..=99,
        } = action
        else {
            ctx.out.receipt.message = Some("光之树苗次数须在 0 至 99 之间".into());
            return Err(Error::InvalidArgument);
        };
        if let Err(error) = Self::apply(ctx, value) {
            ctx.out.receipt.message = Some(if error == Error::FeatureFailed {
                "当前关卡或光之树苗管理器尚未就绪".into()
            } else {
                format!("光之树苗次数解析、写入或回读失败（{error}）")
            });
            return Err(error);
        }
        ctx.out.receipt.hits = 1;
        ctx.out.receipt.value = Some(value.into());
        ctx.out.receipt.message = Some(format!(
            "光之树苗底层次数已核对为 {value}，不消耗开启时界面固定显示 2"
        ));
        Ok(())
    }

    fn stop(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        ctx.restore()
    }
}

#[derive(Clone, Copy)]
enum Query {
    Remaining,
    Available,
}

impl Query {
    fn result(self) -> u64 {
        match self {
            Self::Remaining => 2,
            Self::Available => 1,
        }
    }
}

struct Cost {
    slot: Slot,
    original: Value,
    before: i32,
    delta: i32,
}

struct Activation {
    owner: ThreadId,
    manager: Object,
    costs: Vec<Cost>,
}

thread_local! {
    // A nested activation cannot finish its caller's snapshot.
    static DEPTH: Cell<usize> = const { Cell::new(0) };
}

struct Records {
    count: Count,
    manager: Class,
    model: Class,
    remaining: Field,
    bonus: Field,
    used: [Field; 2],
    lists: Lists,
    ledger: StateStore,
    temporary: StateStore,
    pending: Option<Activation>,
}

impl Records {
    fn bind(rt: &dyn Runtime, manager: Class, model: Class) -> Result<Self> {
        Ok(Self {
            count: Count::bind(rt)?,
            manager,
            model,
            remaining: rt.field(manager, "_sRemainedCount")?,
            bonus: rt.field(model, "_bRemainCount")?,
            used: [
                rt.field(model, "_sUsedCount")?,
                rt.field(model, "_bUsedCount")?,
            ],
            lists: Lists::bind(rt, manager)?,
            ledger: StateStore::default(),
            temporary: StateStore::default(),
            pending: None,
        })
    }

    fn begin(&mut self, rt: &Arc<dyn Runtime>, manager: Object) -> Result<()> {
        if self.pending.is_some() {
            return Err(Error::StateConflict);
        }
        self.temporary
            .restore(rt.as_ref(), FeatureId::Mod(ModId::M16))?;
        if !rt.is_instance(manager, self.manager)? {
            return Err(Error::InstanceType);
        }
        let models = self.lists.models(rt.as_ref(), manager)?;
        let len = rt.len(models)?;
        if len > 64 {
            return Err(Error::StateLimit);
        }
        let mut costs = Vec::with_capacity(1 + len * 3);
        let mut capture = |slot, delta| -> Result<()> {
            let original = rt.read(slot)?;
            let before = self.count.decode(rt.as_ref(), &original)?;
            costs.push(Cost {
                slot,
                original,
                before,
                delta,
            });
            Ok(())
        };
        capture(slot(self.remaining, manager), -1)?;
        for i in 0..len {
            let Some(model) = reference(rt.element(models, i)?)? else {
                continue;
            };
            if !rt.is_instance(model, self.model)? {
                return Err(Error::InstanceType);
            }
            capture(slot(self.bonus, model), -1)?;
            for field in self.used {
                capture(slot(field, model), 1)?;
            }
        }
        // Clear prior usage reversibly. Preserve the original model values for
        // disable and the exact M17 byte representation across each activation.
        with_ledger(rt, ModId::M16, &mut self.ledger, |ctx| {
            self.lists.clear(ctx, self.manager, manager)?;
            for cost in &mut costs {
                if cost.delta == 1 && cost.before != 0 {
                    self.count.write(ctx, cost.slot, 0)?;
                    cost.original = rt.read(cost.slot)?;
                    cost.before = 0;
                }
            }
            Ok(())
        })?;
        // ActivateDanteAbility can test the underlying balance directly, even
        // after GetRemainedCount returned 2. Lend a balance for this call only.
        let balance = costs.first_mut().ok_or(Error::StructuralUnavailable)?;
        if balance.before == 0 {
            with_ledger(rt, ModId::M16, &mut self.temporary, |ctx| {
                self.count.write(ctx, balance.slot, 2)
            })?;
            balance.original = rt.read(balance.slot)?;
            balance.before = 2;
        }
        self.pending = Some(Activation {
            owner: std::thread::current().id(),
            manager,
            costs,
        });
        Ok(())
    }

    fn finish(&mut self, rt: &Arc<dyn Runtime>, manager: Object) -> Result<()> {
        let Some(active) = &self.pending else {
            return Ok(());
        };
        if active.owner != std::thread::current().id() || active.manager != manager {
            return Err(Error::StateConflict);
        }
        let active = self.pending.take().ok_or(Error::StateConflict)?;
        let mut result = Ok(());
        for cost in active.costs {
            let refund = || -> Result<()> {
                let now = rt.read(cost.slot)?;
                if now.same(&cost.original) {
                    return Ok(());
                }
                let after = self.count.decode(rt.as_ref(), &now)?;
                if cost.before.checked_add(cost.delta) != Some(after) {
                    return Err(Error::StateConflict);
                }
                // Undo only the just-observed game cost. Do not take permanent
                // ownership of the M17 field or manufacture a new encoded value.
                if !rt.compare_exchange(cost.slot, &now, &cost.original)?
                    || !rt.read(cost.slot)?.same(&cost.original)
                {
                    return Err(Error::StateConflict);
                }
                Ok(())
            };
            result = result.and(refund());
        }
        let restored = self
            .temporary
            .restore(rt.as_ref(), FeatureId::Mod(ModId::M16));
        result
            .and(restored)
            .and(with_ledger(rt, ModId::M16, &mut self.ledger, |ctx| {
                self.lists.clear(ctx, self.manager, manager)
            }))
    }

    fn restore(&mut self, rt: &dyn Runtime) -> Result<()> {
        let lists = self.lists.restore(rt);
        let owner = FeatureId::Mod(ModId::M16);
        lists
            .and(self.temporary.restore(rt, owner))
            .and(self.ledger.restore(rt, owner))
    }
}

#[derive(Default)]
pub(super) struct Preserve {
    hooks: Hooks,
    records: Option<Arc<Mutex<Records>>>,
    stats: Arc<Stats>,
}

impl Preserve {
    fn install(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        let rt = ctx.runtime.clone();
        let manager = rt.class("", "DanteAbilityManager")?;
        let model = rt.class("", "DanteAbilityModel")?;
        let remain = rt.method(manager, "GetRemainedCount", &[Type::Bool], Type::I32)?;
        let can = rt.method(manager, "CanUseAbility", &[], Type::Bool)?;
        let model_can = rt.method(model, "CanUseAbility", &[], Type::Bool)?;
        let activate = rt.method(
            manager,
            "ActivateDanteAbility",
            &[Type::ValueType(rt.class("", "SEPIRA")?), Type::I32],
            Type::Void,
        )?;
        let records = Arc::new(Mutex::new(Records::bind(rt.as_ref(), manager, model)?));
        self.records = Some(records.clone());
        self.stats = Arc::default();
        for (method, query) in [
            (remain, Query::Remaining),
            (can, Query::Available),
            (model_can, Query::Available),
        ] {
            let stats = self.stats.clone();
            // SAFETY: D 128342/363/463. Only replace valid scalar results.
            unsafe {
                self.hooks.add(ctx, method, move |call| {
                    if call.phase() == Phase::After {
                        stats.record(call.set_result(Some(query.result())).map(|_| true));
                    }
                })?;
            }
        }
        let stats = self.stats.clone();
        // SAFETY: D 128369. Observe the activation without touching out parameters
        // of the private UseCount. Never hold the mutex over the original call.
        unsafe {
            self.hooks.add(ctx, activate, move |call| {
                let outer = match call.phase() {
                    Phase::Before => DEPTH.replace(DEPTH.get().saturating_add(1)) == 0,
                    Phase::After => DEPTH.replace(DEPTH.get().saturating_sub(1)) == 1,
                };
                if !outer {
                    return;
                }
                stats.record(this(call).and_then(|manager| {
                    let mut state = records.try_lock().map_err(|_| Error::StateConflict)?;
                    match call.phase() {
                        Phase::Before => state.begin(&rt, manager)?,
                        Phase::After => state.finish(&rt, manager)?,
                    }
                    Ok(false)
                }));
            })
        }
    }
}

impl Feature for Preserve {
    fn id(&self) -> FeatureId {
        FeatureId::Mod(ModId::M16)
    }

    fn configure(&mut self, ctx: &mut FeatureContext<'_>, options: &Options) -> Result<()> {
        self.stats.clear();
        let enabled = options.mods.preserve_saplings;
        ctx.out.receipt.value = Some(enabled.into());
        ctx.out.receipt.message =
            enabled.then(|| "可用次数固定显示 2，发动后退回消耗并清理使用记录".into());
        if !enabled {
            return self.stop(ctx);
        }
        if !self.hooks.installed() {
            if let Err(error) = self.install(ctx) {
                self.stop(ctx)?;
                return Err(error);
            }
        }
        Ok(())
    }

    fn feedback(&self, out: Output<'_>) {
        if self.records.is_some() {
            self.stats.report(out.receipt);
        }
    }

    fn stop(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        self.hooks.remove(ctx)?;
        if let Some(records) = &self.records {
            records
                .lock()
                .map_err(|_| Error::RestoreIncomplete)?
                .restore(ctx.runtime.as_ref())?;
        }
        self.records = None;
        ctx.restore()
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{count, instance, obj, Game};
    use super::*;

    #[test]
    fn managed_list_fallback_restores_both_references() {
        let mut game = Game::default();
        game.generic = false;
        let rt: Arc<dyn Runtime> = Arc::new(game);
        let manager = rt.class("", "DanteAbilityManager").unwrap();
        let model = rt.class("", "DanteAbilityModel").unwrap();
        let mut records = Records::bind(rt.as_ref(), manager, model).unwrap();
        records.begin(&rt, obj(2)).unwrap();
        records.finish(&rt, obj(2)).unwrap();
        assert_eq!(rt.read(instance(6, 2)), Ok(Value::Object(Some(obj(32)))));
        assert_eq!(rt.read(instance(7, 2)), Ok(Value::Object(Some(obj(33)))));
        records.restore(rt.as_ref()).unwrap();
        assert_eq!(rt.read(instance(6, 2)), Ok(Value::Object(Some(obj(30)))));
        assert_eq!(rt.read(instance(7, 2)), Ok(Value::Object(Some(obj(31)))));
    }

    #[test]
    fn activation_refunds_consumption_and_restores_earlier_usage() {
        let rt: Arc<dyn Runtime> = Arc::new(Game::default());
        let manager = rt.class("", "DanteAbilityManager").unwrap();
        let model = rt.class("", "DanteAbilityModel").unwrap();
        let mut records = Records::bind(rt.as_ref(), manager, model).unwrap();
        let remaining = instance(2, 2);
        let used = instance(9, 23);
        let bonus = instance(8, 23);
        let spent_bonus = instance(10, 23);
        let change = |slot, before, after| {
            assert_eq!(
                rt.compare_exchange(slot, &count(before), &count(after)),
                Ok(true)
            );
        };
        records.begin(&rt, obj(2)).unwrap();
        assert_eq!(records.begin(&rt, obj(2)), Err(Error::StateConflict));
        assert_eq!(records.finish(&rt, obj(3)), Err(Error::StateConflict));
        change(remaining, 6, 5);
        change(used, 0, 1);
        records.finish(&rt, obj(2)).unwrap();
        assert_eq!(rt.read(remaining), Ok(count(6)));
        assert_eq!(rt.read(used), Ok(count(0)));
        change(remaining, 6, 0);
        records.begin(&rt, obj(2)).unwrap();
        assert_eq!(rt.read(remaining), Ok(count(2)));
        change(bonus, 2, 1);
        change(spent_bonus, 0, 1);
        records.finish(&rt, obj(2)).unwrap();
        assert_eq!(rt.read(remaining), Ok(count(0)));
        assert_eq!(rt.read(bonus), Ok(count(2)));
        assert_eq!(rt.read(spent_bonus), Ok(count(0)));
        records.restore(rt.as_ref()).unwrap();
        assert_eq!(rt.read(used), Ok(count(3)));
        assert_eq!(rt.read(instance(7, 2)), Ok(Value::Object(Some(obj(31)))));
    }

    #[test]
    fn fixed_remaining_and_availability() {
        assert_eq!(Query::Remaining.result(), 2);
        assert_eq!(Query::Available.result(), 1);
    }
}
