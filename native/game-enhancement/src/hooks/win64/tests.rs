use super::*;
use crate::hooks::*;
use neo_game_enhancement::DisplayId;
use std::{arch::global_asm, sync::Arc};

// Each entry belongs exclusively to one test. No other thread calls it.
global_asm!(
    r#"
.text
.globl neo_test_sum, neo_test_mixed, neo_test_float, neo_test_write, neo_test_ptr
.globl neo_test_pod, neo_test_short, neo_test_long, neo_test_break
.globl neo_test_restore
.p2align 4
neo_test_sum:
    lea rax, [rcx+rdx]
    add rax, r8
    add rax, r9
    mov ecx, 40
2:
    add rax, [rsp+rcx]
    add ecx, 8
    cmp ecx, 168
    jb 2b
    ret
neo_test_mixed:
    addsd xmm1, [rsp+40]
    cvtsi2sd xmm0, rcx
    addsd xmm0, xmm1
    cvtss2sd xmm2, xmm2
    addsd xmm0, xmm2
    cvtsi2sd xmm3, r9
    addsd xmm0, xmm3
    ret
neo_test_float:
    addss xmm0, [rip+neo_test_one]
    ret
neo_test_one:
    .long 0x3f800000
neo_test_write:
    mov qword ptr [rcx], 42
    ret
neo_test_ptr:
    mov rax, rcx
    nop
    nop
    ret
neo_test_pod:
    lea eax, [rcx+1]
    nop
    nop
    ret
neo_test_short:
    .byte 0xeb, 0, 0x90, 0x90, 0x90, 0xc3
neo_test_long:
    .byte 0xe9, 0, 0, 0, 0, 0xc3
neo_test_break:
    .byte 0xcc, 0x90, 0x90, 0x90, 0x90, 0xc3
neo_test_restore:
    .byte 0x90, 0x90, 0x90, 0x90, 0x90, 0xc3
"#
);

#[derive(Debug, PartialEq)]
#[repr(C)]
struct Pod(u16, u16);

unsafe extern "system" {
    fn neo_test_sum(
        a: u64,
        b: u64,
        c: u64,
        d: u64,
        e: u64,
        f: u64,
        g: u64,
        h: u64,
        i: u64,
        j: u64,
        k: u64,
        l: u64,
        m: u64,
        n: u64,
        o: u64,
        p: u64,
        q: u64,
        r: u64,
        s: u64,
        t: u64,
    ) -> u64;
    fn neo_test_mixed(a: u64, b: f64, c: f32, d: u64, e: f64) -> f64;
    fn neo_test_float(a: f32) -> f32;
    fn neo_test_write(p: *mut u64);
    fn neo_test_ptr(p: *const u64) -> *const u64;
    fn neo_test_pod(p: Pod) -> Pod;
    fn neo_test_short();
    fn neo_test_long();
    fn neo_test_break();
    fn neo_test_restore();
}

struct Exclusive;
impl PatchGuard for Exclusive {}
impl PatchGate for Exclusive {
    fn enter(&self) -> Result<Box<dyn PatchGuard + '_>> {
        Ok(Box::new(Exclusive))
    }
}
fn target(addr: *const (), args: &[Abi], ret: Option<Abi>) -> Target {
    // SAFETY: all callers use the private, single-test entries defined above.
    unsafe {
        Target::new(
            NonZeroUsize::new(addr as usize).unwrap(),
            args,
            ret,
            Arc::new(Exclusive),
        )
        .unwrap()
    }
}
const OWNER: FeatureId = FeatureId::Display(DisplayId::E01);

#[test]
fn restore_refuses_foreign_bytes_and_retains_ownership_for_retry() {
    let mut hooks = HookRegistry::default();
    let addr = neo_test_restore as *const ();
    // SAFETY: this isolated zero-argument entry is never executed while patched.
    let id = unsafe {
        hooks
            .install(OWNER, target(addr, &[], None), |_| {})
            .unwrap()
    };
    let installed = hooks.patches[&id].1.installed.clone();
    let mut foreign = installed.clone();
    foreign[0] = 0xcc;
    let change = |from: &[u8], to: &[u8]| {
        let _lock = RANGES.lock().unwrap();
        replace(addr as usize, from, to, &mut 0).unwrap();
    };
    change(&installed, &foreign);
    assert_eq!(hooks.uninstall(OWNER, id), Err(Error::RestoreIncomplete));
    assert!(hooks.patches.contains_key(&id));
    change(&foreign, &installed);
    hooks.restore(OWNER).unwrap();
    assert!(hooks.patches.is_empty());
    assert_eq!(prologue(addr as usize).unwrap().0, [0x90; 5]);
}

#[test]
fn twenty_integers_rewrite_both_ends_and_restore() {
    let addr = neo_test_sum as *const ();
    let sum = || {
        // SAFETY: physical signature matches the assembly sum.
        unsafe {
            neo_test_sum(
                1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20,
            )
        }
    };
    let mut hooks = HookRegistry::default();
    let signature = || target(addr, &[Abi::I64; 20], Some(Abi::I64));
    let original = prologue(addr as usize).unwrap().0;
    assert_eq!(sum(), 210);
    // SAFETY: independent integer-only target, valid in each phase.
    let id = unsafe {
        hooks
            .install(OWNER, signature(), |call| match call.phase() {
                Phase::Before => {
                    call.set_arg(0, 10).unwrap();
                    call.set_arg(19, call.args()[19] * 2).unwrap();
                }
                Phase::After => call.set_result(Some(call.result().unwrap() + 1)).unwrap(),
            })
            .unwrap()
    };
    assert_eq!(sum(), 240);
    // SAFETY: exact same target, no argument mutations.
    assert_eq!(
        unsafe { hooks.install(OWNER, signature(), |_| {}) },
        Err(Error::HookConflict)
    );
    assert_eq!(
        hooks.uninstall(FeatureId::Display(DisplayId::E02), id),
        Err(Error::HookConflict)
    );
    hooks.uninstall(OWNER, id).unwrap();
    hooks.uninstall(OWNER, id).unwrap();
    assert_eq!(sum(), 210);
    assert_eq!(prologue(addr as usize).unwrap().0, original);
}

#[test]
fn mixed_xmm_stack_float_and_rip_relative() {
    let mut hooks = HookRegistry::default();
    use Abi::*;
    // SAFETY: signatures match the private math functions. Only floats change.
    unsafe {
        let a = target(neo_test_mixed as _, &[I64, F64, F32, I64, F64], Some(F64));
        hooks
            .install(OWNER, a, |c| {
                if c.phase() == Phase::Before {
                    c.set_arg(1, (f64::from_bits(c.args()[1]) * 2.).to_bits())
                        .unwrap();
                    c.set_arg(4, 10f64.to_bits()).unwrap();
                }
            })
            .unwrap();
        hooks
            .install(OWNER, target(neo_test_float as _, &[F32], Some(F32)), |c| {
                if let Some(raw) = c.result() {
                    c.set_result(Some((f32::from_bits(raw as u32) * 2.).to_bits() as u64))
                        .unwrap();
                }
            })
            .unwrap();
        assert_eq!(neo_test_mixed(1, 2.5, 0.25, 4, 5.), 20.25);
        assert_eq!(neo_test_float(2.5), 7.);
        hooks.restore(OWNER).unwrap();
        assert_eq!(neo_test_float(2.5), 3.5);
    }
}

#[test]
fn skip_void_and_override_pod_and_pointer() {
    let mut hooks = HookRegistry::default();
    let mut n = 1u64;
    // SAFETY: valid stack pointer, POD contains exactly four initialized bytes.
    unsafe {
        hooks
            .install(
                OWNER,
                target(neo_test_write as _, &[Abi::Pointer], None),
                |c| {
                    if c.phase() == Phase::Before {
                        c.set_result(None).unwrap();
                    }
                },
            )
            .unwrap();
        hooks
            .install(
                OWNER,
                target(neo_test_pod as _, &[Abi::Pod4], Some(Abi::Pod4)),
                |c| {
                    if c.phase() == Phase::Before {
                        c.set_arg(0, c.args()[0] + 2).unwrap();
                    }
                },
            )
            .unwrap();
        hooks
            .install(
                OWNER,
                target(neo_test_ptr as _, &[Abi::Pointer], Some(Abi::Pointer)),
                |c| {
                    if c.phase() == Phase::Before {
                        c.set_result(Some(7)).unwrap();
                    } else if c.skipped() && c.result() == Some(7) {
                        c.set_result(Some(0)).unwrap();
                    }
                },
            )
            .unwrap();
        neo_test_write(&mut n);
        assert_eq!(n, 1);
        assert!(neo_test_ptr(&n).is_null());
        assert_eq!(neo_test_pod(Pod(2, 4)), Pod(5, 4));
        hooks.restore(OWNER).unwrap();
        neo_test_write(&mut n);
        assert_eq!(n, 42);
        assert_eq!(neo_test_ptr(&n), &n as *const u64);
    }
}

#[test]
fn reject_preoccupied_entries() {
    let mut hooks = HookRegistry::default();
    for addr in [
        neo_test_short as *const (),
        neo_test_long as _,
        neo_test_break as _,
    ] {
        // SAFETY: isolated, zero-argument entries. Never invoked.
        assert_eq!(
            unsafe { hooks.install(OWNER, target(addr, &[], None), |_| {}) },
            Err(Error::HookConflict)
        );
    }
}
