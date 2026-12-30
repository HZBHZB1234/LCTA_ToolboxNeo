//! X01 (input statistics synthesis) and X02 (six outbound sanitisation
//! domains).
//!
//! ## Registration
//! Seven [`Feature`]s are registered, one per shared [`SecurityId`]. They
//! share one per-`Features` [`Session`] (hit counters, error latches, X01
//! window engine and the battle-report slot) and each owns only the hooks it
//! installed through `FeatureContext::install`, so framework rollback and
//! `stop()` can restore them.
//!
//! ## X01 - CommonLib.dll exports
//! Hooks nine of the twelve exports (`RawInput_GetMouseReal/GetMouseSynthetic/
//! GetKeyReal/GetKeySynthetic`, both `*SyntheticRatio` getters,
//! `IsInterceptionDetected`, `Reset`, `Start`).
//! * `off`: not hooked (all restored).
//! * `auto`: real count getters pass through; synthetic counts, ratios and the
//!   interception bit return 0.
//! * `manual`: real count getters still pass through (their actual results
//!   are observed in the After phase); synthetic counts come from a single
//!   monotonic window snapshot derived from `X01Mode::Manual`
//!   (`counts=[mouseReal, mouseSynthetic, keyReal, keySynthetic]`,
//!   `window_ms`, `jitter_ms`; the two real entries only feed the readback
//!   snapshot and the ratio fallback). Ratios are `synthetic/(real+synthetic)`
//!   computed from the observed real count (fallback configured real base)
//!   and the current synthetic value; interception is 0; `Reset`/`Start`
//!   restart the window and let the original run. `IsProton`, `IsRunning`
//!   and `Stop` are not hooked (they pass through untouched; disabling the
//!   option restores every hooked entry).
//! * Validation: each count <= 1e9, `window_ms` in 1..=60000,
//!   `jitter_ms` <= window_ms/2 (0..50%); invalid configurations fail
//!   `configure` with `invalid_argument` and a readable message.
//! * `SecurityReadback`: manual -> `counts=Some(snapshot)`, `window_ms=Some`,
//!   `jitter_ms=Some`; auto -> `counts=Some([0;4])`, window/jitter `None`;
//!   off -> all `None`.
//!
//! ## X02 - hook points and field mapping
//! | Domain | Hook | Fields written back |
//! |---|---|---|
//! | X02-in | `Server.MirrorDungeonInputAnalytics..ctor(InputDetector)` (After) | duration, mouseReal, mouseSynthetic, mouseSyntheticRatio, keyReal, keySynthetic, keySyntheticRatio, platform |
//! | X02-battle | `Server.ReqPacket_SubAccountLog..ctor(uuid, log, platform)` (Before, args[2]) | BattleLogSet JSON rewritten via `new_string`; errors keep the original log; latest report kept in session |
//! | X02-settle | `ReqPacket_ExitMirrorDungeonMapNode..ctor` (17), `ReqPacket_UpdateMirrorDungeonMapNode..ctor` (5), `ReqPacket_UpdateMirrorDungeonUnits..ctor` (2) (After) | currentnode, choiceEventData, dungeonunitlist, noderesult, battlePassParameters, abnormalityLogs, egoSkillStockList, updatedEgoGifts, statistics, usedDanteAbilityCount, danteAbilityUsageLogs, clearTurn, missionConditionContexts, inputAnalytics |
//! | X02-stage | `ReqPacket_ExitStageBattle..ctor` (1), `ReqPacket_ExitStoryDungeonMapNode..ctor` (16), `ReqPacket_ExitRailwayDungeonNode..ctor` (14) (After) | turn/clearTurn, statistics/damageStatistics, battlePassParameters, abnormalityLogs, missionConditionContexts, unitInfo/unitStatusList, egoSkillStockList, danteAbilityUsageLogs |
//! | X02-rpg | `HttpChapter10RPGUpdateSaveDataCommand..ctor(packet)` (After, sanitises args[1]; current-build class is renamed, see bridge fallback) | items[].count/enabled, player[].mp (keeps int.MinValue), egoStocks[].count/attributeType, fieldDrops[].count, npcKills[].killed |
//! | X02-other | `MirrorDungeonInputAnalytics..ctor` (After, platform only when X02-in is off) and `Security.SpeedHackHandler.SendReportIfNotReported()` (Before) | analytics.platform -> windows/proton; report `scene` normalised, report still sent, audit counter incremented |
//!
//! Packet field writes are transient per request object and are not recorded
//! in `StateStore` (the objects are discarded after upload; there is nothing
//! to restore). Hook installations are owned by the feature through
//! `FeatureContext::install` and are removed on disable/stop/framework
//! rollback.
//!
//! Known runtime limits: `RpgSaveInjector.SendAsync` returns a 16-byte
//! `UniTask<bool>` (hidden return pointer) and cannot be targeted by
//! `hooks::Target`; the common upload-command constructor that receives the
//! same packet is hooked instead. `Runtime` has no primitive list-element
//! write API, so a sanitizer that would have to change `List<int>`/`int[]`
//! elements reports `list_element_write_unsupported` in the receipt.

mod bridge;
mod domains;
#[cfg(test)]
mod tests;
mod x01;

use self::bridge::Bridge;
use self::domains::Role;
use super::{Feature, FeatureContext, Features, Output};
use crate::hooks::Subscription;
use crate::runtime::{Error, Result, Type};
use neo_game_enhancement::{
    BattleReport, FeatureId, Options, Receipt, SecurityId, SecurityOptions, SecurityReadback,
    X01Mode,
};
use serde_json::json;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const DOMAIN_COUNT: usize = 7;
const REPORT_TTL_MS: u64 = 30 * 60 * 1000;

struct DomainStats {
    hits: AtomicU64,
    changed: AtomicU64,
    errors: AtomicU64,
    error: Mutex<Option<String>>,
}

impl DomainStats {
    fn new() -> Self {
        Self {
            hits: AtomicU64::new(0),
            changed: AtomicU64::new(0),
            errors: AtomicU64::new(0),
            error: Mutex::new(None),
        }
    }

    fn clear(&self) {
        self.hits.store(0, Ordering::Relaxed);
        self.changed.store(0, Ordering::Relaxed);
        self.errors.store(0, Ordering::Relaxed);
        *lock(&self.error) = None;
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn slot(id: SecurityId) -> usize {
    SecurityId::ALL
        .iter()
        .position(|candidate| *candidate == id)
        .unwrap_or(0)
}

struct StoredReport {
    report: BattleReport,
    uuid: Option<String>,
    at_ms: u64,
}

impl StoredReport {
    fn uuid_known(&self) -> bool {
        self.uuid.as_deref().is_some_and(|uuid| !uuid.is_empty())
    }
}

/// Per-`Features` shared state. Callbacks only take short locks here; no
/// callback calls another feature's callback or acquires a second session lock
/// while holding one.
pub(crate) struct Session {
    started: Instant,
    pub(crate) x01: Mutex<x01::Engine>,
    stats: [DomainStats; DOMAIN_COUNT],
    x02_in: AtomicBool,
    x02_battle: AtomicBool,
    x02_settle: AtomicBool,
    x02_stage: AtomicBool,
    x02_rpg: AtomicBool,
    x02_other: AtomicBool,
    analytics_installed: AtomicBool,
    report: Mutex<Option<StoredReport>>,
    report_seq: AtomicU64,
    speed_reports: AtomicU64,
}

fn session_seed() -> u64 {
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos() as u64)
        .unwrap_or(0);
    let stack = &time as *const u64 as usize as u64;
    let mixed = time
        ^ (u64::from(std::process::id()) << 32)
        ^ stack.rotate_left(17);
    if mixed == 0 {
        0x9E37_79B9_7F4A_7C15
    } else {
        mixed
    }
}

impl Session {
    fn new() -> Self {
        let seed = session_seed();
        Self {
            started: Instant::now(),
            x01: Mutex::new(x01::Engine::new(seed)),
            stats: std::array::from_fn(|_| DomainStats::new()),
            x02_in: AtomicBool::new(false),
            x02_battle: AtomicBool::new(false),
            x02_settle: AtomicBool::new(false),
            x02_stage: AtomicBool::new(false),
            x02_rpg: AtomicBool::new(false),
            x02_other: AtomicBool::new(false),
            analytics_installed: AtomicBool::new(false),
            report: Mutex::new(None),
            report_seq: AtomicU64::new(0),
            speed_reports: AtomicU64::new(0),
        }
    }

    pub(crate) fn now_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    pub(crate) fn set_flags(&self, security: &SecurityOptions) {
        self.x02_in.store(security.x02_in, Ordering::Release);
        self.x02_battle
            .store(security.x02_battle, Ordering::Release);
        self.x02_settle
            .store(security.x02_settle, Ordering::Release);
        self.x02_stage.store(security.x02_stage, Ordering::Release);
        self.x02_rpg.store(security.x02_rpg, Ordering::Release);
        self.x02_other
            .store(security.x02_other, Ordering::Release);
    }

    pub(crate) fn flag(&self, id: SecurityId) -> bool {
        match id {
            SecurityId::X02In => self.x02_in.load(Ordering::Acquire),
            SecurityId::X02Battle => self.x02_battle.load(Ordering::Acquire),
            SecurityId::X02Settle => self.x02_settle.load(Ordering::Acquire),
            SecurityId::X02Stage => self.x02_stage.load(Ordering::Acquire),
            SecurityId::X02Rpg => self.x02_rpg.load(Ordering::Acquire),
            SecurityId::X02Other => self.x02_other.load(Ordering::Acquire),
            SecurityId::X01 => false,
        }
    }

    pub(crate) fn hit(&self, id: SecurityId) {
        self.stats[slot(id)].hits.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn hits(&self, id: SecurityId) -> u64 {
        self.stats[slot(id)].hits.load(Ordering::Relaxed)
    }

    pub(crate) fn add_changed(&self, id: SecurityId, count: u64) {
        if count > 0 {
            self.stats[slot(id)]
                .changed
                .fetch_add(count, Ordering::Relaxed);
        }
    }

    pub(crate) fn changed(&self, id: SecurityId) -> u64 {
        self.stats[slot(id)].changed.load(Ordering::Relaxed)
    }

    pub(crate) fn record_error(&self, id: SecurityId, code: &str) {
        let stats = &self.stats[slot(id)];
        stats.errors.fetch_add(1, Ordering::Relaxed);
        let mut latch = lock(&stats.error);
        if latch.is_none() {
            *latch = Some(code.to_owned());
        }
    }

    pub(crate) fn first_error(&self, id: SecurityId) -> Option<String> {
        lock(&self.stats[slot(id)].error).clone()
    }

    fn error_count(&self, id: SecurityId) -> u64 {
        self.stats[slot(id)].errors.load(Ordering::Relaxed)
    }

    pub(crate) fn reset_domain(&self, id: SecurityId) {
        self.stats[slot(id)].clear();
    }

    pub(crate) fn analytics_installed(&self) -> bool {
        self.analytics_installed.load(Ordering::Acquire)
    }

    pub(crate) fn set_analytics_installed(&self, installed: bool) {
        self.analytics_installed.store(installed, Ordering::Release);
    }

    pub(crate) fn store_report(&self, report: BattleReport, uuid: Option<String>) {
        self.report_seq.fetch_add(1, Ordering::AcqRel);
        *lock(&self.report) = Some(StoredReport {
            report,
            uuid,
            at_ms: self.now_ms(),
        });
    }

    pub(crate) fn latest_report(&self) -> Option<BattleReport> {
        let guard = lock(&self.report);
        guard.as_ref().and_then(|stored| {
            if self.now_ms().saturating_sub(stored.at_ms) <= REPORT_TTL_MS {
                Some(stored.report.clone())
            } else {
                None
            }
        })
    }

    pub(crate) fn clear_report(&self) {
        *lock(&self.report) = None;
    }

    fn report_summary(&self) -> (u64, bool, bool) {
        let guard = lock(&self.report);
        match guard.as_ref() {
            Some(stored) => (
                self.report_seq.load(Ordering::Relaxed),
                stored.uuid_known(),
                self.now_ms().saturating_sub(stored.at_ms) <= REPORT_TTL_MS,
            ),
            None => (self.report_seq.load(Ordering::Relaxed), false, false),
        }
    }

    pub(crate) fn hit_speed_report(&self) {
        self.speed_reports.fetch_add(1, Ordering::Relaxed);
    }

    fn speed_reports(&self) -> u64 {
        self.speed_reports.load(Ordering::Relaxed)
    }

    fn set_speed_reports(&self, value: u64) {
        self.speed_reports.store(value, Ordering::Relaxed);
    }
}

pub fn register(features: &mut Features) -> Result<()> {
    let session = Arc::new(Session::new());
    for &id in SecurityId::ALL {
        features.register(SecurityFeature {
            id,
            session: session.clone(),
            enabled: false,
            x01_mode: None,
            analytics_hook: None,
            hooks: Vec::new(),
        })?;
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum MethodKind {
    Ctor(usize),
}

struct Plan {
    class_key: &'static str,
    method: MethodKind,
    role: Role,
}

struct SecurityFeature {
    id: SecurityId,
    session: Arc<Session>,
    /// Option enabled (for X01/X02In the hook may outlive the option when it
    /// is shared with X02-other).
    enabled: bool,
    x01_mode: Option<X01Mode>,
    analytics_hook: Option<Subscription>,
    hooks: Vec<Subscription>,
}

impl SecurityFeature {
    fn clear_receipt(ctx: &mut FeatureContext<'_>) {
        *ctx.out.receipt = Receipt::default();
    }

    /// Uninstall hooks owned by this feature. Returns the first restore error
    /// after attempting every hook.
    fn uninstall_all(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        let mut first_error = None;
        if let Some(subscription) = self.analytics_hook.take() {
            if let Err(error) = ctx.uninstall(subscription) {
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
            self.session.set_analytics_installed(false);
        }
        for subscription in self.hooks.drain(..).rev() {
            if let Err(error) = ctx.uninstall(subscription) {
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    /// Uninstall only the non-shared hooks (the SpeedHack audit hook).
    fn uninstall_speed(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        let mut first_error = None;
        for subscription in self.hooks.drain(..).rev() {
            if let Err(error) = ctx.uninstall(subscription) {
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    fn configure(&mut self, ctx: &mut FeatureContext<'_>, options: &Options) -> Result<()> {
        let security = options.security;
        self.session.set_flags(&security);
        match self.id {
            SecurityId::X01 => self.configure_x01(ctx, security.x01),
            SecurityId::X02In => self.configure_in(ctx, security.x02_in, security.x02_other),
            SecurityId::X02Battle => self.configure_group(
                ctx,
                security.x02_battle,
                SecurityId::X02Battle,
                &[],
                &[Plan {
                    class_key: bridge::SUB_ACCOUNT_LOG,
                    method: MethodKind::Ctor(3),
                    role: Role::BattleLog,
                }],
                "已挂钩 ReqPacket_SubAccountLog（战报净化后照常上传）",
            ),
            SecurityId::X02Settle => self.configure_group(
                ctx,
                security.x02_settle,
                SecurityId::X02Settle,
                &[
                    bridge::EXIT_MIRROR,
                    bridge::UPDATE_MIRROR_NODE,
                    bridge::UPDATE_MIRROR_UNITS,
                ],
                &[
                    Plan {
                        class_key: bridge::EXIT_MIRROR,
                        method: MethodKind::Ctor(17),
                        role: Role::SettleMirror,
                    },
                    Plan {
                        class_key: bridge::UPDATE_MIRROR_NODE,
                        method: MethodKind::Ctor(5),
                        role: Role::SettleNode,
                    },
                    Plan {
                        class_key: bridge::UPDATE_MIRROR_UNITS,
                        method: MethodKind::Ctor(2),
                        role: Role::SettleUnits,
                    },
                ],
                "已挂钩 3 个镜牢结算挂点",
            ),
            SecurityId::X02Stage => self.configure_group(
                ctx,
                security.x02_stage,
                SecurityId::X02Stage,
                &[bridge::EXIT_STAGE, bridge::EXIT_STORY, bridge::EXIT_RAILWAY],
                &[
                    Plan {
                        class_key: bridge::EXIT_STAGE,
                        method: MethodKind::Ctor(1),
                        role: Role::StageBattle,
                    },
                    Plan {
                        class_key: bridge::EXIT_STORY,
                        method: MethodKind::Ctor(16),
                        role: Role::StageStory,
                    },
                    Plan {
                        class_key: bridge::EXIT_RAILWAY,
                        method: MethodKind::Ctor(14),
                        role: Role::StageRailway,
                    },
                ],
                "已挂钩 3 个关卡/剧情/铁道结算挂点",
            ),
            SecurityId::X02Rpg => self.configure_group(
                ctx,
                security.x02_rpg,
                SecurityId::X02Rpg,
                &[bridge::RPG_PACKET],
                &[Plan {
                    class_key: bridge::RPG_COMMAND,
                    method: MethodKind::Ctor(1),
                    role: Role::RpgUpdate,
                }],
                "已挂钩 RPG 存档上传命令（args[1] 数据包行净化）",
            ),
            SecurityId::X02Other => {
                self.configure_other(ctx, security.x02_other, security.x02_in)
            }
        }
    }

    fn configure_x01(&mut self, ctx: &mut FeatureContext<'_>, mode: X01Mode) -> Result<()> {
        if mode == X01Mode::Off {
            let result = self.uninstall_all(ctx);
            lock(&self.session.x01).set_off();
            self.session.reset_domain(SecurityId::X01);
            self.enabled = false;
            self.x01_mode = None;
            Self::clear_receipt(ctx);
            ctx.out.receipt.message = Some("已停用".into());
            return result;
        }
        if !self.hooks.is_empty() && self.x01_mode == Some(mode) {
            return Ok(());
        }
        if let Err(reason) = x01::Engine::validate(&mode) {
            ctx.out.receipt.message = Some(reason.to_owned());
            return Err(Error::InvalidArgument);
        }
        if self.hooks.is_empty() {
            match ctx.runtime.build() {
                Ok(build) => {
                    if !build.capabilities.hooks {
                        ctx.out.receipt.message = Some("当前绑定不支持钩子".into());
                        return Err(Error::Unsupported);
                    }
                }
                Err(error) => {
                    ctx.out.receipt.message = Some("运行时未就绪".into());
                    return Err(error);
                }
            }
        }
        let now = self.session.now_ms();
        if let Err(reason) = lock(&self.session.x01).apply(&mode, now) {
            ctx.out.receipt.message = Some(reason.to_owned());
            return Err(Error::InvalidArgument);
        }
        if self.hooks.is_empty() {
            match x01::install(ctx, &self.session) {
                Ok(installed) => {
                    self.hooks = installed;
                    self.enabled = true;
                    self.x01_mode = Some(mode);
                    self.session.reset_domain(SecurityId::X01);
                    ctx.out.receipt.message = Some("已挂钩 9 个 CommonLib 导出".into());
                    ctx.out.receipt.value = Some(json!({
                        "exports": self.hooks.len(),
                        "mode": mode_name(&mode),
                    }));
                    Ok(())
                }
                Err(error) => {
                    lock(&self.session.x01).set_off();
                    self.enabled = false;
                    self.x01_mode = None;
                    Err(error)
                }
            }
        } else {
            self.enabled = true;
            self.x01_mode = Some(mode);
            ctx.out.receipt.message = Some("已更新 X01 配置".into());
            ctx.out.receipt.value = Some(json!({ "mode": mode_name(&mode) }));
            Ok(())
        }
    }

    /// Shared analytics hook is owned by X02-in whenever either X02-in or
    /// X02-other needs it; this keeps ownership stable across option
    /// transitions.
    fn try_install_analytics(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        let runtime = ctx.runtime.clone();
        let bridge = Arc::new(Bridge::build(runtime.clone(), &[bridge::ANALYTICS])?);
        let class = bridge::resolve_class(&runtime, bridge::ANALYTICS)?;
        let method = runtime.method_by_arity(class, ".ctor", 1, Some(Type::Void))?;
        let target = runtime.target(method)?;
        let callback = domains::callback(
            Role::Analytics,
            self.session.clone(),
            runtime,
            bridge,
        );
        // SAFETY: target was produced by `Runtime::target`, which certified the
        // exact physical signature, entry lifetime and patch gate.
        let subscription = unsafe { ctx.install(target, callback) }?;
        self.analytics_hook = Some(subscription);
        self.session.set_analytics_installed(true);
        Ok(())
    }

    fn configure_in(
        &mut self,
        ctx: &mut FeatureContext<'_>,
        input_on: bool,
        other_on: bool,
    ) -> Result<()> {
        if !input_on && !other_on {
            let result = self.uninstall_all(ctx);
            self.session.reset_domain(SecurityId::X02In);
            self.enabled = false;
            Self::clear_receipt(ctx);
            ctx.out.receipt.message = Some("已停用".into());
            return result;
        }
        if self.analytics_hook.is_none() && !self.session.analytics_installed() {
            if let Err(error) = self.try_install_analytics(ctx) {
                if input_on {
                    ctx.out.receipt.message = Some(format!("挂钩失败: {}", error.code()));
                    return Err(error);
                }
                // X02-other is enabled: let its own configure retry and report
                // the failure on the X02-other receipt.
                ctx.out.receipt.message =
                    Some(format!("辅助挂钩失败（转交 X02-other）: {}", error.code()));
            }
        }
        if input_on {
            let was = self.enabled;
            self.enabled = true;
            if !was {
                self.session.reset_domain(SecurityId::X02In);
            }
            ctx.out.receipt.message =
                Some("已挂钩 MirrorDungeonInputAnalytics（8 字段净化）".into());
            ctx.out.receipt.value = Some(json!({
                "hooked": self.analytics_hook.is_some() || self.session.analytics_installed(),
            }));
        } else {
            self.enabled = false;
            self.session.reset_domain(SecurityId::X02In);
            Self::clear_receipt(ctx);
            ctx.out.receipt.message = Some("未启用（挂钩由 X02-other 共用）".into());
        }
        Ok(())
    }

    fn configure_other(
        &mut self,
        ctx: &mut FeatureContext<'_>,
        other_on: bool,
        input_on: bool,
    ) -> Result<()> {
        if !other_on {
            // Normally the shared analytics hook is owned by X02-in. If a
            // previous install fallback left it owned by X02-other, keep it
            // alive while X02-in still needs it; otherwise release everything.
            let result = if input_on && self.analytics_hook.is_some() {
                self.uninstall_speed(ctx)
            } else {
                self.uninstall_all(ctx)
            };
            self.session.reset_domain(SecurityId::X02Other);
            self.session.set_speed_reports(0);
            self.enabled = false;
            Self::clear_receipt(ctx);
            ctx.out.receipt.message = Some("已停用".into());
            return result;
        }
        if self.analytics_hook.is_none() && !self.session.analytics_installed() {
            if let Err(error) = self.try_install_analytics(ctx) {
                ctx.out.receipt.message = Some(format!("挂钩失败: {}", error.code()));
                return Err(error);
            }
        }
        if self.hooks.is_empty() {
            let result = (|| -> Result<()> {
                let runtime = ctx.runtime.clone();
                let bridge = Arc::new(Bridge::build(runtime.clone(), &[bridge::SPEED_HACK])?);
                let class = bridge::resolve_class(&runtime, bridge::SPEED_HACK)?;
                let method =
                    runtime.method(class, "SendReportIfNotReported", &[], Type::Void)?;
                let target = runtime.target(method)?;
                let callback = domains::callback(
                    Role::SpeedReport,
                    self.session.clone(),
                    runtime,
                    bridge,
                );
                // SAFETY: target certified by `Runtime::target`.
                let subscription = unsafe { ctx.install(target, callback) }?;
                self.hooks.push(subscription);
                Ok(())
            })();
            if let Err(error) = result {
                let _ = self.uninstall_all(ctx);
                ctx.out.receipt.message = Some(format!("挂钩失败: {}", error.code()));
                return Err(error);
            }
        }
        let was = self.enabled;
        self.enabled = true;
        if !was {
            self.session.reset_domain(SecurityId::X02Other);
            self.session.set_speed_reports(0);
        }
        ctx.out.receipt.message =
            Some("已挂钩 platform 归一与 SpeedHack 上报审计（上报照常发送）".into());
        ctx.out.receipt.value = Some(json!({
            "hooks": self.hooks.len() + usize::from(self.analytics_hook.is_some()),
        }));
        Ok(())
    }

    fn configure_group(
        &mut self,
        ctx: &mut FeatureContext<'_>,
        enabled: bool,
        domain: SecurityId,
        roots: &[&'static str],
        plans: &[Plan],
        message: &'static str,
    ) -> Result<()> {
        if !enabled {
            let result = self.uninstall_all(ctx);
            self.session.reset_domain(domain);
            if domain == SecurityId::X02Battle {
                self.session.clear_report();
            }
            self.enabled = false;
            Self::clear_receipt(ctx);
            ctx.out.receipt.message = Some("已停用".into());
            return result;
        }
        if self.enabled && !self.hooks.is_empty() {
            return Ok(());
        }
        let outcome = self.install_group(ctx, roots, plans);
        match outcome {
            Ok(()) => {
                self.enabled = true;
                self.session.reset_domain(domain);
                ctx.out.receipt.message = Some(message.to_owned());
                ctx.out.receipt.value = Some(json!({ "installed": self.hooks.len() }));
                Ok(())
            }
            Err(error) => {
                self.enabled = false;
                if ctx.out.receipt.message.is_none() {
                    ctx.out.receipt.message =
                        Some(format!("挂钩准备失败: {}", error.code()));
                }
                Err(error)
            }
        }
    }

    fn install_group(
        &mut self,
        ctx: &mut FeatureContext<'_>,
        roots: &[&'static str],
        plans: &[Plan],
    ) -> Result<()> {
        let runtime = ctx.runtime.clone();
        let bridge = Arc::new(Bridge::build(runtime.clone(), roots)?);
        let mut targets = Vec::with_capacity(plans.len());
        for plan in plans {
            let class = bridge::resolve_class(&runtime, plan.class_key)?;
            let method = match plan.method {
                MethodKind::Ctor(arity) => {
                    runtime.method_by_arity(class, ".ctor", arity, Some(Type::Void))?
                }
            };
            targets.push(runtime.target(method)?);
        }
        let mut installed = Vec::with_capacity(plans.len());
        for (plan, target) in plans.iter().zip(targets) {
            let callback =
                domains::callback(plan.role, self.session.clone(), runtime.clone(), bridge.clone());
            // SAFETY: target certified by `Runtime::target`.
            match unsafe { ctx.install(target, callback) } {
                Ok(subscription) => installed.push(subscription),
                Err(error) => {
                    for subscription in installed.drain(..).rev() {
                        let _ = ctx.uninstall(subscription);
                    }
                    ctx.out.receipt.message = Some(format!("挂钩失败: {}", error.code()));
                    return Err(error);
                }
            }
        }
        self.hooks = installed;
        Ok(())
    }
}

fn mode_name(mode: &X01Mode) -> &'static str {
    match mode {
        X01Mode::Off => "off",
        X01Mode::Auto => "auto",
        X01Mode::Manual { .. } => "manual",
    }
}

impl Feature for SecurityFeature {
    fn id(&self) -> FeatureId {
        FeatureId::Security(self.id)
    }

    fn configure(&mut self, ctx: &mut FeatureContext<'_>, options: &Options) -> Result<()> {
        SecurityFeature::configure(self, ctx, options)
    }

    fn stop(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        let id = self.id;
        let uninstall = self.uninstall_all(ctx);
        self.enabled = false;
        self.x01_mode = None;
        self.session.reset_domain(id);
        match id {
            SecurityId::X01 => {
                lock(&self.session.x01).set_off();
                *ctx.out.security = SecurityReadback::default();
            }
            SecurityId::X02Battle => self.session.clear_report(),
            SecurityId::X02Other => self.session.set_speed_reports(0),
            _ => {}
        }
        let restore = ctx.restore();
        uninstall.and(restore)
    }

    fn feedback(&self, out: Output<'_>) {
        let id = self.id;
        let hits = self.session.hits(id);
        out.receipt.hits = hits;
        if out.receipt.error.is_none() {
            if let Some(error) = self.session.first_error(id) {
                out.receipt.error = Some(error);
            }
        }
        match id {
            SecurityId::X01 => {
                let now = self.session.now_ms();
                let (mode, readback) = {
                    let mut engine = lock(&self.session.x01);
                    let mode = engine.mode();
                    (mode, engine.readback(now))
                };
                *out.security = readback.clone();
                let mode = match mode {
                    x01::Mode::Off => "off",
                    x01::Mode::Auto => "auto",
                    x01::Mode::Manual => "manual",
                };
                out.receipt.value = Some(json!({
                    "mode": mode,
                    "counts": readback.counts,
                    "window_ms": readback.window_ms,
                    "jitter_ms": readback.jitter_ms,
                }));
            }
            _ => {
                let mut value = json!({
                    "hits": hits,
                    "changed": self.session.changed(id),
                    "errors": self.session.error_count(id),
                });
                if id == SecurityId::X02Battle {
                    let (seq, uuid_known, fresh) = self.session.report_summary();
                    value["report_seq"] = json!(seq);
                    value["report_uuid_known"] = json!(uuid_known);
                    value["report_fresh"] = json!(fresh);
                }
                if id == SecurityId::X02Other {
                    value["speed_reports"] = json!(self.session.speed_reports());
                }
                out.receipt.value = Some(value);
            }
        }
    }
}


