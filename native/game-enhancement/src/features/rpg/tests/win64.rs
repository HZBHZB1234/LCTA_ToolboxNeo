//! Isolated local leaves. The test is the only caller for their lifetime.
use super::*;
use crate::hooks::{Abi, PatchGate, PatchGuard, Target};

std::arch::global_asm!(
    r#"
.text
.p2align 4
.globl c9_resolve
c9_resolve:
mov eax, 0
mov eax, ecx
ret
.p2align 4
.globl c9_artifact
c9_artifact:
mov eax, 7
ret
.p2align 4
.globl c9_process
c9_process:
mov eax, 0
ret
"#
);

unsafe extern "system" {
    fn c9_resolve(base: i32, inherit: u8, context: usize) -> i32;
    fn c9_artifact(manager: usize) -> i32;
    fn c9_process(player: usize, delta: f32);
}

struct Gate;
impl PatchGuard for Gate {}
impl PatchGate for Gate {
    fn enter(&self) -> Result<Box<dyn PatchGuard + '_>> {
        Ok(Box::new(Gate))
    }
}

pub(super) fn target(m: Method) -> Result<Target> {
    use Abi::{Pointer as P, F32, I32, I8};
    let (addr, args, ret): (*const (), &[Abi], _) = match m.0.get() {
        12 => (c9_process as *const (), &[P, F32], None),
        14 => (c9_resolve as *const (), &[I32, I8, P], Some(I32)),
        15 => (c9_artifact as *const (), &[P], Some(I32)),
        _ => return Err(Error::MethodNotFound),
    };
    // SAFETY: signatures above, each function used by one synchronous test.
    unsafe { Target::new(nz(addr as usize), args, ret, Arc::new(Gate)) }
}

#[test]
fn bonus_uses_exactly_one_channel_and_uninstalls() {
    let game = Arc::new(Game::default());
    let mut f = setup(game.clone());
    let mut opts = Options::default();
    let attack = || unsafe { (c9_resolve(10, 0, 1), c9_artifact(1)) };
    opts.mods.rpg_attack_bonus = enabled(5);
    f.configure(&opts).unwrap();
    f.configure(&opts).unwrap();
    assert_eq!(attack(), (15, 7));
    opts.mods.rpg_attack_bonus = enabled(0);
    f.configure(&opts).unwrap();
    assert_eq!(attack(), (10, 7));
    assert_eq!(receipt(&f, ModId::M21).hits, 1);
    f.configure(&Options::default()).unwrap();
    game.0.lock().unwrap().fallback = true;
    opts.mods.rpg_attack_bonus = enabled(9);
    f.configure(&opts).unwrap();
    assert_eq!(attack(), (10, 16));
    assert!(receipt(&f, ModId::M21)
        .message
        .unwrap()
        .contains("method_not_found"));
    f.stop().unwrap();
    assert_eq!(attack(), (10, 7));
}

#[test]
fn speed_waits_reapplies_and_restores_on_stop_and_disable() {
    let game = Arc::new(Game::default());
    let mut f = setup(game.clone());
    let mut opts = Options::default();
    let process = |id| unsafe { c9_process(id, 0.01) };
    opts.mods.rpg_move_speed = enabled(175);
    game.0.lock().unwrap().fail_speed = true;
    assert_eq!(f.configure(&opts), Err(Error::InvokeFailed));
    game.0.lock().unwrap().fail_speed = false;
    process(3);
    assert_eq!(game.0.lock().unwrap().speed_writes, 0);
    game.0.lock().unwrap().player = 0;
    f.configure(&opts).unwrap();
    assert!(receipt(&f, ModId::M24).message.unwrap().contains("等待"));
    game.0.lock().unwrap().player = 3;
    process(3);
    process(3);
    f.configure(&opts).unwrap();
    assert_eq!(game.0.lock().unwrap().speed_writes, 1);
    assert_eq!(game.0.lock().unwrap().speed[0], 1.75);
    game.0.lock().unwrap().speed[0] = 1.0;
    process(3);
    assert_eq!(game.0.lock().unwrap().speed[0], 1.75);
    game.0.lock().unwrap().player = 4;
    game.0.lock().unwrap().fail_speed = true;
    process(4);
    assert_eq!(
        receipt(&f, ModId::M24).error.as_deref(),
        Some("invoke_failed")
    );
    game.0.lock().unwrap().fail_speed = false;
    process(4);
    assert_eq!(receipt(&f, ModId::M24).error, None);
    assert_eq!(receipt(&f, ModId::M24).hits, 3);
    assert_eq!(game.0.lock().unwrap().speed[1], 1.75);
    opts.mods.rpg_move_speed = enabled(2000);
    f.configure(&opts).unwrap();
    assert_eq!(game.0.lock().unwrap().speed[1], 20.0);
    f.configure(&Options::default()).unwrap();
    process(4);
    assert_eq!(game.0.lock().unwrap().speed[1], 1.0);
    assert_eq!(receipt(&f, ModId::M24).value, Some(100.into()));
    f.configure(&opts).unwrap();
    game.0.lock().unwrap().fail_speed = true;
    assert_eq!(f.stop(), Err(Error::RestoreIncomplete));
    game.0.lock().unwrap().fail_speed = false;
    f.stop().unwrap();
    process(4);
    assert_eq!(game.0.lock().unwrap().speed[1], 1.0);
}
