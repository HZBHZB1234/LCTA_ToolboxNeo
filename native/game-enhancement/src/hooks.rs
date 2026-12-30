//! x64 native detour registry with a relocated trampoline.
//!
//! Supported hook ABIs (Windows x64, never mixed for one target):
//! - `Int`: up to twelve integer/pointer-sized arguments (four registers plus
//!   stack slots) and an integer/pointer-sized return value. Boolean/enum/small
//!   integer returns are carried in the low bits of `rax`. Float/double,
//!   by-value structs and two-register struct returns are rejected by the
//!   binder (`abi_unsupported`) instead of being hooked with a wrong layout.
//! - `Float`: `(this, f32 in xmm1, up to four integer/pointer arguments)` →
//!   integer return, covering methods like `CoinModel.RollOnEvent(float)` and
//!   `RollOnBattle(float, action, oppoAction, timing)`.
//! - `Text`: the dedicated `(f32, MethodInfo*) -> string` adapter.
//!
//! Each physical target gets one detour (`jmp rel32` to a nearby relay which
//! does an absolute jump to a per-slot dispatcher). Subscribers observe the
//! `Enter`, `Original` and `Return` phases; `before` may rewrite arguments or
//! short-circuit the original call, `after` may rewrite the return value. The
//! original prologue is executed through a relocated trampoline exactly once
//! per outer call. Nested calls on the same thread pass straight through the
//! trampoline without callbacks.
#![cfg(windows)]
use iced_x86::{
    BlockEncoder, BlockEncoderOptions, Decoder, DecoderOptions, Instruction, InstructionBlock,
    Mnemonic,
};
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use windows_sys::Win32::System::Memory::{
    VirtualAlloc, VirtualFree, VirtualProtect, VirtualQuery, MEMORY_BASIC_INFORMATION, MEM_COMMIT,
    MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE,
    PAGE_EXECUTE_WRITECOPY, PAGE_GUARD, PAGE_NOACCESS,
};

pub type UniversalHookFn = extern "system" fn(usize, usize, usize, usize) -> usize;
pub type IntHookFn = extern "system" fn(
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
) -> usize;
pub type FloatHookFn =
    extern "system" fn(usize, f32, usize, usize, usize, usize) -> usize;
/// Zero-argument float-return adapter (CommonLib RawInput ratio getters).
pub type FloatRetFn = extern "system" fn() -> f32;
type TextFn = extern "system" fn(f32, usize) -> usize;

pub const MAX_ARGS: usize = 20;
const MAX_SLOTS: usize = 64;
const DETOUR_PATCH_LEN: usize = 5;
const ALLOC_SIZE: usize = 0x1000;

static SLOT_PTRS: [AtomicPtr<HookEntry>; MAX_SLOTS] =
    [const { AtomicPtr::new(std::ptr::null_mut()) }; MAX_SLOTS];
static KEEP_ALIVE: OnceLock<Mutex<Vec<Arc<HookEntry>>>> = OnceLock::new();
static ACTIVE_TARGETS: OnceLock<Mutex<HashSet<usize>>> = OnceLock::new();

thread_local! {
    static HOOK_DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HookError {
    NullTarget,
    NotExecutable,
    Conflict(&'static str),
    Prologue(&'static str),
    Unsupported(&'static str),
    Allocation,
    Protect,
    Write,
    AlreadyInstalled(usize),
    SlotExhausted,
    NotInstalled(usize),
    RestoreConflict,
    /// Resolving a module export failed with a stable reason code
    /// (`module_not_loaded`, `export_not_found`, `forwarded_export`, …).
    Export(&'static str),
    Internal,
}

impl HookError {
    pub fn code(&self) -> &'static str {
        match self {
            HookError::NullTarget => "hook_null_target",
            HookError::NotExecutable => "hook_not_executable",
            HookError::Conflict(_) => "hook_conflict",
            HookError::Prologue(_) => "hook_prologue",
            HookError::Unsupported(_) => "hook_unsupported",
            HookError::Allocation => "hook_allocation",
            HookError::Protect => "hook_protect",
            HookError::Write => "hook_write",
            HookError::AlreadyInstalled(_) => "hook_already_installed",
            HookError::SlotExhausted => "hook_slot_exhausted",
            HookError::NotInstalled(_) => "hook_not_installed",
            HookError::RestoreConflict => "hook_restore_conflict",
            HookError::Export(reason) => reason,
            HookError::Internal => "hook_internal",
        }
    }
}

impl std::fmt::Display for HookError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HookError::Conflict(reason) => write!(f, "hook conflict: {reason}"),
            HookError::Prologue(reason) => write!(f, "hook prologue: {reason}"),
            HookError::Unsupported(reason) => write!(f, "hook unsupported: {reason}"),
            other => write!(f, "{:?}", other),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Enter,
    Original,
    Return,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HookAbi {
    Int,
    Float,
    Text,
    /// No arguments, `f32` return in `xmm0` (CommonLib ratio getters).
    FloatRet,
}

#[derive(Clone, Copy, Debug)]
pub struct HookCall {
    pub target: usize,
    pub phase: Phase,
    pub args: [usize; MAX_ARGS],
    pub ret: usize,
}

/// Float-argument call view used by the `Float` ABI adapter.
#[derive(Clone, Copy, Debug)]
pub struct FloatCall {
    pub target: usize,
    pub phase: Phase,
    pub obj: usize,
    pub float: f32,
    /// Integer/pointer arguments after the float (rcx/xmm1/r8/r9/stack…).
    pub ints: [usize; 4],
    pub ret: usize,
}

pub trait HookSubscriber: Send + Sync {
    /// Executed synchronously before the original, unwound on the same thread.
    fn scope(&self, _call: &HookCall) -> Option<Box<dyn FnOnce()>> {
        None
    }
    fn text(&self, _rate: f32, _original: usize) -> Option<usize> {
        None
    }
    /// Before the original call. May rewrite `args`; returning `Some(value)`
    /// skips the original call and uses `value` as its return value.
    fn before(&self, _call: &mut HookCall) -> Option<usize> {
        None
    }
    /// After the original call, before `Return` observers. May rewrite `ret`.
    fn after(&self, _call: &mut HookCall) {}
    fn on_phase(&self, call: &HookCall);
    fn before_float(&self, _call: &mut FloatCall) -> Option<usize> {
        None
    }
    fn after_float(&self, _call: &mut FloatCall) {}
    fn on_float(&self, _call: &FloatCall) {}
    /// Float-return adapter: the original already ran; `Some(v)` replaces the
    /// `f32` returned to the caller.
    fn float_ret(&self, _original: f32) -> Option<f32> {
        None
    }
}

pub struct FnSubscriber<F>(pub F);
impl<F: Fn(&HookCall) + Send + Sync> HookSubscriber for FnSubscriber<F> {
    fn on_phase(&self, call: &HookCall) {
        (self.0)(call)
    }
}

pub struct Subscription {
    id: u64,
    target: usize,
    slot: usize,
}
impl std::fmt::Debug for Subscription {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Subscription")
            .field("id", &self.id)
            .field("target", &format_args!("{:#x}", self.target))
            .field("slot", &self.slot)
            .finish()
    }
}

impl Subscription {
    pub fn target(&self) -> usize {
        self.target
    }
    pub fn id(&self) -> u64 {
        self.id
    }
}

struct HookEntry {
    target: usize,
    slot: usize,
    trampoline: usize,
    abi: HookAbi,
    original: Vec<u8>,
    jump: [u8; DETOUR_PATCH_LEN],
    subscribers: RwLock<Vec<(u64, Arc<dyn HookSubscriber>)>>,
    enabled: AtomicBool,
    installed: AtomicBool,
}

struct RegistryInner {
    entries: HashMap<usize, Arc<HookEntry>>,
    order: Vec<usize>,
    next_id: u64,
}

pub struct HookRegistry {
    inner: Mutex<RegistryInner>,
}

impl Default for HookRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl HookRegistry {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(RegistryInner {
                entries: HashMap::new(),
                order: Vec::new(),
                next_id: 1,
            }),
        }
    }

    pub fn is_installed(&self, target: usize) -> bool {
        self.inner
            .lock()
            .map(|inner| inner.entries.contains_key(&target))
            .unwrap_or(false)
    }

    pub fn subscriber_count(&self, target: usize) -> usize {
        let entry = self
            .inner
            .lock()
            .ok()
            .and_then(|inner| inner.entries.get(&target).cloned());
        entry
            .and_then(|entry| entry.subscribers.read().ok().map(|subs| subs.len()))
            .unwrap_or(0)
    }

    /// Installs one physical detour at `target`. Idempotent for targets
    /// already owned by this registry; another registry's target is reported
    /// as a conflict rather than overwritten.
    pub fn install(&self, target: usize) -> Result<(), HookError> {
        self.install_abi(target, HookAbi::Int)
    }
    pub fn install_abi(&self, target: usize, abi: HookAbi) -> Result<(), HookError> {
        if target == 0 {
            return Err(HookError::NullTarget);
        }
        let mut inner = self.inner.lock().map_err(|_| HookError::Internal)?;
        if let Some(entry) = inner.entries.get(&target) {
            if entry.abi != abi {
                return Err(HookError::Conflict("abi_mismatch"));
            }
            if unsafe { std::slice::from_raw_parts(target as *const u8, DETOUR_PATCH_LEN) }
                != entry.jump
            {
                return Err(HookError::RestoreConflict);
            }
            return Ok(());
        }
        let active = ACTIVE_TARGETS.get_or_init(|| Mutex::new(HashSet::new()));
        static INSTALL: Mutex<()> = Mutex::new(());
        let _serial = INSTALL.lock().map_err(|_| HookError::Internal)?;
        if active
            .lock()
            .map_err(|_| HookError::Internal)?
            .contains(&target)
        {
            return Err(HookError::AlreadyInstalled(target));
        }
        let entry = install_detour(target, abi)?;
        let ptr = Arc::as_ptr(&entry) as *mut HookEntry;
        SLOT_PTRS[entry.slot].store(ptr, Ordering::Release);
        KEEP_ALIVE
            .get_or_init(|| Mutex::new(Vec::new()))
            .lock()
            .map_err(|_| HookError::Internal)?
            .push(entry.clone());
        inner.entries.insert(target, entry);
        inner.order.push(target);
        if let Some(active) = ACTIVE_TARGETS.get() {
            if let Ok(mut guard) = active.lock() {
                guard.insert(target);
            }
        }
        Ok(())
    }

    pub fn subscribe(
        &self,
        target: usize,
        subscriber: Arc<dyn HookSubscriber>,
    ) -> Result<Subscription, HookError> {
        self.subscribe_abi(target, subscriber, HookAbi::Int)
    }
    /// Subscribes to a loaded module export resolved by name. Resolution
    /// validates that the export is a non-forwarded executable RVA of the
    /// loaded image, then reuses the same detour/conflict machinery as
    /// `subscribe_abi`.
    pub fn subscribe_export(
        &self,
        module: &str,
        export: &str,
        subscriber: Arc<dyn HookSubscriber>,
        abi: HookAbi,
    ) -> Result<Subscription, HookError> {
        let target = crate::win::module_export(module, export).map_err(HookError::Export)?;
        self.subscribe_abi(target, subscriber, abi)
    }
    /// Testable variant of `subscribe_export`: the caller supplies the
    /// name→address lookup (a synthetic export table in offline tests).
    pub fn subscribe_named<F>(
        &self,
        lookup: F,
        export: &str,
        subscriber: Arc<dyn HookSubscriber>,
        abi: HookAbi,
    ) -> Result<Subscription, HookError>
    where
        F: Fn(&str) -> Option<usize>,
    {
        let target = lookup(export).ok_or(HookError::Export("export_not_found"))?;
        self.subscribe_abi(target, subscriber, abi)
    }
    pub fn subscribe_abi(
        &self,
        target: usize,
        subscriber: Arc<dyn HookSubscriber>,
        abi: HookAbi,
    ) -> Result<Subscription, HookError> {
        self.install_abi(target, abi)?;
        let mut inner = self.inner.lock().map_err(|_| HookError::Internal)?;
        let entry = inner
            .entries
            .get(&target)
            .cloned()
            .ok_or(HookError::NotInstalled(target))?;
        let id = inner.next_id;
        inner.next_id = inner.next_id.wrapping_add(1).max(1);
        entry
            .subscribers
            .write()
            .map_err(|_| HookError::Internal)?
            .push((id, subscriber));
        Ok(Subscription {
            id,
            target,
            slot: entry.slot,
        })
    }

    pub fn unsubscribe(&self, subscription: &Subscription) -> bool {
        let Ok(inner) = self.inner.lock() else {
            return false;
        };
        let Some(entry) = inner.entries.get(&subscription.target).cloned() else {
            return false;
        };
        let Ok(mut subs) = entry.subscribers.write() else {
            return false;
        };
        let before = subs.len();
        subs.retain(|(id, _)| *id != subscription.id);
        subs.len() != before
    }

    /// Restores the original prologue bytes of one hook. The trampoline and
    /// relay allocation stay resident (never freed) so in-flight callers that
    /// raced with restoration cannot execute freed memory.
    pub fn uninstall(&self, target: usize) -> Result<(), HookError> {
        let mut inner = self.inner.lock().map_err(|_| HookError::Internal)?;
        let Some(entry) = inner.entries.get(&target).cloned() else {
            return Err(HookError::NotInstalled(target));
        };
        entry.enabled.store(false, Ordering::Release);
        if !entry.installed.swap(false, Ordering::AcqRel) {
            // Already restored; drop bookkeeping.
            inner.entries.remove(&target);
            inner.order.retain(|t| *t != target);
            return Ok(());
        }
        restore_detour(&entry)?;
        inner.entries.remove(&target);
        inner.order.retain(|t| *t != target);
        if let Some(active) = ACTIVE_TARGETS.get() {
            if let Ok(mut guard) = active.lock() {
                guard.remove(&target);
            }
        }
        Ok(())
    }

    /// Restores every hook installed by this registry in reverse order.
    /// Returns false if any target could not be restored safely.
    pub fn restore_all(&self) -> bool {
        let targets: Vec<usize> = match self.inner.lock() {
            Ok(inner) => inner.order.iter().rev().copied().collect(),
            Err(_) => return false,
        };
        let mut complete = true;
        for target in targets {
            if self.uninstall(target).is_err() {
                complete = false;
            }
        }
        complete
    }

    /// Enables or disables subscriber dispatch without touching original
    /// code paths. Disabled hooks still execute the original function.
    pub fn set_dispatch_enabled(&self, enabled: bool) {
        if let Ok(inner) = self.inner.lock() {
            for entry in inner.entries.values() {
                entry.enabled.store(enabled, Ordering::Release);
            }
        }
    }

    pub fn trampoline(&self, target: usize) -> Option<usize> {
        let entry = self
            .inner
            .lock()
            .ok()
            .and_then(|inner| inner.entries.get(&target).cloned())?;
        Some(entry.trampoline)
    }

    pub fn slot_of(&self, target: usize) -> Option<usize> {
        self.inner
            .lock()
            .ok()
            .and_then(|inner| inner.entries.get(&target).map(|e| e.slot))
    }
}

impl Drop for HookRegistry {
    fn drop(&mut self) {
        let _ = self.restore_all();
    }
}

struct RegionInfo {
    base: usize,
    allocation_base: usize,
    region_size: usize,
    protect: u32,
    committed: bool,
}

fn query_region(addr: usize) -> Option<RegionInfo> {
    if addr == 0 {
        return None;
    }
    unsafe {
        let mut info: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
        let written = VirtualQuery(
            addr as *const c_void,
            &mut info,
            std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
        );
        if written != std::mem::size_of::<MEMORY_BASIC_INFORMATION>() {
            return None;
        }
        let base = info.BaseAddress as usize;
        let region_size = info.RegionSize;
        Some(RegionInfo {
            base,
            allocation_base: info.AllocationBase as usize,
            region_size,
            protect: info.Protect,
            committed: info.State == MEM_COMMIT,
        })
    }
}

fn executable_protect(protect: u32) -> bool {
    if protect & (PAGE_GUARD | PAGE_NOACCESS) != 0 {
        return false;
    }
    matches!(
        protect & 0xff,
        PAGE_EXECUTE | PAGE_EXECUTE_READ | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY
    )
}

fn emit_abs_jmp(code: &mut Vec<u8>, destination: usize) {
    // jmp qword ptr [rip+0] ; dq destination
    code.extend_from_slice(&[0xFF, 0x25, 0, 0, 0, 0]);
    code.extend_from_slice(&(destination as u64).to_le_bytes());
}

fn alloc_near(target: usize) -> Result<usize, HookError> {
    // Prefer a page within +/-2 GiB so the 5-byte relative detour reaches the
    // relay. Scan outward in 64 KiB allocation-granularity steps.
    let anchor = target & !0xffffusize;
    for step in 1usize..=0x8000 {
        let delta = step.saturating_mul(0x10000);
        for up in [true, false] {
            let hint = if up {
                anchor.checked_add(delta)
            } else {
                anchor.checked_sub(delta)
            };
            let Some(hint) = hint else { continue };
            if hint < 0x10000 {
                continue;
            }
            let ptr = unsafe {
                VirtualAlloc(
                    hint as *const c_void,
                    ALLOC_SIZE,
                    MEM_COMMIT | MEM_RESERVE,
                    PAGE_EXECUTE_READWRITE,
                )
            };
            if ptr.is_null() {
                continue;
            }
            let addr = ptr as usize;
            if (addr as isize - target as isize).unsigned_abs() < 0x7fff_0000 {
                return Ok(addr);
            }
            unsafe {
                VirtualFree(ptr, 0, MEM_RELEASE);
            }
        }
    }
    Err(HookError::Allocation)
}

fn detect_occupation(target: usize, bytes: &[u8], info: &RegionInfo) -> Result<(), HookError> {
    if bytes.is_empty() {
        return Err(HookError::Prologue("empty"));
    }
    match bytes[0] {
        0xCC => return Err(HookError::Conflict("int3")),
        0xE9 if bytes.len() >= 5 => {
            let rel = i32::from_le_bytes(bytes[1..5].try_into().unwrap()) as i64;
            let dest = (target as i64 + 5 + rel) as usize;
            let dest_info = query_region(dest);
            match dest_info {
                Some(di)
                    if di.committed
                        && executable_protect(di.protect)
                        && di.allocation_base == info.allocation_base => {}
                _ => return Err(HookError::Conflict("external_relative_jump")),
            }
        }
        0xEB if bytes.len() >= 2 => {
            let rel = bytes[1] as i8 as i64;
            let dest = (target as i64 + 2 + rel) as usize;
            let dest_info = query_region(dest);
            match dest_info {
                Some(di)
                    if di.committed
                        && executable_protect(di.protect)
                        && di.allocation_base == info.allocation_base => {}
                _ => return Err(HookError::Conflict("external_short_jump")),
            }
        }
        0xFF if bytes.len() >= 6 && bytes[1] == 0x25 => {
            let absolute = u64::from_le_bytes(bytes[2..10].try_into().unwrap_or([0; 8])) as usize;
            let dest_info = query_region(absolute);
            match dest_info {
                Some(di)
                    if di.committed
                        && executable_protect(di.protect)
                        && di.allocation_base == info.allocation_base => {}
                _ => return Err(HookError::Conflict("external_indirect_jump")),
            }
        }
        _ => {}
    }
    let mut decoder = Decoder::with_ip(64, bytes, target as u64, DecoderOptions::NONE);
    let first = decoder.decode();
    if first.is_invalid() {
        return Err(HookError::Conflict("unknown_bytes"));
    }
    Ok(())
}

fn decode_prologue(target: usize, bytes: &[u8]) -> Result<(Vec<Instruction>, usize), HookError> {
    let mut decoder = Decoder::with_ip(64, bytes, target as u64, DecoderOptions::NONE);
    let mut instructions = Vec::new();
    let mut total = 0usize;
    while decoder.can_decode() && total < DETOUR_PATCH_LEN {
        if instructions.len() >= 16 {
            break;
        }
        let instruction = decoder.decode();
        if instruction.is_invalid() {
            return Err(HookError::Conflict("unknown_bytes"));
        }
        let len = instruction.len();
        if len == 0 || total + len > 64 {
            break;
        }
        total += len;
        let stops = matches!(
            instruction.mnemonic(),
            Mnemonic::Ret | Mnemonic::Retf | Mnemonic::Int3 | Mnemonic::Ud2
        );
        instructions.push(instruction);
        if stops && total < DETOUR_PATCH_LEN {
            return Err(HookError::Prologue("too_short"));
        }
    }
    if total < DETOUR_PATCH_LEN {
        return Err(HookError::Prologue("too_short"));
    }
    Ok((instructions, total))
}

fn install_detour(target: usize, abi: HookAbi) -> Result<Arc<HookEntry>, HookError> {
    let info = query_region(target).ok_or(HookError::NotExecutable)?;
    if !info.committed || !executable_protect(info.protect) {
        return Err(HookError::NotExecutable);
    }
    let region_end = info
        .base
        .checked_add(info.region_size)
        .unwrap_or(usize::MAX);
    let available = region_end.saturating_sub(target).min(64);
    if target % 8 != 0 {
        return Err(HookError::Unsupported("unaligned_entry"));
    }
    if available < 8 {
        return Err(HookError::Prologue("region_end"));
    }
    let bytes = unsafe { std::slice::from_raw_parts(target as *const u8, available) };
    detect_occupation(target, bytes, &info)?;
    let expected = u64::from_le_bytes(bytes[..8].try_into().unwrap());
    let (instructions, prologue_len) = decode_prologue(target, bytes)?;
    let original = bytes[..prologue_len].to_vec();

    let slot = (0..MAX_SLOTS)
        .find(|slot| SLOT_PTRS[*slot].load(Ordering::Acquire).is_null())
        .ok_or(HookError::SlotExhausted)?;

    let block = alloc_near(target)?;
    let cleanup_block = |block: usize| unsafe {
        VirtualFree(block as *mut c_void, 0, MEM_RELEASE);
    };

    let tramp_addr = block as u64;
    let encoded = BlockEncoder::encode(
        64,
        InstructionBlock::new(&instructions, tramp_addr),
        BlockEncoderOptions::NONE,
    )
    .map_err(|_| {
        cleanup_block(block);
        HookError::Unsupported("relocate_prologue")
    })?;
    let mut trampoline_code = encoded.code_buffer;
    emit_abs_jmp(&mut trampoline_code, target + prologue_len);
    let relay_offset = (trampoline_code.len() + 15) & !15;
    let relay_addr = block + relay_offset;
    let dispatch_addr = match abi {
        HookAbi::Int => INT_DISPATCH[slot] as usize,
        HookAbi::Float => FLOAT_DISPATCH[slot] as usize,
        HookAbi::Text => TEXT_DISPATCH[slot] as usize,
        HookAbi::FloatRet => FLOATRET_DISPATCH[slot] as usize,
    };
    let relay_len = 14usize;
    if relay_offset + relay_len > ALLOC_SIZE {
        cleanup_block(block);
        return Err(HookError::Unsupported("trampoline_too_large"));
    }
    let rel = relay_addr as i64 - (target as i64 + DETOUR_PATCH_LEN as i64);
    if rel < i32::MIN as i64 || rel > i32::MAX as i64 {
        cleanup_block(block);
        return Err(HookError::Allocation);
    }
    let rel = rel as i32;
    let mut jump = [0xE9, 0, 0, 0, 0];
    jump[1..5].copy_from_slice(&rel.to_le_bytes());

    // Write trampoline and relay before patching the target.
    unsafe {
        let dst = block as *mut u8;
        std::ptr::copy_nonoverlapping(trampoline_code.as_ptr(), dst, trampoline_code.len());
        let relay_dst = (block + relay_offset) as *mut u8;
        let mut relay_bytes = [0u8; 14];
        relay_bytes[..6].copy_from_slice(&[0xFF, 0x25, 0, 0, 0, 0]);
        relay_bytes[6..].copy_from_slice(&(dispatch_addr as u64).to_le_bytes());
        std::ptr::copy_nonoverlapping(relay_bytes.as_ptr(), relay_dst, relay_bytes.len());
    }
    crate::win::flush_instruction_cache(block, ALLOC_SIZE);

    let entry = Arc::new(HookEntry {
        target,
        slot,
        trampoline: block,
        abi,
        original: original.clone(),
        jump,
        subscribers: RwLock::new(Vec::new()),
        enabled: AtomicBool::new(true),
        installed: AtomicBool::new(true),
    });

    // Publish the slot pointer before the target can jump to the relay.
    SLOT_PTRS[slot].store(Arc::as_ptr(&entry) as *mut HookEntry, Ordering::Release);

    let mut old_protect = 0u32;
    let ok = unsafe {
        VirtualProtect(
            target as *const c_void,
            DETOUR_PATCH_LEN,
            PAGE_EXECUTE_READWRITE,
            &mut old_protect,
        )
    };
    if ok == 0 {
        SLOT_PTRS[slot].store(std::ptr::null_mut(), Ordering::Release);
        cleanup_block(block);
        return Err(HookError::Protect);
    }
    let mut updated = expected.to_le_bytes();
    updated[..DETOUR_PATCH_LEN].copy_from_slice(&jump);
    // Never publish a partially written 5-byte jump on a running engine.
    let first = unsafe { &*(target as *const AtomicU64) };
    if first
        .compare_exchange(
            expected,
            u64::from_le_bytes(updated),
            Ordering::SeqCst,
            Ordering::Acquire,
        )
        .is_err()
    {
        let mut tmp = 0;
        unsafe {
            VirtualProtect(target as *const c_void, 8, old_protect, &mut tmp);
        }
        SLOT_PTRS[slot].store(std::ptr::null_mut(), Ordering::Release);
        cleanup_block(block);
        return Err(HookError::Conflict("target_changed"));
    }
    crate::win::flush_instruction_cache(target, DETOUR_PATCH_LEN);
    let mut restore_protect = 0u32;
    let repaired = unsafe {
        VirtualProtect(
            target as *const c_void,
            DETOUR_PATCH_LEN,
            old_protect,
            &mut restore_protect,
        )
    };
    if repaired == 0 {
        // A caller may already be using the relay. Keep it alive and
        // inert even when protection restoration fails.
        entry.enabled.store(false, Ordering::Release);
        let _ = first.compare_exchange(
            u64::from_le_bytes(updated),
            expected,
            Ordering::SeqCst,
            Ordering::Acquire,
        );
        crate::win::flush_instruction_cache(target, 8);
        let _ = Arc::into_raw(entry);
        return Err(HookError::Protect);
    }
    Ok(entry)
}

fn restore_detour(entry: &HookEntry) -> Result<(), HookError> {
    let target = entry.target;
    let current = unsafe { std::slice::from_raw_parts(target as *const u8, DETOUR_PATCH_LEN) };
    if current != entry.jump {
        // Someone else changed the entry bytes after we patched them. Do not
        // blindly overwrite a third party's patch.
        return Err(HookError::RestoreConflict);
    }
    let mut old_protect = 0u32;
    let ok = unsafe {
        VirtualProtect(
            target as *const c_void,
            entry.original.len(),
            PAGE_EXECUTE_READWRITE,
            &mut old_protect,
        )
    };
    if ok == 0 {
        return Err(HookError::Protect);
    }
    unsafe {
        std::ptr::copy_nonoverlapping(
            entry.original.as_ptr(),
            target as *mut u8,
            entry.original.len(),
        );
    }
    crate::win::flush_instruction_cache(target, entry.original.len());
    let mut tmp = 0u32;
    unsafe {
        VirtualProtect(
            target as *const c_void,
            entry.original.len(),
            old_protect,
            &mut tmp,
        );
    }
    Ok(())
}

fn subscribers(entry: &HookEntry) -> Vec<Arc<dyn HookSubscriber>> {
    entry
        .subscribers
        .read()
        .map(|guard| guard.iter().map(|(_, sub)| sub.clone()).collect())
        .unwrap_or_default()
}

extern "system" fn text_slot<const SLOT: usize>(rate: f32, method: usize) -> usize {
    let ptr = SLOT_PTRS[SLOT].load(Ordering::Acquire);
    if ptr.is_null() {
        return 0;
    }
    let entry = unsafe { &*ptr };
    let original: TextFn = unsafe { std::mem::transmute(entry.trampoline) };
    if !entry.enabled.load(Ordering::Acquire) || HOOK_DEPTH.with(|d| d.get() != 0) {
        return original(rate, method);
    }
    HOOK_DEPTH.with(|d| d.set(1));
    let result = original(rate, method);
    let mut text = result;
    if result != 0 && entry.enabled.load(Ordering::Acquire) {
        for sub in subscribers(entry) {
            if let Ok(Some(value)) =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sub.text(rate, result)))
            {
                if value != 0 {
                    text = value;
                    break;
                }
            }
        }
    }
    HOOK_DEPTH.with(|d| d.set(0));
    text
}

fn call_subscribers(snapshot: &[Arc<dyn HookSubscriber>], call: &HookCall) {
    for subscriber in snapshot {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            subscriber.on_phase(call);
        }));
    }
}

fn call_int(entry: &HookEntry, args: [usize; MAX_ARGS]) -> usize {
    let trampoline: IntHookFn = unsafe { std::mem::transmute(entry.trampoline) };
    trampoline(
        args[0], args[1], args[2], args[3], args[4], args[5], args[6], args[7], args[8], args[9],
        args[10], args[11], args[12], args[13], args[14], args[15], args[16], args[17], args[18],
        args[19],
    )
}

fn dispatch_slot(slot: usize, a: [usize; MAX_ARGS]) -> usize {
    let ptr = SLOT_PTRS[slot].load(Ordering::Acquire);
    if ptr.is_null() {
        return 0;
    }
    // The entry is kept alive in KEEP_ALIVE for the process lifetime.
    let entry = unsafe { &*ptr };
    if !entry.enabled.load(Ordering::Acquire) {
        return call_int(entry, a);
    }
    let depth = HOOK_DEPTH.with(|d| d.get());
    if depth > 0 {
        // Reentrant call from a callback or the original function: execute
        // the original path without invoking subscribers again.
        return call_int(entry, a);
    }
    HOOK_DEPTH.with(|d| d.set(depth + 1));
    let snapshot = subscribers(entry);
    let enter = HookCall {
        target: entry.target,
        phase: Phase::Enter,
        args: a,
        ret: 0,
    };
    let mut scopes = Vec::new();
    for sub in &snapshot {
        if let Ok(Some(restore)) =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sub.scope(&enter)))
        {
            scopes.push(restore);
        }
    }
    // `before` observers may rewrite arguments or short-circuit the original.
    let mut call = enter;
    let mut skipped: Option<usize> = None;
    for sub in &snapshot {
        if let Ok(Some(value)) =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sub.before(&mut call)))
        {
            if skipped.is_none() {
                skipped = Some(value)
            }
        }
    }
    call_subscribers(&snapshot, &call);
    call.phase = Phase::Original;
    call_subscribers(&snapshot, &call);
    let mut ret = match skipped {
        Some(value) => value,
        None => call_int(entry, call.args),
    };
    for restore in scopes.into_iter().rev() {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(restore));
    }
    call.ret = ret;
    call.phase = Phase::Return;
    for sub in &snapshot {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sub.after(&mut call)));
    }
    ret = call.ret;
    call_subscribers(&snapshot, &call);
    HOOK_DEPTH.with(|d| d.set(depth));
    ret
}

fn dispatch_float(slot: usize, obj: usize, float: f32, i0: usize, i1: usize, i2: usize, i3: usize) -> usize {
    let ptr = SLOT_PTRS[slot].load(Ordering::Acquire);
    if ptr.is_null() {
        return 0;
    }
    let entry = unsafe { &*ptr };
    let trampoline: FloatHookFn = unsafe { std::mem::transmute(entry.trampoline) };
    if !entry.enabled.load(Ordering::Acquire) {
        return trampoline(obj, float, i0, i1, i2, i3);
    }
    let depth = HOOK_DEPTH.with(|d| d.get());
    if depth > 0 {
        return trampoline(obj, float, i0, i1, i2, i3);
    }
    HOOK_DEPTH.with(|d| d.set(depth + 1));
    let snapshot = subscribers(entry);
    let mut call = FloatCall {
        target: entry.target,
        phase: Phase::Enter,
        obj,
        float,
        ints: [i0, i1, i2, i3],
        ret: 0,
    };
    let mut skipped: Option<usize> = None;
    for sub in &snapshot {
        if let Ok(Some(value)) =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sub.before_float(&mut call)))
        {
            if skipped.is_none() {
                skipped = Some(value)
            }
        }
    }
    for sub in &snapshot {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sub.on_float(&call)));
    }
    let mut ret = match skipped {
        Some(value) => value,
        None => trampoline(
            call.obj, call.float, call.ints[0], call.ints[1], call.ints[2], call.ints[3],
        ),
    };
    call.ret = ret;
    call.phase = Phase::Return;
    for sub in &snapshot {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sub.after_float(&mut call)));
    }
    ret = call.ret;
    for sub in &snapshot {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sub.on_float(&call)));
    }
    HOOK_DEPTH.with(|d| d.set(depth));
    ret
}

macro_rules! dispatch_fns {
    ($($name:ident => $idx:expr),* $(,)?) => {
        $(
            extern "system" fn $name(
                a0: usize, a1: usize, a2: usize, a3: usize, a4: usize, a5: usize,
                a6: usize, a7: usize, a8: usize, a9: usize, a10: usize, a11: usize,
                a12: usize, a13: usize, a14: usize, a15: usize, a16: usize, a17: usize,
                a18: usize, a19: usize,
            ) -> usize {
                dispatch_slot(
                    $idx,
                    [
                        a0, a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14, a15,
                        a16, a17, a18, a19,
                    ],
                )
            }
        )*
        static INT_DISPATCH: [IntHookFn; MAX_SLOTS] = [$($name),*];
        static TEXT_DISPATCH: [TextFn; MAX_SLOTS] = [$(text_slot::<$idx>),*];
        static FLOATRET_DISPATCH: [FloatRetFn; MAX_SLOTS] = [$(floatret_slot::<$idx>),*];
    };
}

/// Float-return dispatcher: calls the original once, then lets subscribers
/// replace the `f32` result. Disabled or reentrant calls pass straight through.
extern "system" fn floatret_slot<const SLOT: usize>() -> f32 {
    let ptr = SLOT_PTRS[SLOT].load(Ordering::Acquire);
    if ptr.is_null() {
        return 0.0;
    }
    let entry = unsafe { &*ptr };
    let original: FloatRetFn = unsafe { std::mem::transmute(entry.trampoline) };
    if !entry.enabled.load(Ordering::Acquire) || HOOK_DEPTH.with(|d| d.get() != 0) {
        return original();
    }
    HOOK_DEPTH.with(|d| d.set(1));
    let value = original();
    let mut result = value;
    if entry.enabled.load(Ordering::Acquire) {
        for sub in subscribers(entry) {
            if let Ok(Some(next)) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                sub.float_ret(value)
            })) {
                result = next;
                break;
            }
        }
    }
    HOOK_DEPTH.with(|d| d.set(0));
    result
}

macro_rules! float_dispatch_fns {
    ($($name:ident => $idx:expr),* $(,)?) => {
        $(
            extern "system" fn $name(
                a0: usize, f1: f32, a2: usize, a3: usize, a4: usize, a5: usize,
            ) -> usize {
                dispatch_float($idx, a0, f1, a2, a3, a4, a5)
            }
        )*
        static FLOAT_DISPATCH: [FloatHookFn; MAX_SLOTS] = [$($name),*];
    };
}

dispatch_fns!(
    dispatch_0 => 0, dispatch_1 => 1, dispatch_2 => 2, dispatch_3 => 3,
    dispatch_4 => 4, dispatch_5 => 5, dispatch_6 => 6, dispatch_7 => 7,
    dispatch_8 => 8, dispatch_9 => 9, dispatch_10 => 10, dispatch_11 => 11,
    dispatch_12 => 12, dispatch_13 => 13, dispatch_14 => 14, dispatch_15 => 15,
    dispatch_16 => 16, dispatch_17 => 17, dispatch_18 => 18, dispatch_19 => 19,
    dispatch_20 => 20, dispatch_21 => 21, dispatch_22 => 22, dispatch_23 => 23,
    dispatch_24 => 24, dispatch_25 => 25, dispatch_26 => 26, dispatch_27 => 27,
    dispatch_28 => 28, dispatch_29 => 29, dispatch_30 => 30, dispatch_31 => 31,
    dispatch_32 => 32, dispatch_33 => 33, dispatch_34 => 34, dispatch_35 => 35,
    dispatch_36 => 36, dispatch_37 => 37, dispatch_38 => 38, dispatch_39 => 39,
    dispatch_40 => 40, dispatch_41 => 41, dispatch_42 => 42, dispatch_43 => 43,
    dispatch_44 => 44, dispatch_45 => 45, dispatch_46 => 46, dispatch_47 => 47,
    dispatch_48 => 48, dispatch_49 => 49, dispatch_50 => 50, dispatch_51 => 51,
    dispatch_52 => 52, dispatch_53 => 53, dispatch_54 => 54, dispatch_55 => 55,
    dispatch_56 => 56, dispatch_57 => 57, dispatch_58 => 58, dispatch_59 => 59,
    dispatch_60 => 60, dispatch_61 => 61, dispatch_62 => 62, dispatch_63 => 63,
);

float_dispatch_fns!(
    float_0 => 0, float_1 => 1, float_2 => 2, float_3 => 3,
    float_4 => 4, float_5 => 5, float_6 => 6, float_7 => 7,
    float_8 => 8, float_9 => 9, float_10 => 10, float_11 => 11,
    float_12 => 12, float_13 => 13, float_14 => 14, float_15 => 15,
    float_16 => 16, float_17 => 17, float_18 => 18, float_19 => 19,
    float_20 => 20, float_21 => 21, float_22 => 22, float_23 => 23,
    float_24 => 24, float_25 => 25, float_26 => 26, float_27 => 27,
    float_28 => 28, float_29 => 29, float_30 => 30, float_31 => 31,
    float_32 => 32, float_33 => 33, float_34 => 34, float_35 => 35,
    float_36 => 36, float_37 => 37, float_38 => 38, float_39 => 39,
    float_40 => 40, float_41 => 41, float_42 => 42, float_43 => 43,
    float_44 => 44, float_45 => 45, float_46 => 46, float_47 => 47,
    float_48 => 48, float_49 => 49, float_50 => 50, float_51 => 51,
    float_52 => 52, float_53 => 53, float_54 => 54, float_55 => 55,
    float_56 => 56, float_57 => 57, float_58 => 58, float_59 => 59,
    float_60 => 60, float_61 => 61, float_62 => 62, float_63 => 63,
);

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    #[inline(never)]
    extern "system" fn target_add(a: usize, b: usize, c: usize, d: usize) -> usize {
        let x = std::hint::black_box(a.wrapping_mul(7).wrapping_add(b));
        let y = std::hint::black_box(c.wrapping_mul(3) ^ d);
        std::hint::black_box(x.wrapping_add(y))
    }

    #[inline(never)]
    extern "system" fn target_multi(a: usize, b: usize, c: usize, d: usize) -> usize {
        let x = std::hint::black_box(a.wrapping_add(11));
        let y = std::hint::black_box(b.wrapping_add(22));
        std::hint::black_box(x.wrapping_add(y).wrapping_add(c).wrapping_add(d))
    }

    #[inline(never)]
    extern "system" fn target_reentry(a: usize, b: usize, c: usize, d: usize) -> usize {
        let x = std::hint::black_box(a.wrapping_mul(5));
        let y = std::hint::black_box(b.wrapping_mul(3));
        std::hint::black_box(x.wrapping_add(y).wrapping_add(c).wrapping_add(d))
    }

    #[inline(never)]
    extern "system" fn target_thread(a: usize, b: usize, c: usize, d: usize) -> usize {
        let x = std::hint::black_box(a.wrapping_mul(13));
        let y = std::hint::black_box(b.wrapping_mul(17));
        std::hint::black_box(x.wrapping_add(y).wrapping_add(c).wrapping_add(d))
    }

    #[inline(never)]
    extern "system" fn target_disabled(a: usize, b: usize, c: usize, d: usize) -> usize {
        let x = std::hint::black_box(a.wrapping_mul(19));
        let y = std::hint::black_box(b.wrapping_mul(23));
        std::hint::black_box(x.wrapping_add(y).wrapping_add(c).wrapping_add(d))
    }

    #[inline(never)]
    extern "system" fn sample_label(rate: f32, meta: usize) -> usize {
        std::hint::black_box(rate.to_bits() as usize).wrapping_add(std::hint::black_box(meta))
    }
    #[test]
    fn float_adapter_preserves_original_and_rejects_mixed_abi() {
        struct Sub;
        impl HookSubscriber for Sub {
            fn on_phase(&self, _: &HookCall) {}
            fn text(&self, rate: f32, ret: usize) -> Option<usize> {
                (rate == 0.5 && ret == 0.5f32.to_bits() as usize + 7).then_some(42)
            }
        }
        let _guard = TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let registry = HookRegistry::new();
        let addr = sample_label as *const () as usize;
        let token = registry
            .subscribe_abi(addr, Arc::new(Sub), HookAbi::Text)
            .unwrap();
        let call: TextFn = unsafe { std::mem::transmute(std::hint::black_box(addr)) };
        assert_eq!(call(0.5, 7), 42);
        assert_eq!(call(0.25, 7), 0.25f32.to_bits() as usize + 7);
        assert!(registry.subscribe(addr, Arc::new(Sub)).is_err());
        registry.unsubscribe(&token);
        assert_eq!(call(0.5, 7), 0.5f32.to_bits() as usize + 7);
        assert!(registry.restore_all())
    }

    fn as_universal(addr: usize) -> UniversalHookFn {
        let addr = std::hint::black_box(addr);
        unsafe { std::mem::transmute(addr) }
    }

    #[test]
    fn install_call_restore_and_exact_original() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let registry = HookRegistry::new();
        let addr = target_add as usize;
        let before = as_universal(addr);
        let expected = before(3, 5, 7, 11);
        let phases = Arc::new(Mutex::new(Vec::new()));
        let phases2 = phases.clone();
        let sub = Arc::new(FnSubscriber(move |call: &HookCall| {
            phases2
                .lock()
                .unwrap()
                .push((call.phase, call.args, call.ret));
        }));
        let subscription = registry.subscribe(addr, sub).unwrap();
        assert!(registry.is_installed(addr));
        let hooked = as_universal(addr);
        assert_eq!(hooked(3, 5, 7, 11), expected);
        let log = phases.lock().unwrap();
        assert_eq!(log.len(), 3);
        assert_eq!(log[0].0, Phase::Enter);
        assert_eq!(log[1].0, Phase::Original);
        assert_eq!(log[2].0, Phase::Return);
        assert_eq!(log[2].2, expected);
        assert_eq!(&log[0].1[..4], &[3, 5, 7, 11]);
        drop(log);
        // Bytes on disk were patched to E9 while installed.
        let first = unsafe { *(addr as *const u8) };
        assert_eq!(first, 0xE9);
        assert!(registry.unsubscribe(&subscription));
        assert_eq!(registry.subscriber_count(addr), 0);
        registry.uninstall(addr).unwrap();
        assert!(!registry.is_installed(addr));
        // Original bytes and behavior restored.
        assert_eq!(as_universal(addr)(3, 5, 7, 11), expected);
        // Restoring again is reported as not installed, not a panic.
        assert!(matches!(
            registry.uninstall(addr),
            Err(HookError::NotInstalled(_))
        ));
    }

    #[test]
    fn multiple_subscribers_on_one_physical_hook() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let registry = HookRegistry::new();
        let addr = target_multi as usize;
        let expected = as_universal(addr)(1, 2, 3, 4);
        let counter1 = Arc::new(AtomicUsize::new(0));
        let counter2 = Arc::new(AtomicUsize::new(0));
        let c1 = counter1.clone();
        let c2 = counter2.clone();
        let s1 = registry
            .subscribe(
                addr,
                Arc::new(FnSubscriber(move |call: &HookCall| {
                    if call.phase == Phase::Return {
                        c1.fetch_add(1, Ordering::SeqCst);
                    }
                })),
            )
            .unwrap();
        let s2 = registry
            .subscribe(
                addr,
                Arc::new(FnSubscriber(move |call: &HookCall| {
                    if call.phase == Phase::Enter {
                        c2.fetch_add(1, Ordering::SeqCst);
                    }
                })),
            )
            .unwrap();
        assert_eq!(registry.subscriber_count(addr), 2);
        assert_eq!(as_universal(addr)(1, 2, 3, 4), expected);
        assert_eq!(counter1.load(Ordering::SeqCst), 1);
        assert_eq!(counter2.load(Ordering::SeqCst), 1);
        assert!(registry.unsubscribe(&s1));
        assert_eq!(as_universal(addr)(1, 2, 3, 4), expected);
        assert_eq!(counter1.load(Ordering::SeqCst), 1);
        assert_eq!(counter2.load(Ordering::SeqCst), 2);
        assert!(registry.unsubscribe(&s2));
        registry.restore_all();
    }

    #[test]
    fn reentrant_call_passes_through_without_duplicate_callbacks() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let registry = HookRegistry::new();
        let addr = target_reentry as usize;
        let expected = as_universal(addr)(2, 4, 6, 8);
        let original_calls = Arc::new(AtomicUsize::new(0));
        let callback_calls = Arc::new(AtomicUsize::new(0));
        let orig = original_calls.clone();
        let cb = callback_calls.clone();
        let reentered = Arc::new(AtomicBool::new(false));
        let re_flag = reentered.clone();
        let _sub = registry
            .subscribe(
                addr,
                Arc::new(FnSubscriber(move |call: &HookCall| {
                    if call.phase == Phase::Return {
                        orig.fetch_add(1, Ordering::SeqCst);
                    }
                    if call.phase == Phase::Enter && !re_flag.swap(true, Ordering::SeqCst) {
                        cb.fetch_add(1, Ordering::SeqCst);
                        // Re-enter the same hooked target from inside the callback.
                        let nested = as_universal(addr)(
                            call.args[0],
                            call.args[1],
                            call.args[2],
                            call.args[3],
                        );
                        assert_eq!(nested, expected);
                    }
                })),
            )
            .unwrap();
        assert_eq!(as_universal(addr)(2, 4, 6, 8), expected);
        assert_eq!(callback_calls.load(Ordering::SeqCst), 1);
        assert_eq!(original_calls.load(Ordering::SeqCst), 1);
        registry.restore_all();
    }

    #[test]
    fn subscriber_panic_is_isolated() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let registry = HookRegistry::new();
        let addr = target_disabled as usize;
        let expected = as_universal(addr)(9, 8, 7, 6);
        let after = Arc::new(AtomicUsize::new(0));
        let after2 = after.clone();
        let _s1 = registry
            .subscribe(
                addr,
                Arc::new(FnSubscriber(|_call: &HookCall| {
                    panic!("subscriber panic must not cross FFI");
                })),
            )
            .unwrap();
        let _s2 = registry
            .subscribe(
                addr,
                Arc::new(FnSubscriber(move |call: &HookCall| {
                    if call.phase == Phase::Return {
                        after2.fetch_add(1, Ordering::SeqCst);
                    }
                })),
            )
            .unwrap();
        assert_eq!(as_universal(addr)(9, 8, 7, 6), expected);
        assert_eq!(after.load(Ordering::SeqCst), 1);
        registry.restore_all();
    }

    #[test]
    fn disabled_dispatch_keeps_original_path() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let registry = HookRegistry::new();
        let addr = target_disabled as usize;
        let expected = as_universal(addr)(4, 3, 2, 1);
        let calls = Arc::new(AtomicUsize::new(0));
        let calls2 = calls.clone();
        let _s = registry
            .subscribe(
                addr,
                Arc::new(FnSubscriber(move |_call: &HookCall| {
                    calls2.fetch_add(1, Ordering::SeqCst);
                })),
            )
            .unwrap();
        registry.set_dispatch_enabled(false);
        assert_eq!(as_universal(addr)(4, 3, 2, 1), expected);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        registry.set_dispatch_enabled(true);
        assert_eq!(as_universal(addr)(4, 3, 2, 1), expected);
        assert_eq!(calls.load(Ordering::SeqCst), 3);
        registry.restore_all();
    }

    #[test]
    fn concurrent_calls_are_thread_safe() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let registry = HookRegistry::new();
        let addr = target_thread as usize;
        let expected = as_universal(addr)(7, 9, 11, 13);
        let returns = Arc::new(AtomicUsize::new(0));
        let ret2 = returns.clone();
        let _s = registry
            .subscribe(
                addr,
                Arc::new(FnSubscriber(move |call: &HookCall| {
                    if call.phase == Phase::Return && call.ret == expected {
                        ret2.fetch_add(1, Ordering::SeqCst);
                    }
                })),
            )
            .unwrap();
        let mut threads = Vec::new();
        for _ in 0..8 {
            threads.push(std::thread::spawn(move || {
                let f = as_universal(addr);
                for _ in 0..200 {
                    assert_eq!(f(7, 9, 11, 13), expected);
                }
            }));
        }
        for thread in threads {
            thread.join().unwrap();
        }
        assert_eq!(returns.load(Ordering::SeqCst), 8 * 200);
        registry.restore_all();
    }

    #[test]
    fn rejects_third_party_occupation_and_unknown_bytes() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let registry = HookRegistry::new();
        // Allocate a deterministic executable page for synthetic checks.
        let page = unsafe {
            VirtualAlloc(
                std::ptr::null(),
                0x1000,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_EXECUTE_READWRITE,
            )
        };
        assert!(!page.is_null());
        let addr = page as usize;
        // int3 occupancy
        unsafe { *(addr as *mut u8) = 0xCC };
        let err = registry.install(addr).unwrap_err();
        assert!(matches!(err, HookError::Conflict("int3")), "{err:?}");
        // External jmp: destination in a different allocation (heap).
        let other = Box::new([0u8; 16]);
        let other_addr = other.as_ptr() as usize;
        unsafe {
            *(addr as *mut u8) = 0xE9;
            let rel = (other_addr as i64 - (addr as i64 + 5)) as i32;
            std::ptr::copy_nonoverlapping(rel.to_le_bytes().as_ptr(), (addr + 1) as *mut u8, 4);
        }
        let err = registry.install(addr).unwrap_err();
        assert!(
            matches!(err, HookError::Conflict("external_relative_jump")),
            "{err:?}"
        );
        // Too-short prologue (xor eax,eax; ret)
        unsafe {
            std::ptr::copy_nonoverlapping([0x31, 0xC0, 0xC3].as_ptr(), addr as *mut u8, 3);
        }
        let err = registry.install(addr).unwrap_err();
        assert!(matches!(err, HookError::Prologue(_)), "{err:?}");
        // Unknown/invalid opcode bytes
        unsafe {
            std::ptr::copy_nonoverlapping(
                [0x06, 0x06, 0x06, 0x06, 0x06].as_ptr(),
                addr as *mut u8,
                5,
            );
        }
        let err = registry.install(addr).unwrap_err();
        assert!(
            matches!(err, HookError::Conflict("unknown_bytes")),
            "{err:?}"
        );
        unsafe {
            VirtualFree(page, 0, MEM_RELEASE);
        }
        drop(other);
        // Null / non-executable targets.
        assert!(matches!(registry.install(0), Err(HookError::NullTarget)));
        let stack = &registry as *const _ as usize;
        assert!(matches!(
            registry.install(stack),
            Err(HookError::NotExecutable)
        ));
    }

    static SIX_CALLS: AtomicUsize = AtomicUsize::new(0);

    #[inline(never)]
    extern "system" fn target_six(
        a0: usize,
        a1: usize,
        a2: usize,
        a3: usize,
        a4: usize,
        a5: usize,
    ) -> usize {
        SIX_CALLS.fetch_add(1, Ordering::SeqCst);
        std::hint::black_box(a0)
            .wrapping_add(std::hint::black_box(a1).wrapping_mul(2))
            .wrapping_add(std::hint::black_box(a2).wrapping_mul(3))
            .wrapping_add(std::hint::black_box(a3).wrapping_mul(4))
            .wrapping_add(std::hint::black_box(a4).wrapping_mul(5))
            .wrapping_add(std::hint::black_box(a5).wrapping_mul(6))
    }

    #[inline(never)]
    extern "system" fn target_float(
        this: usize,
        prob: f32,
        a2: usize,
        a3: usize,
        a4: usize,
        a5: usize,
    ) -> usize {
        std::hint::black_box(this)
            .wrapping_add((prob * 100.0) as usize)
            .wrapping_add(std::hint::black_box(a2).wrapping_mul(2))
            .wrapping_add(std::hint::black_box(a3).wrapping_mul(3))
            .wrapping_add(std::hint::black_box(a4).wrapping_mul(4))
            .wrapping_add(std::hint::black_box(a5).wrapping_mul(5))
    }

    struct Mutate(usize);

    impl HookSubscriber for Mutate {
        fn before(&self, call: &mut HookCall) -> Option<usize> {
            if call.phase == Phase::Enter {
                call.args[self.0] = call.args[self.0].wrapping_add(1000);
            }
            None
        }
        fn after(&self, call: &mut HookCall) {
            call.ret = call.ret.wrapping_add(7);
        }
        fn on_phase(&self, _: &HookCall) {}
    }

    struct Short(usize);

    impl HookSubscriber for Short {
        fn before(&self, call: &mut HookCall) -> Option<usize> {
            Some(call.args[0].wrapping_add(self.0))
        }
        fn on_phase(&self, _: &HookCall) {}
    }

    struct FloatSub;

    impl HookSubscriber for FloatSub {
        fn before_float(&self, call: &mut FloatCall) -> Option<usize> {
            if call.obj == 1 {
                call.float = 2.0;
                None
            } else {
                Some(42)
            }
        }
        fn after_float(&self, call: &mut FloatCall) {
            call.ret = call.ret.wrapping_mul(2)
        }
        fn on_phase(&self, _: &HookCall) {}
    }

    #[test]
    fn extra_stack_arguments_argument_rewrite_and_return_override() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let registry = HookRegistry::new();
        let addr = target_six as usize;
        type SixFn = extern "system" fn(usize, usize, usize, usize, usize, usize) -> usize;
        let call: SixFn = unsafe { std::mem::transmute(std::hint::black_box(addr)) };
        let expected = 1 + 4 + 9 + 16 + 25 + 36;
        assert_eq!(call(1, 2, 3, 4, 5, 6), expected);
        SIX_CALLS.store(0, Ordering::SeqCst);
        let token = registry
            .subscribe(addr, Arc::new(Mutate(1)))
            .unwrap();
        // Argument 1 is rewritten to 1002, then the original adds 7 to the result.
        let rewritten = 1 + 1002 * 2 + 9 + 16 + 25 + 36 + 7;
        assert_eq!(call(1, 2, 3, 4, 5, 6), rewritten);
        assert_eq!(SIX_CALLS.load(Ordering::SeqCst), 1);
        registry.unsubscribe(&token);
        // A second subscriber short-circuits the original entirely.
        let _short = registry.subscribe(addr, Arc::new(Short(500))).unwrap();
        assert_eq!(call(1, 2, 3, 4, 5, 6), 501);
        assert_eq!(SIX_CALLS.load(Ordering::SeqCst), 1);
        registry.unsubscribe(&_short);
        assert_eq!(call(1, 2, 3, 4, 5, 6), expected);
        assert!(registry.restore_all());
    }

    #[test]
    fn float_argument_adapter_rewrites_and_restores() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let registry = HookRegistry::new();
        let addr = target_float as usize;
        let call: FloatHookFn = unsafe { std::mem::transmute(std::hint::black_box(addr)) };
        assert_eq!(call(1, 0.5, 2, 3, 4, 5), 1 + 50 + 4 + 9 + 16 + 25);
        // Mixing ABIs on one target is rejected.
        assert_eq!(
            registry.install_abi(addr, HookAbi::Int),
            Ok(())
        );
        assert!(matches!(
            registry.install_abi(addr, HookAbi::Float),
            Err(HookError::Conflict("abi_mismatch"))
        ));
        registry.restore_all();
        let token = registry
            .subscribe_abi(addr, Arc::new(FloatSub), HookAbi::Float)
            .unwrap();
        // obj == 1: float 0.5 is rewritten to 2.0, original sees the new value and
        // the return is doubled by `after_float`.
        assert_eq!(call(1, 0.5, 2, 3, 4, 5), (1 + 200 + 4 + 9 + 16 + 25) * 2);
        // obj != 1: short-circuit, original skipped, still doubled.
        assert_eq!(call(9, 0.5, 2, 3, 4, 5), 84);
        registry.unsubscribe(&token);
        assert_eq!(call(1, 0.5, 2, 3, 4, 5), 1 + 50 + 4 + 9 + 16 + 25);
        assert!(registry.restore_all());
    }

    #[inline(never)]
    extern "system" fn target_ratio() -> f32 {
        std::hint::black_box(0.25f32)
    }

    struct RatioSub;

    impl HookSubscriber for RatioSub {
        fn float_ret(&self, original: f32) -> Option<f32> {
            (original > 0.0).then_some(0.75)
        }
        fn on_phase(&self, _: &HookCall) {}
    }

    #[test]
    fn float_return_adapter_overrides_and_restores() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let registry = HookRegistry::new();
        let addr = target_ratio as usize;
        let call: extern "system" fn() -> f32 =
            unsafe { std::mem::transmute(std::hint::black_box(addr)) };
        assert!((call() - 0.25).abs() < 1e-6);
        // Mixing with the integer ABI on the same target is rejected.
        assert_eq!(registry.install_abi(addr, HookAbi::Int), Ok(()));
        assert!(matches!(
            registry.install_abi(addr, HookAbi::FloatRet),
            Err(HookError::Conflict("abi_mismatch"))
        ));
        registry.restore_all();
        let token = registry
            .subscribe_abi(addr, Arc::new(RatioSub), HookAbi::FloatRet)
            .unwrap();
        assert!((call() - 0.75).abs() < 1e-6);
        registry.unsubscribe(&token);
        assert!((call() - 0.25).abs() < 1e-6);
        assert!(registry.restore_all());
    }

    #[test]
    fn named_export_subscribe_validates_lookup_and_conflicts() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let registry = HookRegistry::new();
        let fake = |name: &str| match name {
            "RawInput_GetMouseSynthetic" => Some(target_ratio as usize),
            _ => None,
        };
        // Unknown export names are rejected with a stable code.
        let missing = registry
            .subscribe_named(fake, "RawInput_Missing", Arc::new(RatioSub), HookAbi::FloatRet)
            .unwrap_err();
        assert!(matches!(missing, HookError::Export("export_not_found")));
        assert_eq!(missing.code(), "export_not_found");
        let token = registry
            .subscribe_named(
                fake,
                "RawInput_GetMouseSynthetic",
                Arc::new(RatioSub),
                HookAbi::FloatRet,
            )
            .unwrap();
        // Another registry sees the target as occupied rather than
        // overwriting it.
        let other = HookRegistry::new();
        let conflict = other
            .subscribe_named(
                fake,
                "RawInput_GetMouseSynthetic",
                Arc::new(RatioSub),
                HookAbi::FloatRet,
            )
            .unwrap_err();
        assert!(matches!(conflict, HookError::AlreadyInstalled(_)));
        assert_eq!(conflict.code(), "hook_already_installed");
        registry.unsubscribe(&token);
        assert!(registry.restore_all());
        // Real module resolution reports missing modules/exports soundly.
        assert_eq!(
            crate::win::module_export("definitely_not_loaded_123.dll", "X"),
            Err("module_not_loaded")
        );
    }

    #[inline(never)]
    extern "system" fn target_eighteen(
        a0: usize,
        a1: usize,
        a2: usize,
        a3: usize,
        a4: usize,
        a5: usize,
        a6: usize,
        a7: usize,
        a8: usize,
        a9: usize,
        a10: usize,
        a11: usize,
        a12: usize,
        a13: usize,
        a14: usize,
        a15: usize,
        a16: usize,
        a17: usize,
    ) -> usize {
        // Distinct weights so every stack slot must be forwarded intact.
        std::hint::black_box(
            a0.wrapping_mul(3)
                .wrapping_add(a1.wrapping_mul(5))
                .wrapping_add(a2.wrapping_mul(7))
                .wrapping_add(a3.wrapping_mul(11))
                .wrapping_add(a4.wrapping_mul(13))
                .wrapping_add(a5.wrapping_mul(17))
                .wrapping_add(a6.wrapping_mul(19))
                .wrapping_add(a7.wrapping_mul(23))
                .wrapping_add(a8.wrapping_mul(29))
                .wrapping_add(a9.wrapping_mul(31))
                .wrapping_add(a10.wrapping_mul(37))
                .wrapping_add(a11.wrapping_mul(41))
                .wrapping_add(a12.wrapping_mul(43))
                .wrapping_add(a13.wrapping_mul(47))
                .wrapping_add(a14.wrapping_mul(53))
                .wrapping_add(a15.wrapping_mul(59))
                .wrapping_add(a16.wrapping_mul(61))
                .wrapping_add(a17.wrapping_mul(67)),
        )
    }

    #[test]
    fn wide_argument_forwarding_keeps_all_stack_slots() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        type WideFn = extern "system" fn(
            usize,
            usize,
            usize,
            usize,
            usize,
            usize,
            usize,
            usize,
            usize,
            usize,
            usize,
            usize,
            usize,
            usize,
            usize,
            usize,
            usize,
            usize,
        ) -> usize;
        let addr = target_eighteen as usize;
        let call: WideFn = unsafe { std::mem::transmute(std::hint::black_box(addr)) };
        let args: [usize; 18] = std::array::from_fn(|i| i + 1);
        let weights = [
            3usize, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47, 53, 59, 61, 67,
        ];
        let expected: usize = args
            .iter()
            .zip(weights)
            .fold(0usize, |acc, (a, w)| acc.wrapping_add(a.wrapping_mul(w)));
        assert_eq!(call(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18), expected);
        let registry = HookRegistry::new();
        let token = registry
            .subscribe(addr, Arc::new(Mutate(0)))
            .unwrap();
        // Argument 0 is rewritten; the trampoline must still receive all 18.
        let rewritten: usize = (1 + 1000) * 3
            + 2 * 5
            + 3 * 7
            + 4 * 11
            + 5 * 13
            + 6 * 17
            + 7 * 19
            + 8 * 23
            + 9 * 29
            + 10 * 31
            + 11 * 37
            + 12 * 41
            + 13 * 43
            + 14 * 47
            + 15 * 53
            + 16 * 59
            + 17 * 61
            + 18 * 67;
        assert_eq!(
            call(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18),
            rewritten + 7
        );
        registry.unsubscribe(&token);
        assert!(registry.restore_all());
    }

    #[test]
    fn detects_takeover_during_restore() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let registry = HookRegistry::new();
        let addr = target_add as usize;
        registry.install(addr).unwrap();
        // Simulate a third party changing our patched entry bytes.
        let mut old = 0u32;
        unsafe {
            VirtualProtect(addr as *const c_void, 1, PAGE_EXECUTE_READWRITE, &mut old);
            *(addr as *mut u8) = 0xCC;
        }
        let err = registry.uninstall(addr).unwrap_err();
        assert!(matches!(err, HookError::RestoreConflict));
        unsafe {
            let mut tmp = 0u32;
            VirtualProtect(addr as *const c_void, 1, old, &mut tmp);
        }
        // Cleanup: the registry still considers the hook installed; restoring
        // will fail, which is why callers must report restore_incomplete.
        // Do not leave the target patched for other tests.
        let original_entry = KEEP_ALIVE
            .get()
            .unwrap()
            .lock()
            .unwrap()
            .iter()
            .find(|e| e.target == addr)
            .cloned()
            .unwrap();
        unsafe {
            VirtualProtect(
                addr as *const c_void,
                original_entry.original.len(),
                PAGE_EXECUTE_READWRITE,
                &mut old,
            );
            std::ptr::copy_nonoverlapping(
                original_entry.original.as_ptr(),
                addr as *mut u8,
                original_entry.original.len(),
            );
            let mut tmp = 0u32;
            VirtualProtect(
                addr as *const c_void,
                original_entry.original.len(),
                old,
                &mut tmp,
            );
        }
        if let Ok(mut guard) = ACTIVE_TARGETS.get().unwrap().lock() {
            guard.remove(&addr);
        }
    }
}
