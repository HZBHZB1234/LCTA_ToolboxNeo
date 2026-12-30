//! LimbusUiUnlock/Plugin.cs: Dobby replaces (self, int id) -> bool.
//! Never invoke the original or change the inventory. The binding supplies
//! readiness and the patch gate, so no startup sleep or external DLL is needed.
use super::*;
use std::sync::atomic::AtomicBool;

#[derive(Default)]
pub(super) struct Skins {
    hook: Option<hooks::Subscription>,
    enabled: Arc<AtomicBool>,
    calls: Arc<AtomicU64>,
}

fn has_ui_skin(_id: i32) -> bool {
    true
}

impl Skins {
    fn start(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        if self.hook.is_none() {
            let rt = ctx.runtime;
            let class = rt.class("", "UserUISkinData")?;
            let method = rt.method(class, "HasUISkin", &[Type::I32], Type::Bool)?;
            let target = rt.target(method)?;
            let enabled = self.enabled.clone();
            let calls = self.calls.clone();
            // SAFETY: D 758299/758310, instance bool HasUISkin(int).
            // Before short-circuits with a canonical Boolean for every ID.
            self.hook = Some(unsafe {
                ctx.install(target, move |call| {
                    if call.phase() == Phase::Before && enabled.load(Ordering::Acquire) {
                        if let Some(&id) = call.args().get(1) {
                            if call
                                .set_result(Some(u64::from(has_ui_skin(id as i32))))
                                .is_ok()
                            {
                                calls.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                    }
                })?
            });
        }
        self.enabled.store(true, Ordering::Release);
        Ok(())
    }
}

impl Feature for Skins {
    fn id(&self) -> FeatureId {
        FeatureId::Mod(ModId::M25)
    }

    fn configure(&mut self, ctx: &mut FeatureContext<'_>, opts: &Options) -> Result<()> {
        if !opts.mods.unlock_skins {
            return self.stop(ctx);
        }
        let result = self.start(ctx);
        let receipt = &mut ctx.out.receipt;
        receipt.value = Some(result.is_ok().into());
        receipt.message = Some(match result {
            Ok(()) => "已启用全部界面皮肤".into(),
            Err(e) => format!("界面皮肤不可用，无法安装 UserUISkinData.HasUISkin（{e}）"),
        });
        result
    }

    fn feedback(&self, out: Output<'_>) {
        out.receipt.hits = self.calls.load(Ordering::Relaxed);
        // Rollback retains the failed code but reconfigures the previous
        // (disabled) option. Keep the unavailable reason visible as well.
        if matches!(
            out.receipt.error.as_deref(),
            Some("class_not_found" | "method_not_found")
        ) {
            out.receipt.message =
                Some("当前版本缺少 UserUISkinData.HasUISkin，界面皮肤解锁不可用".into());
        }
    }

    fn stop(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        self.enabled.store(false, Ordering::Release);
        if let Some(hook) = self.hook {
            ctx.uninstall(hook)?;
            self.hook = None;
        }
        ctx.out.receipt.value = Some(false.into());
        ctx.out.receipt.message = Some("界面皮肤解锁已关闭".into());
        ctx.restore()
    }
}

#[cfg(test)]
#[test]
fn all_ids_succeed_without_calling_the_original() {
    for id in [i32::MIN, -1, 0, 1, i32::MAX] {
        assert!(has_ui_skin(id));
    }
}
