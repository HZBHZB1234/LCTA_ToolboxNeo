//! X01: coherent synthetic input statistics exposed through `CommonLib.dll`.
//!
//! Nine exports are hooked: four count getters, two ratio getters,
//! `IsInterceptionDetected`, `Reset` and `Start`. Real count getters always
//! pass through to the original function; only synthetic counters, ratios and
//! the interception bit are produced by this module. Reset/Start let the
//! original run and reset the synthetic window state.
//!
//! Window model for `manual` (see [`Engine`]):
//! * `counts = [mouseReal, mouseSynthetic, keyReal, keySynthetic]` are the
//!   base snapshot at window 0 (also the readback "generated/config" counts).
//! * Every `window_ms` the snapshot advances monotonically toward a per-counter
//!   cap of `base + floor(base * jitter_ms / window_ms)`, never above 1e9, with
//!   pseudo-random increments derived from a non-fixed per-session seed.
//! * `jitter_ms` is bounded to `0..=window_ms/2` (0–50% of the window), so the
//!   maximum drift over all windows is at most 50% of the base count.
//! * Ratios are always `synthetic / (real + synthetic)` (zero denominator ->
//!   0.0). Real is the last value actually observed from the game's real
//!   getter since the last reset (fallback: configured real base), synthetic
//!   is the current window snapshot value. Counts and ratio are read from the
//!   same locked snapshot so getters in one frame agree.

use super::super::FeatureContext;
use super::Session;
use crate::hooks::{Abi, Call, PatchGate, PatchGuard, Phase, Target};
use crate::runtime::{Error, Result};
use neo_game_enhancement::{synthetic_ratio, SecurityReadback, X01Mode};
use std::ffi::CString;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex};

/// Upper bound of every generated/configured counter.
pub(crate) const MAX_COUNT: u32 = 1_000_000_000;
/// Bounds of the manual window period.
pub(crate) const MIN_WINDOW_MS: u32 = 1;
pub(crate) const MAX_WINDOW_MS: u32 = 60_000;
/// Maximum number of elapsed windows that still changes the snapshot.
const MAX_WINDOW_INDEX: u64 = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InputKind {
    MouseReal,
    MouseSynth,
    MouseRatio,
    KeyReal,
    KeySynth,
    KeyRatio,
    Interception,
    Reset,
    Start,
}

/// Export table: names from `CommonLib.dll` (12 exports; these nine are
/// hooked). `returns` is the actual Win64 return ABI; integer getters and
/// lifecycle calls use EAX, ratios return f32 in XMM0.
const EXPORTS: [(&str, InputKind, Option<Abi>); 9] = [
    ("RawInput_GetMouseReal", InputKind::MouseReal, Some(Abi::I32)),
    (
        "RawInput_GetMouseSynthetic",
        InputKind::MouseSynth,
        Some(Abi::I32),
    ),
    (
        "RawInput_GetMouseSyntheticRatio",
        InputKind::MouseRatio,
        Some(Abi::F32),
    ),
    ("RawInput_GetKeyReal", InputKind::KeyReal, Some(Abi::I32)),
    (
        "RawInput_GetKeySynthetic",
        InputKind::KeySynth,
        Some(Abi::I32),
    ),
    (
        "RawInput_GetKeySyntheticRatio",
        InputKind::KeyRatio,
        Some(Abi::F32),
    ),
    (
        "RawInput_IsInterceptionDetected",
        InputKind::Interception,
        Some(Abi::I32),
    ),
    ("RawInput_Reset", InputKind::Reset, Some(Abi::I32)),
    ("RawInput_Start", InputKind::Start, Some(Abi::I32)),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Off,
    Auto,
    Manual,
}

/// Pure window state machine. All public methods take the caller's monotonic
/// millisecond clock so tests are deterministic.
pub(crate) struct Engine {
    mode: Mode,
    base: [u32; 4],
    window_ms: u32,
    jitter_ms: u32,
    seed: u64,
    start_ms: u64,
    window: u64,
    snapshot: [u32; 4],
    /// Last real getter results observed since reset: [mouse, key].
    observed_real: [Option<u32>; 2],
}

impl Engine {
    pub(crate) fn new(seed: u64) -> Self {
        Self {
            mode: Mode::Off,
            base: [0; 4],
            window_ms: 1000,
            jitter_ms: 0,
            seed: if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed },
            start_ms: 0,
            window: 0,
            snapshot: [0; 4],
            observed_real: [None, None],
        }
    }

    pub(crate) fn mode(&self) -> Mode {
        self.mode
    }

    /// Validate a manual configuration. Returns a user-facing reason on error.
    pub(crate) fn validate(mode: &X01Mode) -> std::result::Result<(), &'static str> {
        if let X01Mode::Manual {
            counts,
            window_ms,
            jitter_ms,
        } = mode
        {
            if counts.iter().any(|&count| count > MAX_COUNT) {
                return Err("X01 计数必须在 0..=1000000000 之间");
            }
            if !(MIN_WINDOW_MS..=MAX_WINDOW_MS).contains(window_ms) {
                return Err("X01 窗口必须在 1..=60000 ms 之间");
            }
            if u64::from(*jitter_ms) * 2 > u64::from(*window_ms) {
                return Err("X01 抖动必须在窗口的 0%..=50% 之间");
            }
        }
        Ok(())
    }

    /// Switch mode/configuration and restart the window.
    pub(crate) fn apply(
        &mut self,
        mode: &X01Mode,
        now_ms: u64,
    ) -> std::result::Result<(), &'static str> {
        Self::validate(mode)?;
        match *mode {
            X01Mode::Off => {
                self.mode = Mode::Off;
                self.base = [0; 4];
                self.window_ms = 1000;
                self.jitter_ms = 0;
            }
            X01Mode::Auto => {
                self.mode = Mode::Auto;
                self.base = [0; 4];
                self.window_ms = 1000;
                self.jitter_ms = 0;
            }
            X01Mode::Manual {
                counts,
                window_ms,
                jitter_ms,
            } => {
                self.mode = Mode::Manual;
                self.base = counts;
                self.window_ms = window_ms;
                self.jitter_ms = jitter_ms;
            }
        }
        self.reset(now_ms);
        Ok(())
    }

    pub(crate) fn set_off(&mut self) {
        self.mode = Mode::Off;
        self.base = [0; 4];
        self.window_ms = 1000;
        self.jitter_ms = 0;
        self.window = 0;
        self.snapshot = [0; 4];
        self.observed_real = [None, None];
    }

    /// Reset the window and observed real counters (Reset/Start export or
    /// reconfiguration).
    pub(crate) fn reset(&mut self, now_ms: u64) {
        self.start_ms = now_ms;
        self.window = 0;
        self.observed_real = [None, None];
        self.snapshot = self.generate(0);
    }

    fn generate(&self, window: u64) -> [u32; 4] {
        match self.mode {
            Mode::Manual => {
                let mut out = self.base;
                for (index, slot) in out.iter_mut().enumerate() {
                    *slot = self.generated_counter(index, window);
                }
                out
            }
            Mode::Off | Mode::Auto => [0; 4],
        }
    }

    fn generated_counter(&self, index: usize, window: u64) -> u32 {
        let base = self.base[index];
        if self.jitter_ms == 0 || base == 0 || window == 0 {
            return base;
        }
        // Drift budget: jitter_ms / window_ms of the base count, but never past
        // the global 1e9 bound.
        let budget = (u64::from(base) * u64::from(self.jitter_ms) / u64::from(self.window_ms))
            .min(u64::from(MAX_COUNT - base));
        if budget == 0 {
            return base;
        }
        let step_cap = (budget / 8).max(1);
        let mut total = 0u64;
        for step in 1..=window.min(MAX_WINDOW_INDEX) {
            let hash = mix64(
                self.seed
                    ^ (index as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15)
                    ^ step.wrapping_mul(0x0000_0100_0000_01B3),
            );
            total = total.saturating_add(1 + hash % step_cap).min(budget);
            if total >= budget {
                break;
            }
        }
        u32::try_from(u64::from(base) + total)
            .unwrap_or(MAX_COUNT)
            .min(MAX_COUNT)
    }

    /// Current snapshot for the elapsed time. All four counters advance
    /// together, so a count getter and a ratio getter called in either order
    /// observe the same window.
    pub(crate) fn sample(&mut self, now_ms: u64) -> [u32; 4] {
        if self.mode != Mode::Manual {
            return [0; 4];
        }
        let elapsed = now_ms.saturating_sub(self.start_ms);
        let window = (elapsed / u64::from(self.window_ms)).min(MAX_WINDOW_INDEX);
        if window != self.window {
            self.window = window;
            self.snapshot = self.generate(window);
        }
        self.snapshot
    }

    /// Synthetic count override (`None` means pass through the original).
    pub(crate) fn synthetic(&mut self, mouse: bool, now_ms: u64) -> Option<u32> {
        match self.mode {
            Mode::Off => None,
            Mode::Auto => Some(0),
            Mode::Manual => {
                let snapshot = self.sample(now_ms);
                Some(snapshot[if mouse { 1 } else { 3 }])
            }
        }
    }

    /// Ratio override computed from the current synthetic value and the real
    /// count actually observed from the game (fallback: configured real base).
    pub(crate) fn ratio(&mut self, mouse: bool, now_ms: u64) -> Option<f32> {
        match self.mode {
            Mode::Off => None,
            Mode::Auto => Some(0.0),
            Mode::Manual => {
                let snapshot = self.sample(now_ms);
                let (real_index, synth_index, observed_index) = if mouse {
                    (0usize, 1usize, 0usize)
                } else {
                    (2usize, 3usize, 1usize)
                };
                let synthetic = i64::from(snapshot[synth_index]);
                let real = i64::from(
                    self.observed_real[observed_index].unwrap_or(self.base[real_index]),
                );
                Some(synthetic_ratio(real, synthetic) as f32)
            }
        }
    }

    pub(crate) fn interception(&self) -> Option<u32> {
        match self.mode {
            Mode::Off => None,
            Mode::Auto | Mode::Manual => Some(0),
        }
    }

    /// Record an original real getter result (After phase; real getters are
    /// never overridden).
    pub(crate) fn observe_real(&mut self, mouse: bool, value: u32) {
        if self.mode == Mode::Off {
            return;
        }
        self.observed_real[if mouse { 0 } else { 1 }] = Some(value.min(MAX_COUNT));
    }

    pub(crate) fn readback(&mut self, now_ms: u64) -> SecurityReadback {
        match self.mode {
            Mode::Off => SecurityReadback::default(),
            Mode::Auto => SecurityReadback {
                counts: Some([0; 4]),
                window_ms: None,
                jitter_ms: None,
            },
            Mode::Manual => {
                let counts = self.sample(now_ms);
                SecurityReadback {
                    counts: Some(counts),
                    window_ms: Some(self.window_ms),
                    jitter_ms: Some(self.jitter_ms),
                }
            }
        }
    }
}

fn mix64(mut value: u64) -> u64 {
    value ^= value >> 30;
    value = value.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    value ^= value >> 27;
    value = value.wrapping_mul(0x94D0_49BB_1331_11EB);
    value ^= value >> 31;
    value
}

// ---------------------------------------------------------------------------
// Export resolution
// ---------------------------------------------------------------------------

struct ResolvedExport {
    name: &'static str,
    kind: InputKind,
    returns: Option<Abi>,
    address: usize,
}

struct ResolveFailure {
    error: Error,
    message: String,
}

#[cfg(all(windows, target_arch = "x86_64", target_env = "msvc"))]
fn lookup_export(name: &str) -> Option<usize> {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    // The file is shipped as CommonLib.dll while its PE export directory name
    // is RawInputDetector.dll; try both loader names.
    for module_name in ["CommonLib.dll", "RawInputDetector.dll"] {
        let wide: Vec<u16> = module_name
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: `wide` is NUL-terminated UTF-16 for this call only.
        let module = unsafe { GetModuleHandleW(wide.as_ptr()) };
        if module.is_null() {
            continue;
        }
        let Ok(c_name) = CString::new(name) else {
            return None;
        };
        // SAFETY: module handle came from GetModuleHandleW; name is a C string.
        let proc = unsafe { GetProcAddress(module, c_name.as_ptr().cast()) };
        if let Some(proc) = proc {
            let address = proc as usize;
            if address != 0 {
                return Some(address);
            }
        }
    }
    None
}

#[cfg(not(all(windows, target_arch = "x86_64", target_env = "msvc")))]
fn lookup_export(_name: &str) -> Option<usize> {
    None
}

#[cfg(test)]
pub(crate) static TEST_EXPORTS: Mutex<Option<Vec<(&'static str, usize)>>> = Mutex::new(None);

#[cfg(all(windows, target_arch = "x86_64", target_env = "msvc"))]
fn module_present() -> bool {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    // The file is shipped as CommonLib.dll while its PE export directory name
    // is RawInputDetector.dll; try both loader names.
    for module_name in ["CommonLib.dll", "RawInputDetector.dll"] {
        let wide: Vec<u16> = module_name
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: `wide` is NUL-terminated UTF-16 for this call only.
        if !unsafe { GetModuleHandleW(wide.as_ptr()) }.is_null() {
            return true;
        }
    }
    false
}

#[cfg(not(all(windows, target_arch = "x86_64", target_env = "msvc")))]
fn module_present() -> bool {
    false
}

fn test_export(name: &str) -> Option<usize> {
    #[cfg(test)]
    {
        if let Ok(guard) = TEST_EXPORTS.lock() {
            if let Some(entries) = guard.as_ref() {
                if let Some((_, address)) = entries
                    .iter()
                    .find(|(candidate, _)| *candidate == name)
                {
                    return Some(*address);
                }
                if !entries.is_empty() {
                    // Test override is active: do not fall through to a real
                    // module that might happen to be loaded in the test host.
                    return Some(0);
                }
            }
        }
    }
    let _ = name;
    None
}

fn test_override_active() -> bool {
    #[cfg(test)]
    {
        if let Ok(guard) = TEST_EXPORTS.lock() {
            return guard.as_ref().is_some_and(|entries| !entries.is_empty());
        }
    }
    false
}

fn resolve_exports() -> std::result::Result<Vec<ResolvedExport>, ResolveFailure> {
    if !test_override_active() && !module_present() {
        let (error, message) = if cfg!(all(windows, target_arch = "x86_64", target_env = "msvc")) {
            (Error::RuntimeUnavailable, "CommonLib.dll 未加载".to_owned())
        } else {
            (
                Error::Unsupported,
                "当前平台不支持挂钩 CommonLib 导出".to_owned(),
            )
        };
        return Err(ResolveFailure { error, message });
    }
    let mut exports = Vec::with_capacity(EXPORTS.len());
    for (name, kind, returns) in EXPORTS {
        let address = test_export(name).or_else(|| lookup_export(name));
        let Some(address) = address.filter(|address| *address != 0) else {
            return Err(ResolveFailure {
                error: Error::MethodNotFound,
                message: format!("CommonLib.dll 缺少导出 {name}"),
            });
        };
        exports.push(ResolvedExport {
            name,
            kind,
            returns,
            address,
        });
    }
    Ok(exports)
}

// ---------------------------------------------------------------------------
// Patch gate
// ---------------------------------------------------------------------------

/// Serializes install/restore of our own detours. CommonLib getters are called
/// from arbitrary game threads; like the binding's foreign-entry gate this
/// only excludes other holders of the same gate (the callback never acquires
/// it), and relies on the tiny patch window.
struct SingleGate {
    busy: Mutex<bool>,
}

struct SingleGuard<'a> {
    gate: &'a SingleGate,
}

impl PatchGuard for SingleGuard<'_> {}

impl Drop for SingleGuard<'_> {
    fn drop(&mut self) {
        match self.gate.busy.lock() {
            Ok(mut busy) => *busy = false,
            Err(poisoned) => *poisoned.into_inner() = false,
        }
    }
}

impl PatchGate for SingleGate {
    fn enter(&self) -> Result<Box<dyn PatchGuard + '_>> {
        let mut busy = self.busy.lock().map_err(|_| Error::HookConflict)?;
        if *busy {
            return Err(Error::HookConflict);
        }
        *busy = true;
        Ok(Box::new(SingleGuard { gate: self }))
    }
}

/// Resolve all nine exports, then install them atomically; any failure rolls
/// back already installed entries.
pub(crate) fn install(
    ctx: &mut FeatureContext<'_>,
    session: &Arc<Session>,
) -> Result<Vec<crate::hooks::Subscription>> {
    let resolved = match resolve_exports() {
        Ok(exports) => exports,
        Err(failure) => {
            ctx.out.receipt.message = Some(failure.message);
            return Err(failure.error);
        }
    };
    let gate: Arc<dyn PatchGate> = Arc::new(SingleGate {
        busy: Mutex::new(false),
    });
    let mut installed = Vec::with_capacity(resolved.len());
    for export in resolved {
        let target = match NonZeroUsize::new(export.address) {
            Some(address) => {
                // SAFETY: the export address is a live local Win64 function
                // with the exact physical signature declared above (verified
                // against CommonLib.dll disassembly) and no interior entries.
                match unsafe { Target::new(address, &[], export.returns, gate.clone()) } {
                    Ok(target) => target,
                    Err(error) => {
                        ctx.out.receipt.message =
                            Some(format!("导出 {} 的 ABI 不受支持", export.name));
                        rollback(ctx, &mut installed);
                        return Err(error);
                    }
                }
            }
            None => {
                ctx.out.receipt.message = Some(format!("导出 {} 地址无效", export.name));
                rollback(ctx, &mut installed);
                return Err(Error::MethodNotFound);
            }
        };
        let session = session.clone();
        let kind = export.kind;
        let callback = move |call: &mut Call<'_>| dispatch(kind, &session, call);
        // SAFETY: callback only reads/writes the call arguments/results of the
        // certified CommonLib getter ABI and never retains raw pointers.
        let result = unsafe { ctx.install(target, callback) };
        match result {
            Ok(subscription) => installed.push(subscription),
            Err(error) => {
                ctx.out.receipt.message = Some(format!("挂钩导出 {} 失败", export.name));
                rollback(ctx, &mut installed);
                return Err(error);
            }
        }
    }
    Ok(installed)
}

fn rollback(ctx: &mut FeatureContext<'_>, installed: &mut Vec<crate::hooks::Subscription>) {
    for subscription in installed.drain(..).rev() {
        let _ = ctx.uninstall(subscription);
    }
}

// ---------------------------------------------------------------------------
// Hook callback
// ---------------------------------------------------------------------------

fn dispatch(kind: InputKind, session: &Arc<Session>, call: &mut Call<'_>) {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        dispatch_inner(kind, session, call)
    }));
    if result.is_err() {
        session.record_error(neo_game_enhancement::SecurityId::X01, "internal_error");
    }
}

fn dispatch_inner(kind: InputKind, session: &Arc<Session>, call: &mut Call<'_>) {
    let now = session.now_ms();
    match call.phase() {
        Phase::Before => {
            let mut engine = match session.x01.lock() {
                Ok(engine) => engine,
                Err(poisoned) => poisoned.into_inner(),
            };
            match kind {
                InputKind::MouseReal | InputKind::KeyReal => {
                    if engine.mode() != Mode::Off {
                        session.hit(neo_game_enhancement::SecurityId::X01);
                    }
                    // Pass through: the original real counter runs unchanged;
                    // the After phase records the actual result.
                }
                InputKind::MouseSynth | InputKind::KeySynth => {
                    if let Some(value) = engine.synthetic(matches!(kind, InputKind::MouseSynth), now)
                    {
                        let _ = call.set_result(Some(u64::from(value)));
                        session.hit(neo_game_enhancement::SecurityId::X01);
                    }
                }
                InputKind::MouseRatio | InputKind::KeyRatio => {
                    if let Some(value) = engine.ratio(matches!(kind, InputKind::MouseRatio), now) {
                        let _ = call.set_result(Some(u64::from(value.to_bits())));
                        session.hit(neo_game_enhancement::SecurityId::X01);
                    }
                }
                InputKind::Interception => {
                    if let Some(value) = engine.interception() {
                        let _ = call.set_result(Some(u64::from(value)));
                        session.hit(neo_game_enhancement::SecurityId::X01);
                    }
                }
                InputKind::Reset | InputKind::Start => {
                    if engine.mode() != Mode::Off {
                        engine.reset(now);
                        session.hit(neo_game_enhancement::SecurityId::X01);
                    }
                    // Let the original lifecycle call run.
                }
            }
        }
        Phase::After => {
            if matches!(kind, InputKind::MouseReal | InputKind::KeyReal) {
                let raw = call.result().unwrap_or(0) as u32;
                let mut engine = match session.x01.lock() {
                    Ok(engine) => engine,
                    Err(poisoned) => poisoned.into_inner(),
                };
                engine.observe_real(matches!(kind, InputKind::MouseReal), raw);
            }
        }
    }
}
