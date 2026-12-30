use super::Dispatch;
use crate::hooks::{Abi, Call, Phase, MAX_ARGS};
use std::{
    arch::global_asm,
    mem::MaybeUninit,
    panic::{catch_unwind, AssertUnwindSafe},
    ptr,
};

// The per-target stub passes Dispatch in r10 without touching argument slots.
// Entry frame: 32 bytes shadow, four GP slots, four XMM slots, eight padding.
// Original stack slot 4 is at new RSP + 104 + 40. Return bits in both banks.
// The second frame is the original's shadow + 16 stack slots + output pointer.
// Both frames are 16-byte aligned at CALL and touch only volatile registers.
global_asm!(r#"
.text
.p2align 4
.globl neo_hook_enter
.seh_proc neo_hook_enter
neo_hook_enter:
    sub rsp, 104
    .seh_stackalloc 104
    .seh_endprologue
    mov [rsp+32], rcx
    mov [rsp+40], rdx
    mov [rsp+48], r8
    mov [rsp+56], r9
    movq [rsp+64], xmm0
    movq [rsp+72], xmm1
    movq [rsp+80], xmm2
    movq [rsp+88], xmm3
    mov rcx, r10
    lea rdx, [rsp+32]
    lea r8, [rsp+144]
    call {dispatch}
    movq xmm0, rax
    add rsp, 104
    ret
.seh_endproc

.p2align 4
.globl neo_hook_invoke
.seh_proc neo_hook_invoke
neo_hook_invoke:
    sub rsp, 168
    .seh_stackalloc 168
    .seh_endprologue
    mov [rsp+160], r8
    mov r11, rcx
    mov r10, rdx
    mov eax, 32
2:
    movdqu xmm4, [r10+rax]
    movdqu [rsp+rax], xmm4
    add eax, 16
    cmp eax, 160
    jb 2b
    mov rcx, [r10]
    mov rdx, [r10+8]
    mov r8, [r10+16]
    mov r9, [r10+24]
    movq xmm0, rcx
    movq xmm1, rdx
    movq xmm2, r8
    movq xmm3, r9
    call r11
    mov r10, [rsp+160]
    mov [r10], rax
    movq [r10+8], xmm0
    add rsp, 168
    ret
.seh_endproc
"#, dispatch = sym dispatch);

unsafe extern "system" {
    pub(super) fn neo_hook_enter();
    fn neo_hook_invoke(entry: usize, args: *const u64, output: *mut u64);
}

fn bank(abi: Abi) -> usize {
    usize::from(matches!(abi, Abi::F32 | Abi::F64))
}

fn notify(data: &Dispatch, call: &mut Call<'_>) {
    let saved = call.clone();
    if catch_unwind(AssertUnwindSafe(|| (data.callback)(call))).is_err() {
        *call = saved;
    }
}

// SAFETY: called only from neo_hook_enter with the gate-protected Dispatch,
// saved argument banks and the caller's actual stack slots. Read exactly the
// defined low bytes. Win64 does not initialize the remainder of a narrow slot.
unsafe extern "system" fn dispatch(data: &Dispatch, regs: *const u64, stack: *const u64) -> u64 {
    let target = &data.target;
    let mut call = Call {
        target,
        args: [0; MAX_ARGS],
        phase: Phase::Before,
        skipped: false,
        result: None,
    };
    for (i, &abi) in target.args.iter().enumerate() {
        // SAFETY: Target::new certifies this exact physical signature.
        unsafe {
            let src = if i < 4 {
                regs.add(i + 4 * bank(abi))
            } else {
                stack.add(i - 4)
            };
            ptr::copy_nonoverlapping(
                src.cast::<u8>(),
                ptr::addr_of_mut!(call.args[i]).cast(),
                abi.width(),
            );
        }
    }
    notify(data, &mut call);
    if !call.skipped {
        let mut output = MaybeUninit::<[u64; 2]>::uninit();
        // SAFETY: trampoline matches the target, all twenty input slots are
        // initialized and the result buffer has space for RAX and XMM0.
        unsafe {
            neo_hook_invoke(
                data.trampoline,
                call.args.as_ptr(),
                output.as_mut_ptr().cast(),
            );
            if let Some(abi) = target.returns {
                let mut raw = 0u64;
                let src = output.as_ptr().cast::<u64>().add(bank(abi));
                ptr::copy_nonoverlapping(
                    src.cast::<u8>(),
                    ptr::addr_of_mut!(raw).cast(),
                    abi.width(),
                );
                call.result = Some(raw);
            }
        }
    }
    call.phase = Phase::After;
    notify(data, &mut call);
    call.result.unwrap_or_default()
}
