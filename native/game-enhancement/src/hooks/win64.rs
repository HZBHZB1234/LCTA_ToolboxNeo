//! Only current-process code covered by a Target safety contract is eligible.
mod bridge;
#[cfg(test)]
mod tests;

use super::{Callback, Error, Installation, Result, Target};
use iced_x86::{
    BlockEncoder, BlockEncoderOptions, Code, Decoder, DecoderOptions, FlowControl, Instruction,
    InstructionBlock,
};
use std::{collections::BTreeMap, mem, ptr, sync::Mutex};
use windows_sys::Win32::System::{
    Diagnostics::Debug::FlushInstructionCache, Memory::*, Threading::GetCurrentProcess,
};

const PAGE: usize = 4096;
const JMP: usize = 5;
const TRAMPOLINE: usize = 32;
// Serialize protection changes even when two registries share a code page.
static RANGES: Mutex<BTreeMap<usize, usize>> = Mutex::new(BTreeMap::new());

struct Dispatch {
    target: Target,
    callback: Box<Callback>,
    trampoline: usize,
}

struct Page(usize);

impl Page {
    fn near(address: usize) -> Result<Self> {
        // Walk free regions at allocation granularity within rel32 reach.
        const GRANULARITY: usize = 65536;
        let base = address & !(GRANULARITY - 1);
        for step in 1..=0x7000 {
            let delta = step * GRANULARITY;
            for candidate in [base + delta, base.saturating_sub(delta)] {
                if candidate == 0 {
                    continue;
                }
                // SAFETY: VirtualAlloc never replaces an existing mapping.
                let page = unsafe {
                    VirtualAlloc(
                        candidate as _,
                        PAGE,
                        MEM_RESERVE | MEM_COMMIT,
                        PAGE_READWRITE,
                    )
                };
                if !page.is_null() {
                    return Ok(Self(page as usize));
                }
            }
        }
        Err(Error::HookFailed)
    }

    fn publish(&self, data: &Dispatch, instructions: &[Instruction]) -> Result<()> {
        let block = InstructionBlock::new(instructions, data.trampoline as u64);
        let encoded = BlockEncoder::encode(64, block, BlockEncoderOptions::NONE)
            .map_err(|_| Error::AbiUnsupported)?
            .code_buffer;
        if encoded.len() > PAGE - TRAMPOLINE {
            return Err(Error::AbiUnsupported);
        }
        let mut stub = vec![0x49, 0xba]; // mov r10, Dispatch
        stub.extend_from_slice(&(ptr::from_ref(data) as usize).to_le_bytes());
        stub.extend_from_slice(&[0x49, 0xbb]); // mov r11, bridge
        stub.extend_from_slice(&(bridge::neo_hook_enter as *const () as usize).to_le_bytes());
        stub.extend_from_slice(&[0x41, 0xff, 0xe3]); // jmp r11

        // SAFETY: our private page is writable, the two slices are disjoint,
        // and no entry redirects here until the page is executable.
        unsafe {
            ptr::copy_nonoverlapping(stub.as_ptr(), self.0 as _, stub.len());
            ptr::copy_nonoverlapping(encoded.as_ptr(), data.trampoline as _, encoded.len());
            let mut old = 0;
            if VirtualProtect(self.0 as _, PAGE, PAGE_EXECUTE_READ, &mut old) == 0
                || FlushInstructionCache(GetCurrentProcess(), self.0 as _, PAGE) == 0
            {
                return Err(Error::HookFailed);
            }
        }
        Ok(())
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        // SAFETY: uniquely owned allocation, unreachable by any active detour.
        unsafe {
            VirtualFree(self.0 as _, 0, MEM_RELEASE);
        }
    }
}

fn prologue(address: usize) -> Result<(Vec<u8>, Vec<Instruction>)> {
    let mut bytes = [0u8; JMP + 14];
    let mut info = MEMORY_BASIC_INFORMATION::default();
    // SAFETY: the caller holds the target gate. Query before copying and
    // never read beyond a committed readable executable region.
    let len = unsafe {
        if VirtualQuery(address as _, &mut info, mem::size_of_val(&info)) == 0
            || info.State != MEM_COMMIT
            || info.Protect & (PAGE_EXECUTE_READ | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY)
                == 0
            || info.Protect & PAGE_GUARD != 0
        {
            return Err(Error::AbiUnsupported);
        }
        let len = bytes
            .len()
            .min(info.BaseAddress as usize + info.RegionSize - address);
        ptr::copy_nonoverlapping(address as _, bytes.as_mut_ptr(), len);
        len
    };
    let mut decoder = Decoder::with_ip(64, &bytes[..len], address as u64, DecoderOptions::NONE);
    let mut instructions = Vec::new();
    while decoder.position() < JMP {
        let op = decoder.decode();
        if op.is_invalid() {
            return Err(Error::AbiUnsupported);
        }
        // Never follow a pre-existing detour or decode beyond a control transfer.
        if op.flow_control() != FlowControl::Next {
            return Err(Error::HookConflict);
        }
        instructions.push(op);
    }
    let n = decoder.position();
    let tail = Instruction::with_branch(Code::Jmp_rel32_64, (address + n) as u64)
        .map_err(|_| Error::AbiUnsupported)?;
    instructions.push(tail);
    Ok((bytes[..n].to_vec(), instructions))
}

struct LiveCode {
    dispatch: Box<Dispatch>,
    _page: Page,
}

pub(super) struct Patch {
    code: Option<LiveCode>,
    original: Vec<u8>,
    installed: Vec<u8>,
    protection: u32,
}

impl Patch {
    pub(super) fn install(target: Target, callback: Box<Callback>) -> Result<Installation> {
        let gate = target.gate.clone();
        let _guard = gate.enter()?;
        let mut ranges = RANGES.lock().unwrap();
        let address = target.address.get();
        let (original, instructions) = prologue(address)?;
        let end = address + original.len();
        if ranges
            .range(..end)
            .next_back()
            .is_some_and(|(_, &last)| last > address)
        {
            return Err(Error::HookConflict);
        }
        let page = Page::near(address)?;
        let dispatch = Box::new(Dispatch {
            target,
            callback,
            trampoline: page.0 + TRAMPOLINE,
        });
        page.publish(&dispatch, &instructions)?;
        let offset = i32::try_from(page.0 as isize - (address + JMP) as isize)
            .map_err(|_| Error::AbiUnsupported)?;
        let mut installed = vec![0x90; original.len()];
        installed[0] = 0xe9;
        installed[1..JMP].copy_from_slice(&offset.to_le_bytes());
        let mut protection = 0;
        let result = replace(address, &original, &installed, &mut protection);
        let code = LiveCode {
            dispatch,
            _page: page,
        };
        if let Err(err) = result {
            // A failed post-write cache/protection check still needs rollback.
            if protection == 0 || replace(address, &installed, &original, &mut protection).is_ok() {
                return Err(err);
            }
        }
        ranges.insert(address, end);
        let patch = Self {
            code: Some(code),
            original,
            installed,
            protection,
        };
        Ok(match result {
            Ok(()) => Installation::Active(patch),
            Err(_) => Installation::PendingRestore(patch),
        })
    }

    pub(super) fn restore(&mut self) -> Result<()> {
        if let Some(code) = &self.code {
            let target = &code.dispatch.target;
            let _guard = target.gate.enter().map_err(|_| Error::RestoreIncomplete)?;
            let mut ranges = RANGES.lock().unwrap();
            let address = target.address.get();
            replace(
                address,
                &self.installed,
                &self.original,
                &mut self.protection,
            )
            .map_err(|_| Error::RestoreIncomplete)?;
            ranges.remove(&address);
        }
        self.code = None;
        Ok(())
    }
}

impl Drop for Patch {
    fn drop(&mut self) {
        if self.restore().is_err() {
            // Foreign bytes may still chain to us. Never free live executable
            // memory or its callback. Explicit stop reports this to the owner.
            mem::forget(self.code.take());
        }
    }
}

// Caller holds both the gate and RANGES. Record the original protection even
// when flushing fails, so cleanup can retry without losing ownership.
fn replace(address: usize, expected: &[u8], next: &[u8], protection: &mut u32) -> Result<()> {
    let n = next.len();
    let mut old = 0;
    // SAFETY: prologue established this readable extent, the gate keeps
    // the mapping live and quiescent. Overwrite only bytes we still own.
    unsafe {
        let current = std::slice::from_raw_parts(address as *const u8, n);
        if current != expected && !(*protection != 0 && current == next) {
            return Err(Error::HookConflict);
        }
        if VirtualProtect(address as _, n, PAGE_EXECUTE_READWRITE, &mut old) == 0 {
            return Err(Error::HookFailed);
        }
        if *protection == 0 {
            *protection = old;
        }
        ptr::copy_nonoverlapping(next.as_ptr(), address as _, n);
        let flushed = FlushInstructionCache(GetCurrentProcess(), address as _, n);
        if VirtualProtect(address as _, n, *protection, &mut old) == 0
            || flushed == 0
            || std::slice::from_raw_parts(address as *const u8, n) != next
        {
            return Err(Error::RestoreIncomplete);
        }
    }
    Ok(())
}
