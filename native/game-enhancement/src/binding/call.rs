//! Minimal Win64 indirect-call bridge for `CallMode::Direct`.
//!
//! The binding builds a positional slot array: slot `i` is written into both
//! integer register `i` and XMM register `i` for `i < 4` (only the bank the
//! declared type uses matters) and to the corresponding stack slot for
//! `i >= 4`. Results come back from RAX and XMM0.
use std::arch::global_asm;
use std::ptr;

pub const MAX_SLOTS: usize = 20;

global_asm!(
    r#"
.text
.p2align 4
.globl neo_binding_call
.seh_proc neo_binding_call
neo_binding_call:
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
"#
);

unsafe extern "system" {
    fn neo_binding_call(entry: usize, slots: *const u64, output: *mut u64);
}

/// Calls `entry` with up to 20 positional Win64 slots and returns RAX and
/// XMM0 bits. # Safety: the caller must have verified the physical signature,
/// slot layout and executable entry address; `entry` must not unwind.
pub unsafe fn invoke(entry: usize, slots: &[u64; MAX_SLOTS]) -> [u64; 2] {
    let mut output = [0u64; 2];
    unsafe {
        neo_binding_call(entry, slots.as_ptr(), output.as_mut_ptr());
    }
    output
}

/// Pack a little-endian integer/struct value of width 1/2/4/8 into one slot.
pub fn pack_bytes(bytes: &[u8]) -> Option<u64> {
    if !matches!(bytes.len(), 1 | 2 | 4 | 8) {
        return None;
    }
    let mut padded = [0u8; 8];
    padded[..bytes.len()].copy_from_slice(bytes);
    Some(u64::from_le_bytes(padded))
}

#[allow(dead_code)]
pub fn null_check(ptr: usize) -> bool {
    ptr != 0 && !ptr::null_mut::<u8>().eq(&(ptr as *mut u8))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_small_integers() {
        assert_eq!(pack_bytes(&[0x34]), Some(0x34));
        assert_eq!(pack_bytes(&[0x34, 0x12]), Some(0x1234));
        assert_eq!(pack_bytes(&[1, 2, 3, 4]), Some(0x04030201));
        assert_eq!(pack_bytes(&[1, 2, 3, 4, 5, 6, 7, 8]), Some(0x0807060504030201));
        assert_eq!(pack_bytes(&[]), None);
        assert_eq!(pack_bytes(&[0; 3]), None);
    }
}
