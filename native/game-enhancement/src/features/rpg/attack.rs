use super::*;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};

fn boost(original: i32, bonus: i32) -> i32 {
    original.saturating_add(bonus)
}

#[derive(Default)]
struct Adjustment {
    value: AtomicI32,
    hits: AtomicU64,
    invalid_result: AtomicBool,
}

impl Adjustment {
    fn after(&self, call: &mut hooks::Call<'_>) {
        if call.phase() != Phase::After {
            return;
        }
        let bonus = self.value.load(Ordering::Relaxed);
        if bonus == 0 {
            return;
        }
        if let Some(raw) = call.result() {
            let result = boost(raw as i32, bonus);
            if call.set_result(Some(result as u32 as u64)).is_ok() {
                self.hits.fetch_add(1, Ordering::Relaxed);
                return;
            }
        }
        self.invalid_result.store(true, Ordering::Relaxed);
    }
}

#[derive(Clone, Copy)]
enum Channel {
    Resolve,
    Artifact,
}

impl Channel {
    fn install(
        self,
        ctx: &mut FeatureContext<'_>,
        state: Arc<Adjustment>,
    ) -> Result<hooks::Subscription> {
        let rt = ctx.runtime.as_ref();
        let method = match self {
            // D 948466. Runtime has no ByRef. Require the unique three-argument
            // int overload and a binding-certified target. Never touch context.
            Self::Resolve => rt.method_by_arity(
                class(rt, "RpgFieldAttackExecutor")?,
                "ResolveTargetAttackPower",
                3,
                Some(Type::I32),
            )?,
            Self::Artifact => rt.method(
                class(rt, "RpgArtifactEffectManager")?,
                "GetAdditionalAttackPowerAdd",
                &[],
                Type::I32,
            )?,
        };
        let target = rt.target(method)?;
        // SAFETY: both return Int32. Preserve every input slot (including
        // the readonly context pointer) and the entire original call.
        unsafe { ctx.install(target, move |call| state.after(call)) }
    }
}

#[derive(Default)]
pub(super) struct Bonus {
    hook: Option<hooks::Subscription>,
    fallback: Option<Error>,
    state: Arc<Adjustment>,
}

impl Feature for Bonus {
    fn id(&self) -> FeatureId {
        FeatureId::Mod(ModId::M21)
    }

    fn configure(&mut self, ctx: &mut FeatureContext<'_>, options: &Options) -> Result<()> {
        let Some(value) = setting(options.mods.rpg_attack_bonus, 0, 999_999)? else {
            return self.stop(ctx);
        };
        if self.hook.is_none() {
            // Rpg.cs 395-446, 522-560: the artifact bonus may feed the
            // resolver's snapshot. Installing both would add twice.
            self.fallback = None;
            self.state = Arc::default();
            let hook = match Channel::Resolve.install(ctx, self.state.clone()) {
                Ok(id) => id,
                Err(
                    e @ (Error::ClassNotFound
                    | Error::MethodNotFound
                    | Error::AbiUnsupported
                    | Error::StructuralUnavailable
                    | Error::Unsupported
                    | Error::HookFailed),
                ) => {
                    self.fallback = Some(e);
                    Channel::Artifact
                        .install(ctx, self.state.clone())
                        .inspect_err(|second| {
                            ctx.out.receipt.message = Some(format!(
                                "RPG 攻击结算入口不可用（{e}），附加攻击入口也不可用（{second}）"
                            ));
                        })?
                }
                Err(e) => return Err(e),
            };
            self.hook = Some(hook);
        }
        self.state.value.store(value, Ordering::Relaxed);
        ctx.out.receipt.value = Some(value.into());
        ctx.out.receipt.message = Some(match self.fallback {
            None => format!("RPG 攻击结算后加 {value}"),
            Some(e) => format!("RPG 攻击结算入口不可用（{e}），仅在附加攻击力上加 {value}"),
        });
        Ok(())
    }

    fn feedback(&self, out: Output<'_>) {
        out.receipt.hits = self.state.hits.load(Ordering::Relaxed);
        if self.state.invalid_result.load(Ordering::Relaxed) && out.receipt.error.is_none() {
            out.receipt.error = Some(Error::AbiUnsupported.to_string());
        }
    }

    fn stop(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        self.state.value.store(0, Ordering::Relaxed);
        if let Some(id) = self.hook {
            ctx.uninstall(id)?;
            self.hook = None;
            ctx.out.receipt.value = None;
            ctx.out.receipt.message = None;
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Override {
    applied: Option<i32>,
    definitions: BTreeSet<Object>,
}

impl Override {
    fn apply(&mut self, ctx: &mut FeatureContext<'_>, value: i32) -> Result<()> {
        let rt = ctx.runtime.as_ref();
        let data = class(rt, "RpgAttackTypeData")?;
        let power = rt.field(data, "attackPower")?;
        let definitions: BTreeSet<_> = managed::definitions(rt, "RpgAttackTypeData", data)?
            .into_iter()
            .collect();
        // Rpg.cs 1164-1186: identity, not attackId. Multiple floors or units
        // may share a definition. Check all types before claiming any slot.
        for &obj in &definitions {
            let current = integer(rt.read(slot(power, obj))?)?;
            if self.definitions.contains(&obj) && Some(current) != self.applied {
                return Err(Error::StateConflict);
            }
        }
        for &obj in &definitions {
            if self.applied == Some(value) && self.definitions.contains(&obj) {
                continue;
            }
            let slot = slot(power, obj);
            ctx.write(slot, Value::I32(value))?;
            if integer(rt.read(slot)?)? != value {
                return Err(Error::StateConflict);
            }
        }
        self.applied = Some(value);
        self.definitions = definitions;
        ctx.out.receipt.hits = self.definitions.len() as u64;
        ctx.out.receipt.value = Some(value.into());
        ctx.out.receipt.message = Some(format!(
            "RPG 已覆盖 {} 个攻击定义，使用同一定义的多个单位都会受影响，关闭时恢复原值",
            self.definitions.len()
        ));
        Ok(())
    }
}

impl Feature for Override {
    fn id(&self) -> FeatureId {
        FeatureId::Mod(ModId::M22)
    }

    fn configure(&mut self, ctx: &mut FeatureContext<'_>, options: &Options) -> Result<()> {
        let Some(value) = setting(options.mods.rpg_attack_override, 1, 99_999_999)? else {
            return self.stop(ctx);
        };
        if let Err(e) = self.apply(ctx, value) {
            // Also drain a partially completed first pass. Failed entries stay
            // in the owner's ledger for stop/rollback to retry.
            let restore = self.stop(ctx);
            ctx.out.receipt.message = Some(format!("RPG 共享攻击定义不可用或写入失败（{e}）"));
            return restore.and(Err(e));
        }
        Ok(())
    }

    fn stop(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        ctx.restore()?;
        *self = Self::default();
        ctx.out.receipt.value = None;
        ctx.out.receipt.message = None;
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn flat_bonus_preserves_sign_and_saturates() {
    assert_eq!(boost(-10, 3), -7);
    assert_eq!(boost(100, 0), 100);
    assert_eq!(boost(i32::MAX - 1, 999_999), i32::MAX);
}
