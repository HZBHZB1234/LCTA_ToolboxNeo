use super::*;

pub(super) fn register(features: &mut Features) -> Result<()> {
    let shared = Arc::<Shared>::default();
    for role in [Role::Once, Role::Lethal] {
        features.register(Damage {
            role,
            shared: shared.clone(),
            hooks: Hooks::default(),
        })?;
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Role {
    Once,
    Lethal,
}

#[derive(Default, Debug, PartialEq)]
enum Shot {
    #[default]
    Idle,
    Pending(i32),
    Hit(i32),
}

#[derive(Default)]
struct Rules {
    shot: Shot,
    lethal: bool,
    lethal_hits: u64,
    attempts: Vec<(Object, u8)>,
    guarded: bool,
}

impl Rules {
    fn active(&self) -> bool {
        self.lethal || matches!(self.shot, Shot::Pending(_))
    }

    fn arm(&mut self, value: i32) -> Result<()> {
        self.shot = Shot::Idle;
        if !(0..=999_999).contains(&value) {
            return Err(Error::InvalidArgument);
        }
        self.shot = Shot::Pending(value);
        Ok(())
    }

    fn reset_guard(&mut self) {
        self.attempts.clear();
        self.guarded = false;
    }

    // The check, successful argument rewrite and consumption are one transaction.
    // The writer only updates a native call slot. No managed calls under this lock.
    fn rewrite(
        &mut self,
        unit: Object,
        hp: i32,
        requested: i32,
        write: impl FnOnce(i32) -> Result<()>,
    ) -> Result<()> {
        if hp <= 0 || requested >= hp {
            return Ok(());
        }
        let once = matches!(self.shot, Shot::Pending(_));
        let next = match self.shot {
            Shot::Pending(n) => n.min(hp - 1),
            _ if self.lethal => 0,
            _ => return Ok(()),
        };
        // Trainer ScriptedKillGuard: avoid repeatedly killing a scripted survivor.
        // Only count lethal requests, never ordinary M13 reductions.
        if next == 0 {
            let entry = self.attempts.iter_mut().find(|(o, _)| *o == unit);
            if entry.as_ref().is_some_and(|(_, count)| *count >= 2) {
                self.guarded = true;
                return Ok(());
            }
            write(next)?;
            if let Some((_, count)) = entry {
                *count += 1;
            } else {
                if self.attempts.len() == 128 {
                    self.attempts.remove(0);
                }
                self.attempts.push((unit, 1));
            }
        } else {
            write(next)?;
        }
        if once {
            self.shot = Shot::Hit(next);
        } else {
            self.lethal_hits = self.lethal_hits.saturating_add(1);
        }
        Ok(())
    }
}

#[derive(Default)]
struct Shared {
    installed: AtomicBool,
    reset: AtomicBool,
    rules: Mutex<Rules>,
    once: Stats,
    lethal: Stats,
}

impl Shared {
    fn rules(&self) -> Result<std::sync::MutexGuard<'_, Rules>> {
        self.rules.lock().map_err(|_| Error::FeatureFailed)
    }

    fn fail(&self, error: Error) {
        if let Ok(rules) = self.rules.try_lock() {
            if matches!(rules.shot, Shot::Pending(_)) {
                self.once.record(Err(error));
            } else if rules.lethal {
                self.lethal.record(Err(error));
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Hit {
    units: Units,
    victim: Field,
    action: Class,
    actor: Field,
}

impl Hit {
    fn before(self, rt: &dyn Runtime, shared: &Shared, call: &mut Call<'_>) -> Result<()> {
        let &[stat, requested, source, _, attacker, action, _, _, _, _] = call.args() else {
            return Err(Error::AbiUnsupported);
        };
        if attacker == 0
            || !matches!(source as i32, 0 | 1 | 2 | 3 | 5 | 11)
            || !shared.rules.try_lock().is_ok_and(|r| r.active())
        {
            return Ok(());
        }
        let victim =
            reference(rt.read(slot(self.victim, object(stat)?))?)?.ok_or(Error::InstanceType)?;
        let attacker = object(attacker)?;
        if !self.units.matches(rt, victim, Side::Enemy)?
            || !self.units.matches(rt, attacker, Side::Ally)?
        {
            return Ok(());
        }
        if action != 0 {
            let action = object(action)?;
            if !rt.is_instance(action, self.action)?
                || reference(rt.read(slot(self.actor, action))?)? != Some(attacker)
            {
                return Ok(());
            }
        }
        let hp = number(rt, self.units.hp, victim)?;
        if let Ok(mut rules) = shared.rules.try_lock() {
            if shared.reset.swap(false, Ordering::AcqRel) {
                rules.reset_guard();
            }
            rules.rewrite(victim, hp, requested as i32, |value| {
                call.set_arg(1, value as u64)
            })?;
        }
        Ok(())
    }
}

// The first active owner installs the three concrete ChangeStat implementations.
// M04/M05/M07 own BattleUnitModel.ChangeHp one level above these methods.
struct Damage {
    role: Role,
    shared: Arc<Shared>,
    hooks: Hooks,
}

impl Damage {
    fn install(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        if self.shared.installed.load(Ordering::Acquire) {
            return Ok(());
        }
        let rt = ctx.runtime.as_ref();
        let action = rt.class("", "BattleActionModel")?;
        let hit = Hit {
            units: Units::bind(rt)?,
            victim: rt.field(rt.class("", "ActionForBattleUnitModel")?, "_targetModel")?,
            action,
            actor: rt.field(action, "_model")?,
        };
        let args = [
            Type::I32,
            Type::ValueType(rt.class("", "DAMAGE_SOURCE_TYPE")?),
            Type::ValueType(rt.class("", "BATTLE_EVENT_TIMING")?),
            Type::Object(hit.units.class),
            Type::Object(action),
            Type::Object(rt.class("", "CoinModel")?),
            Type::ValueType(rt.class("", "BUFF_UNIQUE_KEYWORD")?),
            Type::Bool,
            Type::Bool,
        ];
        for class in ["ChangeStatIncludeMp", "ChangeStatPart", "ChangeStatPlayer"] {
            let method = rt.method(rt.class("", class)?, "ChangeHp", &args, Type::I32)?;
            let runtime = ctx.runtime.clone();
            let shared = self.shared.clone();
            // SAFETY: D 643510/534/549, Before changes only Int32 newHp.
            unsafe {
                self.hooks.add(ctx, method, move |call| {
                    if call.phase() == Phase::Before {
                        if let Err(error) = hit.before(runtime.as_ref(), &shared, call) {
                            shared.fail(error);
                        }
                    }
                })?;
            }
        }
        let shared = self.shared.clone();
        self.hooks.events = Some(ctx.subscribe(move |event| {
            if matches!(
                event,
                Event::SceneChanged | Event::BattleExited | Event::BattleEntered
            ) {
                shared.reset.store(true, Ordering::Release);
            }
        }));
        self.shared.installed.store(true, Ordering::Release);
        Ok(())
    }

    fn release(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        if self.hooks.installed() {
            self.hooks.remove(ctx)?;
            self.shared.installed.store(false, Ordering::Release);
            self.shared.rules()?.reset_guard();
        }
        ctx.restore()
    }
}

impl Feature for Damage {
    fn id(&self) -> FeatureId {
        FeatureId::Mod(match self.role {
            Role::Once => ModId::M13,
            Role::Lethal => ModId::M14,
        })
    }

    fn configure(&mut self, ctx: &mut FeatureContext<'_>, options: &Options) -> Result<()> {
        self.shared.once.clear();
        self.shared.lethal.clear();
        let enabled = options.mods.lethal_damage;
        if matches!(self.role, Role::Lethal) {
            ctx.out.receipt.value = Some(enabled.into());
            ctx.out.receipt.message =
                enabled.then(|| "我方伤害将敌方目标生命改为 0，脚本锁血或复活可能保留生命".into());
            if enabled {
                if let Err(e) = self.install(ctx) {
                    self.release(ctx)?;
                    return Err(e);
                }
            }
            self.shared.rules()?.lethal = enabled;
        }
        // M13 precedes M14 in configure order. Use the incoming switch.
        if !enabled && !matches!(self.shared.rules()?.shot, Shot::Pending(_)) {
            self.release(ctx)?;
        }
        Ok(())
    }

    fn action(&mut self, ctx: &mut FeatureContext<'_>, action: &Action) -> Result<()> {
        *ctx.out.receipt = Receipt::default();
        let (Role::Once, &Action::M13 { value }) = (self.role, action) else {
            return Err(Error::InvalidArgument);
        };
        if !(0..=999_999).contains(&value) {
            self.shared.rules()?.shot = Shot::Idle;
            ctx.out.receipt.message = Some("目标剩余生命须在 0 至 999999 之间".into());
            return Err(Error::InvalidArgument);
        }
        if let Err(e) = self.install(ctx) {
            ctx.out.receipt.message = Some(format!("无法等待敌方受击（{e}）"));
            self.release(ctx)?;
            return Err(e);
        }
        *self
            .shared
            .once
            .error
            .lock()
            .map_err(|_| Error::FeatureFailed)? = None;
        self.shared.rules()?.arm(value)?;
        ctx.out.receipt.value = Some(value.into());
        ctx.out.receipt.message = Some(format!("等待下一次命中敌方，目标剩余生命 {value}"));
        Ok(())
    }

    fn feedback(&self, out: Output<'_>) {
        let Ok(rules) = self.shared.rules() else {
            return;
        };
        match self.role {
            Role::Once => {
                self.shared.once.report(out.receipt);
                if let Shot::Hit(n) = rules.shot {
                    out.receipt.hits = 1;
                    out.receipt.value = Some(n.into());
                    out.receipt.message =
                        Some(format!("已命中，目标剩余生命改为 {n}，最终结果由游戏结算"));
                } else if rules.guarded && matches!(rules.shot, Shot::Pending(0)) {
                    out.receipt.message = Some("已跳过疑似锁血单位，继续等待下一次命中".into());
                }
            }
            Role::Lethal => {
                self.shared.lethal.report(out.receipt);
                out.receipt.hits = rules.lethal_hits;
                if rules.lethal && rules.guarded {
                    out.receipt.message =
                        Some("同一单位两次致死后仍存活，已跳过疑似锁血或复活单位".into());
                }
            }
        }
    }

    fn stop(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        {
            let mut rules = self.shared.rules()?;
            match self.role {
                Role::Once => {
                    if matches!(rules.shot, Shot::Pending(_)) {
                        ctx.out.receipt.message = Some("已取消等待敌方受击".into());
                        ctx.out.receipt.value = None;
                    }
                    rules.shot = Shot::Idle;
                }
                Role::Lethal => rules.lethal = false,
            }
        }
        self.release(ctx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_overwrites_clamps_consumes_once_and_wins_over_lethal() {
        let mut rules = Rules {
            lethal: true,
            ..Default::default()
        };
        let unit = object(1).unwrap();
        rules.arm(4).unwrap();
        rules.arm(999_999).unwrap();
        rules.rewrite(unit, 20, 20, |_| panic!()).unwrap();
        rules.rewrite(unit, 0, -1, |_| panic!()).unwrap();
        assert_eq!(
            rules.rewrite(unit, 20, 5, |_| Err(Error::AbiUnsupported)),
            Err(Error::AbiUnsupported)
        );
        assert_eq!(rules.shot, Shot::Pending(999_999));
        rules
            .rewrite(unit, 20, 5, |n| {
                assert_eq!(n, 19);
                Ok(())
            })
            .unwrap();
        assert_eq!(rules.shot, Shot::Hit(19));
        assert_eq!(rules.lethal_hits, 0);
        for _ in 0..2 {
            rules
                .rewrite(unit, 19, 10, |n| {
                    assert_eq!(n, 0);
                    Ok(())
                })
                .unwrap();
        }
        rules.rewrite(unit, 19, 10, |_| panic!()).unwrap();
        assert!(rules.guarded);
        assert_eq!(rules.lethal_hits, 2);
        rules.reset_guard();
        rules.arm(0).unwrap();
        assert_eq!(rules.arm(-1), Err(Error::InvalidArgument));
        assert_eq!(rules.shot, Shot::Idle);
    }
}
