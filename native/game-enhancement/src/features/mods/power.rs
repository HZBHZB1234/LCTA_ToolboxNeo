use super::*;
use std::{
    cell::{Cell, RefCell},
    sync::atomic::AtomicI32,
};

thread_local! {
    // An explicit M10 is allowed to lower SP. Consume this exception only
    // once, for the matching synchronous call, not for its nested effects.
    static COMMAND: Cell<Option<(Object, i32)>> = const { Cell::new(None) };
    static CHECKS: RefCell<Vec<Option<(Object, i32)>>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn set_mp(rt: &dyn Runtime, change: Method, unit: Object, value: i32) -> Result<()> {
    struct Reset(Option<(Object, i32)>);
    impl Drop for Reset {
        fn drop(&mut self) {
            COMMAND.set(self.0);
        }
    }
    let _reset = Reset(COMMAND.replace(Some((unit, value))));
    integer(invoke(
        rt,
        change,
        Receiver::Instance(unit),
        &[Value::I32(value)],
    )?)?;
    Ok(())
}

fn protected_mp(current: i32, requested: i32) -> Option<i32> {
    (requested < current).then_some(current)
}

fn boosted(original: i32, add: i32) -> Option<i32> {
    let next = original.saturating_add(add);
    (next != original).then_some(next)
}

fn protect(
    rt: &dyn Runtime,
    units: Units,
    mp: Method,
    call: &mut Call<'_>,
) -> Result<Option<(Object, i32)>> {
    let &[unit, new_mp] = call.args() else {
        return Err(Error::AbiUnsupported);
    };
    let unit = object(unit)?;
    let requested = new_mp as i32;
    if COMMAND.get() == Some((unit, requested)) {
        COMMAND.set(None);
        return Ok(None);
    }
    if units.side(rt, unit)? == Side::Ally {
        let current = number(rt, mp, unit)?;
        if let Some(expected) = protected_mp(current, requested) {
            call.set_arg(1, expected as u64)?;
            return Ok(Some((unit, expected)));
        }
    }
    Ok(None)
}

fn sanity(rt: &dyn Runtime, units: Units, mp: Method, call: &mut Call<'_>) -> Result<bool> {
    match call.phase() {
        Phase::Before => {
            let pending = protect(rt, units, mp, call);
            CHECKS.with(|stack| stack.borrow_mut().push(pending.unwrap_or(None)));
            pending.map(|_| false)
        }
        Phase::After => {
            let check = CHECKS.with(|stack| stack.borrow_mut().pop().flatten());
            if let Some((unit, expected)) = check {
                if number(rt, mp, unit)? != expected {
                    return Err(Error::StateConflict);
                }
                return Ok(true);
            }
            Ok(false)
        }
    }
}

fn bonus(rt: &dyn Runtime, units: Units, add: i32, call: &mut Call<'_>) -> Result<bool> {
    if call.phase() != Phase::After || add == 0 {
        return Ok(false);
    }
    let raw = call.args().first().ok_or(Error::AbiUnsupported)?;
    if units.side(rt, object(*raw)?)? != Side::Ally {
        return Ok(false);
    }
    let old = call.result().ok_or(Error::AbiUnsupported)? as i32;
    let Some(new) = boosted(old, add) else {
        return Ok(false);
    };
    call.set_result(Some(new as u64))?;
    Ok(true)
}

#[derive(Clone, Copy)]
pub(super) enum Effect {
    Sanity,
    Clash,
    Coin,
}

impl Effect {
    pub(super) fn module(self) -> Power {
        Power {
            effect: self,
            hooks: Hooks::default(),
            amount: Arc::default(),
            stats: Arc::default(),
        }
    }
}

pub(super) struct Power {
    effect: Effect,
    hooks: Hooks,
    amount: Arc<AtomicI32>,
    stats: Arc<Stats>,
}

impl Power {
    fn install(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        let rt = ctx.runtime.as_ref();
        let units = Units::bind(rt)?;
        let class = units.class;
        let method = |name: &str, args: &[Type]| rt.method(class, name, args, Type::I32);
        let obj = |name| rt.class("", name).map(Type::Object);
        let methods = match self.effect {
            Effect::Sanity => {
                let target = rt.target(units.change_mp(rt)?)?;
                let mp = units.mp(rt)?;
                let rt = ctx.runtime.clone();
                let stats = self.stats.clone();
                // SAFETY: D 650110, int ChangeMp(int newMp). Substitute the
                // existing Int32 value only. Retain the original return value.
                return unsafe {
                    self.hooks.add(ctx, target, move |call| {
                        match sanity(rt.as_ref(), units, mp, call) {
                            Ok(true) => stats.hit(),
                            Ok(false) => {}
                            Err(e) => stats.fail(e),
                        }
                    })
                };
            }
            Effect::Clash => {
                let action = obj("BattleActionModel")?;
                let args = [action, Type::I32, action, Type::I32, Type::I32];
                [
                    method("GetParryingResultAdder", &args)?,
                    method("GetExpectedParryingResultAdder", &args[..4])?,
                ]
            }
            Effect::Coin => {
                let action = obj("BattleActionModel")?;
                let coin = obj("CoinModel")?;
                let roll = Type::ValueType(rt.class("", "COIN_ROLL_TYPE")?);
                [
                    method("GetCoinScaleAdder", &[action, action, coin])?,
                    method(
                        "GetExpectedCoinScaleAdder",
                        &[action, coin, roll, obj("SinActionModel")?],
                    )?,
                ]
            }
        };
        for method in methods {
            let rt = ctx.runtime.clone();
            let amount = self.amount.clone();
            let stats = self.stats.clone();
            // SAFETY: D 649045/48/60/63. Instance methods returning Int32.
            // Read only this and the original result, never skip passives.
            unsafe {
                self.hooks.add(ctx, rt.target(method)?, move |call| {
                    match bonus(rt.as_ref(), units, amount.load(Ordering::Relaxed), call) {
                        Ok(true) => stats.hit(),
                        Ok(false) => {}
                        Err(e) => stats.fail(e),
                    }
                })?;
            }
        }
        Ok(())
    }
}

impl Feature for Power {
    fn id(&self) -> FeatureId {
        FeatureId::Mod(match self.effect {
            Effect::Sanity => ModId::M09,
            Effect::Clash => ModId::M11,
            Effect::Coin => ModId::M12,
        })
    }

    fn configure(&mut self, ctx: &mut FeatureContext<'_>, options: &Options) -> Result<()> {
        self.stats.clear();
        let m = &options.mods;
        let amount = match self.effect {
            Effect::Sanity => m.protect_sp.then_some(1),
            Effect::Clash => setting(m.clash_bonus, -1000, 1000)?,
            Effect::Coin => setting(m.coin_bonus, -1000, 1000)?,
        };
        ctx.out.receipt.value = match self.effect {
            Effect::Sanity => Some(m.protect_sp.into()),
            _ => amount.map(Into::into),
        };
        let Some(amount) = amount else {
            return self.stop(ctx);
        };
        self.amount.store(amount, Ordering::Relaxed);
        if self.hooks.0.is_empty() {
            self.stats = Arc::default();
            if let Err(e) = self.install(ctx) {
                self.stop(ctx)?;
                return Err(e);
            }
        }
        Ok(())
    }

    fn feedback(&self, out: Output<'_>) {
        self.stats.report(out.receipt);
    }

    fn stop(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        self.hooks.remove(ctx)?;
        ctx.restore()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compare_absolute_sanity_including_negative_recovery() {
        assert_eq!(protected_mp(-40, -30), None);
        assert_eq!(protected_mp(-30, -30), None);
        assert_eq!(protected_mp(-30, -40), Some(-30));
        assert_eq!(protected_mp(45, 42), Some(45));
        assert_eq!(protected_mp(10, -10), Some(10));
    }

    #[test]
    fn adders_saturate_and_only_count_changes() {
        assert_eq!(boosted(-100, 1000), Some(900));
        assert_eq!(boosted(3, -1000), Some(-997));
        assert_eq!(boosted(i32::MAX - 2, 3), Some(i32::MAX));
        assert_eq!(boosted(i32::MIN + 1, -2), Some(i32::MIN));
        assert_eq!(boosted(i32::MIN, -1), None);
        assert_eq!(boosted(7, 0), None);
    }
}
