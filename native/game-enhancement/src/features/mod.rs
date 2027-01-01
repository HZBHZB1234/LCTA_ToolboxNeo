//! Feature lifecycle runs serially on the control thread. Only lightweight,
//! thread-safe event and hook callbacks may run concurrently.
mod command;
mod control;
mod enhance;
mod mods;
mod rpg;
pub mod security;
#[cfg(test)]
pub(crate) mod tests;
mod units;

use crate::{
    events::{Event, EventBus, Subscription},
    hooks::{self, Call, HookRegistry, Target},
    runtime::{Error, Result, Runtime, Slot, Value},
    state::StateStore,
};
use neo_game_enhancement::{
    Action, FeatureId, Feedback, FieldError, Options, Receipt, SecurityReadback, TargetInfo,
};
use std::{collections::BTreeMap, sync::Arc, time::Duration};

pub trait Feature: Send {
    fn id(&self) -> FeatureId;
    fn configure(&mut self, ctx: &mut FeatureContext<'_>, options: &Options) -> Result<()>;
    fn action(&mut self, _ctx: &mut FeatureContext<'_>, _action: &Action) -> Result<()> {
        Err(Error::Unsupported)
    }
    fn stop(&mut self, _ctx: &mut FeatureContext<'_>) -> Result<()> {
        Ok(())
    }
    fn feedback(&self, _out: Output<'_>) {}
}

pub struct Output<'a> {
    pub receipt: &'a mut Receipt,
    pub targets: &'a mut TargetInfo,
    pub security: &'a mut SecurityReadback,
}

pub struct FeatureContext<'a> {
    id: FeatureId,
    pub runtime: &'a Arc<dyn Runtime>,
    pub out: Output<'a>,
    hooks: &'a mut HookRegistry,
    state: &'a mut StateStore,
    events: &'a EventBus,
}

impl FeatureContext<'_> {
    pub fn id(&self) -> FeatureId {
        self.id
    }
    pub fn write(&mut self, slot: Slot, value: Value) -> Result<()> {
        self.state
            .write(self.runtime.as_ref(), self.id, slot, value)
    }
    pub fn restore(&mut self) -> Result<()> {
        self.state.restore(self.runtime.as_ref(), self.id)
    }
    pub fn subscribe(&self, listener: impl Fn(Event) + Send + Sync + 'static) -> Subscription {
        self.events.subscribe(self.id, listener)
    }
    pub fn unsubscribe(&self, id: Subscription) {
        self.events.unsubscribe(id);
    }
    pub fn emit(&self, event: Event) {
        self.events.emit(event);
    }
    pub fn emitter(&self) -> impl Fn(Event) + Send + Sync + 'static {
        let bus = self.events.clone();
        move |event| bus.emit(event)
    }
    /// # Safety
    /// The callback must satisfy [HookRegistry::install]'s foreign ABI contract.
    pub unsafe fn install(
        &mut self,
        target: Target,
        callback: impl Fn(&mut Call<'_>) + Send + Sync + 'static,
    ) -> Result<hooks::Subscription> {
        // SAFETY: forwarded unchanged to the registry under the same contract.
        unsafe { self.hooks.install(self.id, target, callback) }
    }
    pub fn uninstall(&mut self, id: hooks::Subscription) -> Result<()> {
        self.hooks.uninstall(self.id, id)
    }
}

struct Entry {
    module: Box<dyn Feature>,
    live: bool,
}

pub struct Features {
    entries: BTreeMap<FeatureId, Entry>,
    runtime: Arc<dyn Runtime>,
    hooks: HookRegistry,
    state: StateStore,
    events: EventBus,
    output: Feedback,
    target_probe: bool,
}

fn output(feedback: &mut Feedback, id: FeatureId) -> Output<'_> {
    Output {
        receipt: feedback.receipts.entry(id).or_default(),
        targets: &mut feedback.targets,
        security: &mut feedback.security,
    }
}

impl Features {
    pub fn initialize(runtime: Arc<dyn Runtime>, timeout: Duration) -> Result<Self> {
        let start = std::time::Instant::now();
        runtime.wait_ready(timeout)?;
        if start.elapsed() >= timeout {
            return Err(Error::InitTimeout);
        }
        Ok(Self {
            entries: BTreeMap::new(),
            runtime,
            hooks: HookRegistry::default(),
            state: StateStore::default(),
            events: EventBus::default(),
            output: Feedback::default(),
            target_probe: false,
        })
    }

    pub fn track_targets(&mut self) {
        self.target_probe = true;
    }

    pub fn register(&mut self, module: impl Feature + 'static) -> Result<()> {
        let id = module.id();
        if self.entries.contains_key(&id) {
            return Err(Error::DuplicateFeature);
        }
        self.entries.insert(
            id,
            Entry {
                module: Box::new(module),
                live: false,
            },
        );
        Ok(())
    }

    pub fn events(&self) -> &EventBus {
        &self.events
    }

    pub fn feedback(&self) -> Feedback {
        let mut feedback = self.output.clone();
        for (&id, entry) in &self.entries {
            if entry.live {
                entry.module.feedback(output(&mut feedback, id));
            }
        }
        if self.target_probe {
            if let Ok((allies, enemies)) = units::target_counts(self.runtime.as_ref()) {
                feedback.targets.allies = allies;
                feedback.targets.enemies = enemies;
            }
        }
        feedback
    }

    /// Compare shared wire keys instead of maintaining a duplicate options table.
    pub(crate) fn validate(
        &self,
        old: &Options,
        next: &Options,
        actions: &[Action],
    ) -> Vec<FieldError> {
        let previous = serde_json::to_value(old).expect("Options are JSON");
        let next = serde_json::to_value(next).expect("Options are JSON");
        let mut errors = Vec::new();
        for group in ["display", "mods", "security"] {
            for (key, value) in next[group].as_object().expect("option group") {
                if previous[group][key] != *value {
                    let id = serde_json::from_value::<FeatureId>(key.clone().into());
                    if !id.is_ok_and(|id| self.entries.contains_key(&id)) {
                        errors.push(FieldError {
                            field: format!("{group}.{key}"),
                            message: "该功能尚未注册".into(),
                        });
                    }
                }
            }
        }
        for (i, action) in actions.iter().enumerate() {
            if !self
                .entries
                .contains_key(&FeatureId::Mod(action.receipt_id()))
            {
                errors.push(FieldError {
                    field: format!("actions[{i}]"),
                    message: "该动作尚未注册".into(),
                });
            }
        }
        errors
    }

    fn run(
        &mut self,
        id: FeatureId,
        op: impl FnOnce(&mut dyn Feature, &mut FeatureContext<'_>) -> Result<()>,
    ) -> Result<()> {
        let entry = self.entries.get_mut(&id).ok_or(Error::Unsupported)?;
        entry.live = true;
        let mut ctx = FeatureContext {
            id,
            runtime: &self.runtime,
            out: output(&mut self.output, id),
            hooks: &mut self.hooks,
            state: &mut self.state,
            events: &self.events,
        };
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            op(entry.module.as_mut(), &mut ctx)
        }))
        .unwrap_or(Err(Error::FeatureFailed));
        if let Err(error) = result {
            ctx.out.receipt.error = Some(error.to_string());
        }
        result
    }

    pub fn configure(&mut self, options: &Options) -> Result<()> {
        let mut order = self.entries.keys().copied().collect::<Vec<_>>();
        enhance::order_zoom(&mut order, &options.display);
        for id in order {
            self.run(id, |module, ctx| {
                ctx.out.receipt.error = None;
                module.configure(ctx, options)
            })?;
        }
        Ok(())
    }

    /// Configure every feature independently. A missing class, changed method
    /// signature or unsupported hook only fails that feature; later features
    /// still get their chance and the caller receives per-feature errors in
    /// the normal feedback snapshot.
    pub fn configure_tolerant(&mut self, options: &Options) {
        let mut order = self.entries.keys().copied().collect::<Vec<_>>();
        enhance::order_zoom(&mut order, &options.display);
        for id in order {
            let _ = self.run(id, |module, ctx| {
                ctx.out.receipt.error = None;
                module.configure(ctx, options)
            });
        }
    }

    /// Restore the previous configuration, keeping the failed attempt visible
    /// to the subscriber until the next configure.
    pub(crate) fn rollback(&mut self, options: &Options) -> Result<()> {
        let errors: Vec<_> = self
            .output
            .receipts
            .iter()
            .filter_map(|(&id, receipt)| receipt.error.clone().map(|err| (id, err)))
            .collect();
        self.stop()?;
        self.configure(options)?;
        for (id, error) in errors {
            output(&mut self.output, id).receipt.error = Some(error);
        }
        Ok(())
    }

    pub fn action(&mut self, action: &Action) -> Result<()> {
        self.run(FeatureId::Mod(action.receipt_id()), |module, ctx| {
            module.action(ctx, action)
        })
    }

    pub fn stop(&mut self) -> Result<()> {
        let mut result = Ok(());
        for id in self.entries.keys().rev().copied().collect::<Vec<_>>() {
            if !self.entries[&id].live {
                continue;
            }
            self.events.remove_owner(id);
            let stopped = self.run(id, |module, ctx| {
                module.feedback(Output {
                    receipt: ctx.out.receipt,
                    targets: ctx.out.targets,
                    security: ctx.out.security,
                });
                module.stop(ctx)
            });
            self.events.remove_owner(id);
            let hooks = self.hooks.restore(id);
            let fields = self.state.restore(self.runtime.as_ref(), id);
            if stopped.and(hooks).and(fields).is_err() {
                output(&mut self.output, id).receipt.error =
                    Some(Error::RestoreIncomplete.to_string());
                result = Err(Error::RestoreIncomplete);
            } else {
                self.entries.get_mut(&id).unwrap().live = false;
                let receipt = output(&mut self.output, id).receipt;
                if receipt.error.as_deref() == Some(Error::RestoreIncomplete.code()) {
                    receipt.error = None;
                }
            }
        }
        result
    }
}

impl Drop for Features {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

/// Production registration point. No feature subscribes until initialize succeeds.
pub fn register(features: &mut Features) -> Result<()> {
    security::register(features)?;
    enhance::register(features)?;
    mods::register(features)?;
    control::register(features)?;
    units::register(features)?;
    rpg::register(features)?;
    command::register(features)
}
