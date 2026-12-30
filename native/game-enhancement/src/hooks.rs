//! In-process, opt-in Win64 instrumentation. Only the binding can certify an
//! entry point, its physical ABI and a safe point for patching it.
use crate::runtime::{Error, Result};
use neo_game_enhancement::FeatureId;
use std::{collections::BTreeMap, num::NonZeroUsize, sync::Arc};

#[cfg(all(windows, target_arch = "x86_64", target_env = "msvc"))]
mod win64;
#[cfg(all(windows, target_arch = "x86_64", target_env = "msvc"))]
use win64::Patch;

pub const MAX_ARGS: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Abi {
    I8,
    I16,
    I32,
    I64,
    Pointer,
    F32,
    F64,
    Pod1,
    Pod2,
    Pod4,
    Pod8,
}

impl Abi {
    fn width(self) -> usize {
        match self {
            Self::I8 | Self::Pod1 => 1,
            Self::I16 | Self::Pod2 => 2,
            Self::I32 | Self::Pod4 | Self::F32 => 4,
            _ => 8,
        }
    }
    fn truncate(self, raw: u64) -> u64 {
        raw & (u64::MAX >> (64 - self.width() * 8))
    }
}

/// The binding must keep all callers out until this guard is dropped, and
/// drain active callbacks before returning it. No implicit thread suspension.
pub trait PatchGuard {}
pub trait PatchGate: Send + Sync {
    fn enter(&self) -> Result<Box<dyn PatchGuard + '_>>;
}

pub struct Target {
    address: NonZeroUsize,
    args: Box<[Abi]>,
    returns: Option<Abi>,
    gate: Arc<dyn PatchGate>,
}

impl Target {
    /// # Safety
    /// The address must be a live local Win64 function with exactly this
    /// physical signature and no interior entries into its prologue. No
    /// unwinding, variadics, hidden results or uninitialized POD bytes.
    /// The gate must enforce exclusion on install and removal for its lifetime.
    pub unsafe fn new(
        address: NonZeroUsize,
        args: &[Abi],
        returns: Option<Abi>,
        gate: Arc<dyn PatchGate>,
    ) -> Result<Self> {
        if args.len() > MAX_ARGS {
            return Err(Error::AbiUnsupported);
        }
        Ok(Self {
            address,
            args: args.into(),
            returns,
            gate,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Before,
    After,
}

/// Low bits contain the value in its native representation. Use to_bits and
/// from_bits for float slots. None denotes void or a still pending result.
#[derive(Clone)]
pub struct Call<'a> {
    target: &'a Target,
    args: [u64; MAX_ARGS],
    phase: Phase,
    skipped: bool,
    result: Option<u64>,
}

impl Call<'_> {
    pub fn phase(&self) -> Phase {
        self.phase
    }
    pub fn args(&self) -> &[u64] {
        &self.args[..self.target.args.len()]
    }
    pub fn skipped(&self) -> bool {
        self.skipped
    }
    pub fn result(&self) -> Option<u64> {
        self.result
    }
    pub fn set_arg(&mut self, index: usize, value: u64) -> Result<()> {
        if self.phase != Phase::Before {
            return Err(Error::InvalidArgument);
        }
        let abi = self.target.args.get(index).ok_or(Error::InvalidArgument)?;
        self.args[index] = abi.truncate(value);
        Ok(())
    }
    /// Before: skip the original. After: override the result.
    pub fn set_result(&mut self, value: Option<u64>) -> Result<()> {
        self.result = match (self.target.returns, value) {
            (None, None) => None,
            (Some(abi), Some(raw)) => Some(abi.truncate(raw)),
            _ => return Err(Error::AbiUnsupported),
        };
        if self.phase == Phase::Before {
            self.skipped = true;
        }
        Ok(())
    }
}

type Callback = dyn Fn(&mut Call<'_>) + Send + Sync;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Subscription(u64);

#[derive(Default)]
pub struct HookRegistry {
    patches: BTreeMap<Subscription, (FeatureId, Patch)>,
}

enum Installation {
    Active(Patch),
    PendingRestore(Patch),
}

impl HookRegistry {
    /// # Safety
    /// The callback must preserve the foreign function's invariants, including
    /// pointer lifetimes, valid argument/result values and effects of skipping.
    pub unsafe fn install(
        &mut self,
        owner: FeatureId,
        target: Target,
        callback: impl Fn(&mut Call<'_>) + Send + Sync + 'static,
    ) -> Result<Subscription> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = Subscription(NEXT.fetch_add(1, Ordering::Relaxed));
        match Patch::install(target, Box::new(callback))? {
            Installation::Active(patch) => {
                self.patches.insert(id, (owner, patch));
                Ok(id)
            }
            Installation::PendingRestore(patch) => {
                self.patches.insert(id, (owner, patch));
                Err(Error::RestoreIncomplete)
            }
        }
    }

    pub fn uninstall(&mut self, owner: FeatureId, id: Subscription) -> Result<()> {
        let Some((actual, patch)) = self.patches.get_mut(&id) else {
            return Ok(());
        };
        if owner != *actual {
            return Err(Error::HookConflict);
        }
        patch.restore()?;
        self.patches.remove(&id);
        Ok(())
    }

    pub fn restore(&mut self, owner: FeatureId) -> Result<()> {
        let mut result = Ok(());
        self.patches.retain(|_, (actual, patch)| {
            if *actual != owner {
                return true;
            }
            if patch.restore().is_err() {
                result = Err(Error::RestoreIncomplete);
                true
            } else {
                false
            }
        });
        result
    }
}

#[cfg(not(all(windows, target_arch = "x86_64", target_env = "msvc")))]
struct Patch;
#[cfg(not(all(windows, target_arch = "x86_64", target_env = "msvc")))]
impl Patch {
    fn install(_: Target, _: Box<Callback>) -> Result<Installation> {
        Err(Error::AbiUnsupported)
    }
    fn restore(&mut self) -> Result<()> {
        Err(Error::AbiUnsupported)
    }
}
