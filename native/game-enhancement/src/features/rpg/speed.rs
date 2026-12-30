//! Rpg.cs SetSpeed/Tick. Before Process(float), reconcile only the current
//! player's debug multiplier. No global clock or scene polling.
use super::*;
use std::{
    num::NonZeroUsize,
    sync::{
        atomic::{AtomicI32, Ordering},
        Mutex,
    },
};

const NORMAL: i32 = 100;

fn multiplier(percent: i32) -> f32 {
    percent as f32 / 100.0
}

struct Binding {
    player: Class,
    speed: Field,
    set: Method,
}

impl Binding {
    fn read(&self, rt: &dyn Runtime, player: Object) -> Result<f32> {
        match rt.read(slot(self.speed, player))? {
            Value::F32(value) if value.is_finite() => Ok(value),
            _ => Err(Error::FieldType),
        }
    }

    fn write(&self, rt: &dyn Runtime, player: Object, percent: i32) -> Result<()> {
        let target = multiplier(percent);
        void(invoke(rt, self.set, player, &[Value::F32(target)])?)?;
        if self.read(rt, player)? != target {
            return Err(Error::StateConflict);
        }
        Ok(())
    }
}

#[derive(Default)]
struct Ledger {
    owner: Option<Object>,
    hits: u64,
    error: Option<Error>,
}

impl Ledger {
    fn reconcile(
        &mut self,
        rt: &dyn Runtime,
        binding: &Binding,
        player: Object,
        percent: i32,
    ) -> Result<()> {
        checked(rt, player, binding.player)?;
        let observed = binding.read(rt, player)?;
        if self.owner == Some(player) && observed == multiplier(percent) {
            return Ok(());
        }
        // A new manager replaces the disposed previous floor's manager.
        // Claim before invoking, even if the setter's readback then fails.
        self.owner = Some(player);
        binding.write(rt, player, percent)?;
        self.hits = self.hits.saturating_add(1);
        Ok(())
    }

    fn restore(&mut self, rt: &dyn Runtime, binding: &Binding) -> Result<()> {
        if let Some(owner) = self.owner {
            // Never invoke a stale receiver after ReleaseCurrentFloorManagers.
            if manager(rt, binding.player)? == Some(owner)
                && binding.read(rt, owner)? != multiplier(NORMAL)
            {
                binding.write(rt, owner, NORMAL)?;
            }
            self.owner = None;
        }
        Ok(())
    }
}

struct Active {
    binding: Binding,
    // Zero disarms the callback before uninstall. It is not a speed.
    requested: AtomicI32,
    ledger: Mutex<Ledger>,
}

impl Active {
    fn tick(&self, rt: &dyn Runtime, player: Result<Object>) -> Result<()> {
        let Ok(mut ledger) = self.ledger.try_lock() else {
            return Ok(()); // Process retries on the next frame.
        };
        let percent = self.requested.load(Ordering::Acquire);
        if percent == 0 {
            return Ok(());
        }
        let result = player.and_then(|p| ledger.reconcile(rt, &self.binding, p, percent));
        ledger.error = result.err();
        result
    }
}

#[derive(Default)]
pub(super) struct Speed {
    hook: Option<hooks::Subscription>,
    active: Option<Arc<Active>>,
}

impl Speed {
    fn install(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        let rt = ctx.runtime.clone();
        let player = class(rt.as_ref(), "RpgPlayerManager")?;
        let binding = Binding {
            player,
            speed: rt.field(player, "_debugSpeedMultiplier")?,
            set: rt.method(player, "SetDebugSpeedMultiplier", &[Type::F32], Type::Void)?,
        };
        let process = rt.method(player, "Process", &[Type::F32], Type::Void)?;
        let target = rt.target(process)?;
        let state = Arc::new(Active {
            binding,
            requested: AtomicI32::new(0),
            ledger: Mutex::default(),
        });
        let active = state.clone();
        // SAFETY: D 967219 instance void Process(float). Observe only this,
        // validate the handle with Runtime and leave arguments/result intact.
        self.hook = Some(unsafe {
            ctx.install(target, move |call| {
                if call.phase() == Phase::Before {
                    let player = call
                        .args()
                        .first()
                        .and_then(|&raw| NonZeroUsize::new(raw as usize))
                        .map(Object)
                        .ok_or(Error::InstanceType);
                    let _ = active.tick(rt.as_ref(), player);
                }
            })?
        });
        self.active = Some(state);
        Ok(())
    }

    fn enable(&mut self, ctx: &mut FeatureContext<'_>, percent: i32) -> Result<()> {
        if self.active.is_none() {
            self.install(ctx)?;
        }
        let active = self.active.as_ref().ok_or(Error::FeatureFailed)?;
        if self.hook.is_none() {
            return Err(Error::RestoreIncomplete);
        }
        let rt = ctx.runtime.as_ref();
        let current = manager(rt, active.binding.player)?;
        active.requested.store(percent, Ordering::Release);
        if let Some(player) = current {
            active.tick(rt, Ok(player))?;
        }
        ctx.out.receipt.value = Some(percent.into());
        ctx.out.receipt.message = Some(format!("RPG 探索移速 {percent}%，换层后自动重新应用"));
        Ok(())
    }
}

impl Feature for Speed {
    fn id(&self) -> FeatureId {
        FeatureId::Mod(ModId::M24)
    }

    fn configure(&mut self, ctx: &mut FeatureContext<'_>, options: &Options) -> Result<()> {
        let Some(percent) = setting(options.mods.rpg_move_speed, 10, 2000)? else {
            return self.stop(ctx);
        };
        if let Err(e) = self.enable(ctx, percent) {
            // No failed activation may continue applying a rejected target.
            self.stop(ctx)?;
            ctx.out.receipt.message = Some(format!("RPG 探索移速设置失败（{e}）"));
            return Err(e);
        }
        Ok(())
    }

    fn feedback(&self, out: Output<'_>) {
        let Some(active) = &self.active else { return };
        if let Ok(state) = active.ledger.try_lock() {
            out.receipt.hits = state.hits;
            if out.receipt.error.is_none() {
                if let Some(error) = state.error {
                    out.receipt.error = Some(error.to_string());
                    out.receipt.message = Some(format!("RPG 探索移速重设或回读失败（{error}）"));
                } else if state.owner.is_none() {
                    out.receipt.message = Some("等待 RPG 玩家管理器就绪后应用探索移速".into());
                }
            }
        }
    }

    fn stop(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        let Some(active) = &self.active else {
            return Ok(());
        };
        active.requested.store(0, Ordering::Release);
        if let Some(id) = self.hook {
            ctx.uninstall(id)?;
            self.hook = None;
        }
        // Successful removal drains callbacks. Keep the obligation on error.
        let mut ledger = active
            .ledger
            .try_lock()
            .map_err(|_| Error::RestoreIncomplete)?;
        ledger
            .restore(ctx.runtime.as_ref(), &active.binding)
            .inspect_err(|e| {
                ctx.out.receipt.message = Some(format!("RPG 探索移速恢复失败（{e}）"));
            })?;
        ctx.out.receipt.hits = ledger.hits;
        ctx.out.receipt.value = Some(NORMAL.into());
        ctx.out.receipt.message = Some("RPG 探索移速已恢复至 100%".into());
        drop(ledger);
        self.active = None;
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn percentage_and_default_restore() {
    for (percent, value) in [(10, 0.1), (NORMAL, 1.0), (125, 1.25), (2000, 20.0)] {
        assert_eq!(multiplier(percent), value);
    }
}
