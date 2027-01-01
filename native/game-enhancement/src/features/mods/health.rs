use super::*;
use crate::runtime::Field;
use std::{cell::RefCell, sync::RwLock};

pub(super) fn register(features: &mut Features) -> Result<()> {
    let shared = Arc::<Shared>::default();
    for role in [Role::Dealt, Role::Taken, Role::Protect] {
        features.register(Health {
            role,
            shared: shared.clone(),
            damage: Hooks::default(),
            death: Hooks::default(),
        })?;
    }
    features.register(Layer)
}

struct Layer;

impl Feature for Layer {
    fn id(&self) -> FeatureId {
        FeatureId::Mod(ModId::M06)
    }

    fn configure(&mut self, ctx: &mut FeatureContext<'_>, options: &Options) -> Result<()> {
        let layer = options.mods.damage_layer;
        ctx.out.receipt.value = Some(u8::from(layer).into());
        ctx.out.receipt.message = Some(
            match layer {
                DamageLayer::Auto | DamageLayer::Health => "按生命值变化结算伤害",
                DamageLayer::Armor => "暂不支持护甲层，请选择自动或生命结算",
            }
            .into(),
        );
        if layer == DamageLayer::Armor {
            return Err(Error::FeatureFailed);
        }
        Ok(())
    }

    fn feedback(&self, out: Output<'_>) {
        // Features::run stores the runtime code even on rollback. This is
        // the only FeatureFailed produced by this module.
        if out.receipt.error.as_deref() == Some(Error::FeatureFailed.code()) {
            out.receipt.error = Some("damage_layer_unsupported".into());
        }
    }
}

#[derive(Clone, Copy)]
enum Role {
    Dealt,
    Taken,
    Protect,
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Rules {
    dealt: Option<i32>,
    taken: Option<i32>,
    protect: bool,
}

impl Rules {
    fn from_options(options: &Options) -> Result<Self> {
        let m = &options.mods;
        Ok(Self {
            dealt: setting(m.damage_dealt, 1, 100_000)?,
            taken: setting(m.damage_taken, 0, 100_000)?,
            protect: m.protect_hp,
        })
    }

    fn enabled(self, role: Role) -> bool {
        match role {
            Role::Dealt => self.dealt.is_some(),
            Role::Taken => self.taken.is_some(),
            Role::Protect => self.protect,
        }
    }

    fn scale(self, victim: Side, attacker: Side) -> Option<i32> {
        match (victim, attacker) {
            (Side::Enemy, Side::Ally) => self.dealt,
            (Side::Ally, Side::Enemy) => self.taken,
            _ => None,
        }
    }
}

// Build D DAMAGE_SOURCE_TYPE. Scripted EVENT/STAGE/SYSTEM/SYSTEM_ABILITY,
// FORCED, NONE and unknown future values must retain their own death logic.
fn ordinary(source: i32) -> bool {
    matches!(source, 0 | 1 | 2 | 3 | 5 | 11)
}

pub(super) const NO_KEYWORD: i32 = 2268;

fn direct(source: i32, keyword: i32) -> bool {
    matches!(source, 0 | 3) && keyword == NO_KEYWORD
}

#[derive(Debug, Eq, PartialEq)]
struct Plan {
    hp: i32,
    scaled: bool,
    saved: bool,
}

fn plan(hp: i32, requested: i32, pct: Option<i32>, protect: bool) -> Plan {
    let mut result = Plan {
        hp: requested,
        scaled: false,
        saved: false,
    };
    if hp <= 0 || requested >= hp {
        return result;
    }
    if let Some(pct) = pct {
        let loss = i64::from(hp) - i64::from(requested);
        let scaled = (loss * i64::from(pct) + 50) / 100;
        result.hp = (i64::from(hp) - scaled).clamp(0, i64::from(hp)) as i32;
        result.scaled = result.hp != requested;
    }
    if protect && result.hp <= 0 {
        result.hp = 1;
        result.saved = true;
    }
    result
}

thread_local! {
    // Both InstantDeath paths call ChangeHp and Die synchronously, sometimes
    // forwarding a combat source. Never try to infer that scope from killer==null.
    static INSTANT_UNITS: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

fn instant_phase(phase: Phase, unit: u64) {
    INSTANT_UNITS.with(|stack| match phase {
        Phase::Before => stack.borrow_mut().push(unit),
        Phase::After => {
            stack.borrow_mut().pop();
        }
    })
}

fn instant(unit: u64) -> bool {
    INSTANT_UNITS.with(|stack| stack.borrow().contains(&unit))
}

#[derive(Default)]
struct Shared {
    rules: RwLock<Option<Rules>>,
    dealt: Stats,
    taken: Stats,
    protect: Stats,
}

impl Shared {
    fn snapshot(&self) -> Option<Rules> {
        self.rules.try_read().ok().and_then(|guard| *guard)
    }

    fn stats(&self, role: Role) -> &Stats {
        match role {
            Role::Dealt => &self.dealt,
            Role::Taken => &self.taken,
            Role::Protect => &self.protect,
        }
    }

    fn fail(&self, rules: Rules, err: Error) {
        for role in [Role::Dealt, Role::Taken, Role::Protect] {
            if rules.enabled(role) {
                self.stats(role).fail(err);
            }
        }
    }
}

struct Damage {
    units: Units,
    hp: Method,
    action: Class,
    actor: Field,
}

impl Damage {
    fn attacker(&self, rt: &dyn Runtime, attacker: u64, action: u64) -> Result<Side> {
        if attacker == 0 {
            return Ok(Side::Other);
        }
        let attacker = object(attacker)?;
        if action != 0 {
            let action = object(action)?;
            if !rt.is_instance(action, self.action)? {
                return Err(Error::InstanceType);
            }
            let actor = rt.read(Slot {
                field: self.actor,
                on: Receiver::Instance(action),
            })?;
            if reference(actor)? != Some(attacker) {
                return Ok(Side::Other);
            }
        }
        self.units.side(rt, attacker)
    }

    fn before(
        &self,
        rt: &dyn Runtime,
        shared: &Shared,
        rules: Rules,
        call: &mut Call<'_>,
    ) -> Result<()> {
        let &[unit, requested, source, _, attacker, action, _, keyword, _, _, _] = call.args()
        else {
            return Err(Error::AbiUnsupported);
        };
        if instant(unit) || !ordinary(source as i32) {
            return Ok(());
        }
        let unit = object(unit)?;
        let victim = self.units.side(rt, unit)?;
        let protect = rules.protect && victim == Side::Ally;
        let multiplier = match victim {
            Side::Ally => rules.taken,
            Side::Enemy => rules.dealt,
            Side::Other => None,
        };
        let scale = multiplier.is_some() && direct(source as i32, keyword as i32);
        if !protect && !scale {
            return Ok(());
        }
        let hp = number(rt, self.hp, unit)?;
        if hp <= 0 || requested as i32 >= hp {
            return Ok(());
        }
        let stats = if victim == Side::Ally {
            &shared.taken
        } else {
            &shared.dealt
        };
        let pct = if scale {
            match self.attacker(rt, attacker, action) {
                Ok(side) => rules.scale(victim, side),
                Err(e) => {
                    // Invalid attribution disables scaling, not the ally floor.
                    stats.fail(e);
                    None
                }
            }
        } else {
            None
        };
        let change = plan(hp, requested as i32, pct, protect);
        if change.hp != requested as i32 {
            call.set_arg(1, change.hp as u64)?;
        }
        if change.scaled {
            stats.hit();
        }
        if change.saved {
            shared.protect.hit();
        }
        Ok(())
    }
}

// The first enabled module owns the physical entry until the last user leaves.
// Changing direction or enabling M07 never patches ChangeHp a second time.
// Only M07 owns Die, whose lifetime follows that switch independently.
struct Health {
    role: Role,
    shared: Arc<Shared>,
    damage: Hooks,
    death: Hooks,
}

impl Health {
    fn install_damage(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        let rt = ctx.runtime.clone();
        let units = Units::bind(rt.as_ref())?;
        let action = rt.class("", "BattleActionModel")?;
        let damage = Damage {
            units,
            hp: units.hp(rt.as_ref())?,
            action,
            actor: rt.field(action, "_model")?,
        };
        let target = rt.target(units.change_hp(rt.as_ref())?)?;
        for name in ["InstantDeath", "InstantDeathIgnoreImmortal"] {
            let method = rt.method_by_arity(units.class, name, 4, Some(Type::Void))?;
            // SAFETY: D 650200/650206, observation only on both phases.
            unsafe {
                self.damage.add(ctx, rt.target(method)?, |call| {
                    if let Some(&unit) = call.args().first() {
                        instant_phase(call.phase(), unit);
                    }
                })?
            };
        }
        let shared = self.shared.clone();
        // SAFETY: D 650011. Only replace the Int32 absolute HP in slot 1.
        // Getters do not call ChangeHp. No lock is held across managed calls.
        unsafe {
            self.damage.add(ctx, target, move |call| {
                if call.phase() != Phase::Before {
                    return;
                }
                if let Some(rules) = shared.snapshot() {
                    if let Err(e) = damage.before(rt.as_ref(), &shared, rules, call) {
                        shared.fail(rules, e);
                    }
                }
            })
        }
    }

    fn install_death(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        let rt = ctx.runtime.clone();
        let units = Units::bind(rt.as_ref())?;
        let die = rt.method_by_arity(units.class, "Die", 6, Some(Type::Void))?;
        let shared = self.shared.clone();
        // SAFETY: D 649666, instance void, no out parameters. Only skip
        // ordinary friendly death, never either InstantDeath path.
        unsafe {
            self.death.add(ctx, rt.target(die)?, move |call| {
                if call.phase() != Phase::Before || !shared.snapshot().is_some_and(|r| r.protect) {
                    return;
                }
                let &[unit, _, _, _, source, _, _] = call.args() else {
                    shared.protect.fail(Error::AbiUnsupported);
                    return;
                };
                if !instant(unit) && ordinary(source as i32) {
                    match object(unit).and_then(|o| units.side(rt.as_ref(), o)) {
                        Ok(Side::Ally) => match call.set_result(None) {
                            Ok(()) => shared.protect.hit(),
                            Err(e) => shared.protect.fail(e),
                        },
                        Err(e) => shared.protect.fail(e),
                        _ => {}
                    }
                }
            })
        }
    }

    fn release_damage(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        if !self.damage.0.is_empty() {
            *self
                .shared
                .rules
                .write()
                .map_err(|_| Error::FeatureFailed)? = None;
            self.damage.remove(ctx)?;
        }
        Ok(())
    }
}

impl Feature for Health {
    fn id(&self) -> FeatureId {
        FeatureId::Mod(match self.role {
            Role::Dealt => ModId::M04,
            Role::Taken => ModId::M05,
            Role::Protect => ModId::M07,
        })
    }

    fn configure(&mut self, ctx: &mut FeatureContext<'_>, options: &Options) -> Result<()> {
        self.shared.stats(self.role).clear();
        if options.mods.damage_layer == DamageLayer::Armor {
            return Ok(()); // M06 rejects before installing or updating any combat hook.
        }
        let rules = Rules::from_options(options)?;
        let enabled = rules.enabled(self.role);
        ctx.out.receipt.value = match self.role {
            Role::Dealt => rules.dealt.map(Into::into),
            Role::Taken => rules.taken.map(Into::into),
            Role::Protect => Some(rules.protect.into()),
        };
        ctx.out.receipt.message = (enabled
            && rules.protect
            && rules.taken.is_some()
            && !matches!(self.role, Role::Dealt))
        .then(|| "先缩放承伤，再保留至少 1 点生命".into());

        if matches!(self.role, Role::Protect) {
            if enabled && self.death.0.is_empty() {
                self.install_death(ctx)?;
            } else if !enabled {
                self.death.remove(ctx)?;
            }
        }
        if rules == Rules::default() {
            self.release_damage(ctx)?;
        } else {
            if enabled && self.shared.snapshot().is_none() {
                if let Err(e) = self.install_damage(ctx) {
                    self.stop(ctx)?;
                    return Err(e);
                }
            }
            if !self.damage.0.is_empty() && self.shared.snapshot() != Some(rules) {
                *self
                    .shared
                    .rules
                    .write()
                    .map_err(|_| Error::FeatureFailed)? = Some(rules);
            }
        }
        if !enabled {
            ctx.restore()?;
        }
        Ok(())
    }

    fn feedback(&self, out: Output<'_>) {
        self.shared.stats(self.role).report(out.receipt);
    }

    fn stop(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        let damage = self.release_damage(ctx);
        let death = self.death.remove(ctx);
        damage.and(death).and(ctx.restore())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_only_damage_then_preserves_one_hp() {
        assert_eq!(
            plan(10, 8, Some(200), true),
            Plan {
                hp: 6,
                scaled: true,
                saved: false
            }
        );
        assert_eq!(
            plan(10, 5, Some(200), true),
            Plan {
                hp: 1,
                scaled: true,
                saved: true
            }
        );
        assert_eq!(
            plan(10, 0, Some(0), true),
            Plan {
                hp: 10,
                scaled: true,
                saved: false
            }
        );
        assert_eq!(plan(10, 5, Some(50), false).hp, 7);
        assert_eq!(plan(10, 0, Some(1), false).hp, 10);
        assert_eq!(plan(1, 0, None, true).hp, 1);
        assert_eq!(plan(0, -4, None, true).hp, -4);
        assert_eq!(plan(10, 11, Some(200), true).hp, 11);
        assert_eq!(plan(i32::MAX, i32::MIN, Some(100_000), false).hp, 0);
        assert_eq!(plan(i32::MAX, i32::MIN, Some(100_000), true).hp, 1);
    }

    #[test]
    fn classification_and_layers() {
        let rules = Rules {
            dealt: Some(150),
            taken: Some(25),
            protect: true,
        };
        use Side::*;
        for victim in [Ally, Enemy, Other] {
            for attacker in [Ally, Enemy, Other] {
                assert_eq!(
                    rules.scale(victim, attacker),
                    match (victim, attacker) {
                        (Ally, Enemy) => Some(25),
                        (Enemy, Ally) => Some(150),
                        _ => None,
                    }
                );
            }
        }
        for source in [4, 6, 7, 8, 9, 10, -1, 12] {
            assert!(!ordinary(source));
            assert!(!direct(source, NO_KEYWORD));
        }
        assert!(!direct(1, NO_KEYWORD));
        assert!(!direct(2, NO_KEYWORD));
        assert!(!direct(3, 202));
        assert!(direct(0, NO_KEYWORD));
        assert!(direct(3, NO_KEYWORD));
        let mut options = Options::default();
        assert_eq!(Rules::from_options(&options), Ok(Rules::default()));
        options.mods.damage_dealt = NumberOption {
            enabled: true,
            value: 150,
        };
        options.mods.damage_taken = NumberOption {
            enabled: true,
            value: 25,
        };
        options.mods.protect_hp = true;
        for layer in [DamageLayer::Auto, DamageLayer::Health] {
            options.mods.damage_layer = layer;
            assert_eq!(Rules::from_options(&options), Ok(rules));
        }
    }

    #[test]
    fn instant_scope_nests_on_one_thread() {
        instant_phase(Phase::Before, 1);
        instant_phase(Phase::Before, 2);
        assert!(instant(1) && instant(2));
        instant_phase(Phase::After, 2);
        assert!(instant(1) && !instant(2));
        std::thread::spawn(|| assert!(!instant(1))).join().unwrap();
        instant_phase(Phase::After, 1);
        assert!(!instant(1));
    }
}
