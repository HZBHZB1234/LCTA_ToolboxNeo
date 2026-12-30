//! Command selection, delayed confirmation and the UI skin query.
//! See README.md for the dump/source cross-check and build assumptions.
mod game;
mod schedule;
mod skins;
mod target;
#[cfg(test)]
mod tests;

use super::{Feature, FeatureContext, Features, Output};
use crate::{
    events::{self, Event},
    hooks::{self, Phase},
    runtime::{
        CallMode, Class, Collection, Error, Field, Method, Object, Receiver, Result, Runtime, Slot,
        Type, Value,
    },
};
use game::{Operation, Stage, WinRate};
use neo_game_enhancement::{Action, FeatureId, ModId, Options, Receipt};
use schedule::State;
use std::{
    num::NonZeroUsize,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, MutexGuard,
    },
    time::{Duration, Instant},
};
use target::Targeting;

pub(super) fn register(features: &mut Features) -> Result<()> {
    let shared = Arc::<Shared>::default();
    for role in [Role::Battle, Role::Submit, Role::Target] {
        features.register(Control {
            role,
            shared: shared.clone(),
            hook: None,
            driver: None,
        })?;
    }
    features.register(Manual(shared))?;
    features.register(skins::Skins::default())
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    epoch: AtomicU64,
    // M18 is configured first, A31 last. No new tick can commit a
    // partially applied configuration (e.g. A29=0 before A30 has bound).
    active: std::sync::atomic::AtomicBool,
}

impl Shared {
    fn lock(&self) -> Result<MutexGuard<'_, State>> {
        let mut state = self.state.lock().map_err(|_| Error::FeatureFailed)?;
        state.sync(self.epoch.load(Ordering::Acquire));
        Ok(state)
    }

    // The lock spans a whole command including its managed calls. Nested
    // hooks (even on a different thread) must return immediately, not wait.
    fn callback(&self, work: impl FnOnce(&mut State)) {
        if let Ok(mut state) = self.state.try_lock() {
            state.sync(self.epoch.load(Ordering::Acquire));
            work(&mut state);
        }
    }
}

struct Manual(Arc<Shared>);

impl Feature for Manual {
    fn id(&self) -> FeatureId {
        FeatureId::Mod(ModId::A31)
    }

    fn configure(&mut self, _: &mut FeatureContext<'_>, _: &Options) -> Result<()> {
        self.0.active.store(true, Ordering::Release);
        Ok(())
    }

    fn stop(&mut self, _: &mut FeatureContext<'_>) -> Result<()> {
        // Reverse shutdown order: close the gate before removing A30.
        self.0.active.store(false, Ordering::Release);
        Ok(())
    }

    fn action(&mut self, ctx: &mut FeatureContext<'_>, action: &Action) -> Result<()> {
        *ctx.out.receipt = Receipt::default();
        if !matches!(action, Action::A31 {}) {
            return Err(Error::InvalidArgument);
        }
        self.0.lock()?.manual(ctx.runtime.as_ref(), ctx.out.receipt)
    }
}

#[derive(Clone, Copy)]
enum Role {
    Battle,
    Submit,
    Target,
}

struct Driver {
    tick: hooks::Subscription,
    scene: events::Subscription,
}

struct Control {
    role: Role,
    shared: Arc<Shared>,
    hook: Option<hooks::Subscription>,
    driver: Option<Driver>,
}

impl Control {
    // M18 and A29 share a single physical LateUpdate entry. The first
    // requester owns it until BOTH are off, including a direct option swap.
    fn drive(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        if self.shared.lock()?.driven {
            return Ok(());
        }
        let rt = ctx.runtime.clone();
        let stage = Stage::bind(rt.as_ref())?;
        let op = Operation::bind(rt.as_ref())?;
        let tick = rt.method(op.class, "LateUpdate", &[], Type::Void)?;
        let target = rt.target(tick)?;
        let shared = self.shared.clone();
        // SAFETY: D 1143953, instance void LateUpdate(). Only use the
        // current receiver after the original, never change arguments/result.
        let tick = unsafe {
            ctx.install(target, move |call| {
                if call.phase() == Phase::After && !call.skipped() {
                    if let Some(ui) = call
                        .args()
                        .first()
                        .and_then(|&v| NonZeroUsize::new(v as usize))
                    {
                        shared.callback(|s| {
                            if shared.active.load(Ordering::Acquire) {
                                s.tick(rt.as_ref(), &stage, &op, Object(ui), Instant::now())
                            }
                        });
                    }
                }
            })?
        };
        let shared = self.shared.clone();
        let scene = ctx.subscribe(move |event| {
            if matches!(
                event,
                Event::SceneChanged | Event::BattleEntered | Event::BattleExited
            ) {
                shared.epoch.fetch_add(1, Ordering::Release);
            }
        });
        self.driver = Some(Driver { tick, scene });
        self.shared.lock()?.driven = true;
        Ok(())
    }

    fn release_driver(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        if let Some(driver) = &self.driver {
            ctx.uninstall(driver.tick)?;
            ctx.unsubscribe(driver.scene);
            self.driver = None;
            self.shared.lock()?.driven = false;
        }
        Ok(())
    }

    fn battle(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        if self.hook.is_some() {
            return Ok(());
        }
        let rt = ctx.runtime;
        let sin = rt.class("", "SinManager")?;
        let select = WinRate::bind(rt.as_ref(), sin)?;
        let round = rt.method(sin, "OnRoundStart_Before", &[], Type::Void)?;
        let target = rt.target(round)?;
        self.drive(ctx)?;
        let shared = self.shared.clone();
        // SAFETY: D 212278, observe the completed round-start notification.
        self.hook = Some(unsafe {
            ctx.install(target, move |call| {
                if call.phase() == Phase::After && !call.skipped() {
                    shared.callback(State::round);
                }
            })?
        });
        self.shared.lock()?.win = Some(select);
        Ok(())
    }

    fn targeting(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        if self.hook.is_some() {
            return Ok(());
        }
        let rt = ctx.runtime.clone();
        let stage = Stage::bind(rt.as_ref())?;
        let targeting = Targeting::bind(rt.as_ref())?;
        let target = rt.target(stage.complete)?;
        let shared = self.shared.clone();
        // SAFETY: D 245824, observe native player confirmations. No change
        // to ABI or control flow. Our own submissions already hold the gate.
        self.hook = Some(unsafe {
            ctx.install(target, move |call| {
                if call.phase() == Phase::Before {
                    shared.callback(|s| {
                        if shared.active.load(Ordering::Acquire) {
                            s.player_confirmation(
                                rt.as_ref(),
                                &stage,
                                call.args().first().copied(),
                            );
                        }
                    });
                }
            })?
        });
        self.shared.lock()?.targets = Some(targeting);
        Ok(())
    }

    fn disable(&mut self, ctx: &mut FeatureContext<'_>, keep_driver: bool) -> Result<()> {
        {
            let mut state = self.shared.lock()?;
            match self.role {
                Role::Battle => state.cancel_win(),
                Role::Submit => state.set_delay(None),
                Role::Target => {
                    state.targets = None;
                    state.target.clear();
                }
            }
        }
        // Never hold the state lock while the patch gate drains callbacks.
        if let Some(hook) = self.hook {
            ctx.uninstall(hook)?;
            self.hook = None;
        }
        if !keep_driver {
            self.release_driver(ctx)?;
        }
        ctx.out.receipt.message = Some("已关闭".into());
        ctx.out.receipt.value = Some(false.into());
        ctx.restore()
    }
}

impl Feature for Control {
    fn id(&self) -> FeatureId {
        FeatureId::Mod(match self.role {
            Role::Battle => ModId::M18,
            Role::Submit => ModId::A29,
            Role::Target => ModId::A30,
        })
    }

    fn configure(&mut self, ctx: &mut FeatureContext<'_>, opts: &Options) -> Result<()> {
        if matches!(self.role, Role::Battle) {
            self.shared.active.store(false, Ordering::Release);
        }
        let mods = opts.mods;
        let submit = mods.auto_submit;
        let enabled = match self.role {
            Role::Battle => mods.auto_battle,
            Role::Submit => submit.enabled,
            Role::Target => mods.auto_target,
        };
        if !enabled {
            return self.disable(ctx, mods.auto_battle || submit.enabled);
        }
        let receipt = &mut ctx.out.receipt;
        receipt.value = None;
        receipt.message = Some("指挥功能绑定失败".into());
        let message = match self.role {
            Role::Battle => {
                self.battle(ctx)?;
                "等待回合开始，按胜率选择并提交".into()
            }
            Role::Submit => {
                if !(0..=5000).contains(&submit.value) {
                    ctx.out.receipt.message = Some("延迟须在 0 至 5000 毫秒之间".into());
                    return Err(Error::InvalidArgument);
                }
                self.drive(ctx)?;
                self.shared
                    .lock()?
                    .set_delay(Some(Duration::from_millis(submit.value as u64)));
                ctx.out.receipt.value = Some(submit.value.into());
                format!("指挥阶段延迟 {} 毫秒后自动提交", submit.value)
            }
            Role::Target => {
                self.targeting(ctx)?;
                "提交前指定首个存活敌人".into()
            }
        };
        ctx.out.receipt.message = Some(message);
        Ok(())
    }

    fn feedback(&self, out: Output<'_>) {
        if let Ok(state) = self.shared.state.try_lock() {
            let status = match self.role {
                Role::Battle => &state.battle,
                Role::Submit => &state.submit,
                Role::Target => &state.target,
            };
            status.report(out.receipt);
        }
    }

    fn stop(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        self.disable(ctx, false)
    }
}
