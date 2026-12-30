//! The only targets in this test are these private, synchronous test functions.
use super::*;
use crate::hooks::{Abi, PatchGate, PatchGuard, Target};

std::arch::global_asm!(
    r#"
.text
.p2align 4
.globl c10_round
c10_round:
mov eax, 0
ret
.p2align 4
.globl c10_tick
c10_tick:
mov eax, 1
ret
.p2align 4
.globl c10_confirm
c10_confirm:
mov eax, 2
ret
.p2align 4
.globl c10_skin
c10_skin:
mov eax, 0
test edx, edx
sete al
ret
"#
);

unsafe extern "system" {
    fn c10_round(sin: usize);
    fn c10_tick(ui: usize);
    fn c10_confirm(stage: usize);
    fn c10_skin(user: usize, id: i32) -> u8;
}

struct Gate;
impl PatchGuard for Gate {}
impl PatchGate for Gate {
    fn enter(&self) -> Result<Box<dyn PatchGuard + '_>> {
        Ok(Box::new(Gate))
    }
}

pub(super) fn target(m: Method) -> Result<Target> {
    use Abi::{Pointer as P, I32, I8};
    let (address, args, ret): (*const (), &[Abi], _) = match m.0.get() {
        5 => (c10_confirm as *const (), &[P], None),
        13 => (c10_round as *const (), &[P], None),
        14 => (c10_tick as *const (), &[P], None),
        15 => (c10_skin as *const (), &[P, I32], Some(I8)),
        _ => return Err(Error::MethodNotFound),
    };
    // SAFETY: sentinels with exact signatures, used only by the single test below.
    unsafe { Target::new(nz(address as usize), args, ret, Arc::new(Gate)) }
}

#[test]
fn sharing_swaps_scene_cancellation_and_uninstall() {
    let game = Arc::<Game>::default();
    let mut f = setup(game.clone());
    let mut opts = Options::default();
    opts.mods.auto_battle = true;
    opts.mods.unlock_skins = true;
    opts.mods.auto_submit = NumberOption {
        enabled: true,
        value: 0,
    };
    opts.mods.auto_target = true;
    let tick = || unsafe { c10_tick(3) };
    let arm = || unsafe { c10_round(6) };
    let confirm = || unsafe { c10_confirm(1) };
    let skin = |n| unsafe { c10_skin(8, n) };
    let reset = |round, selected| {
        *game.0.lock().unwrap() = Data {
            round,
            selected,
            phase: 11,
            ..Default::default()
        };
    };
    assert_eq!(skin(1), 0);
    f.configure(&opts).unwrap();
    f.configure(&opts).unwrap();
    assert_eq!((skin(-1), skin(0), skin(5)), (1, 1, 1));
    assert_eq!(receipt(&f, ModId::M25).hits, 3);
    reset(1, false);
    arm();
    arm();
    tick();
    tick();
    assert_eq!(
        game.0.lock().unwrap().log,
        ["win", "target", "target", "submit"]
    );
    for id in [ModId::M18, ModId::A29, ModId::A30] {
        assert_eq!(receipt(&f, id).hits, 1);
    }
    opts.mods.auto_battle = false;
    opts.mods.unlock_skins = false;
    f.configure(&opts).unwrap();
    assert_eq!(skin(1), 0);
    reset(2, true);
    tick();
    assert_eq!(game.0.lock().unwrap().log, ["target", "target", "submit"]);
    reset(3, true);
    f.action(&Action::A31 {}).unwrap();
    game.0.lock().unwrap().phase = 11;
    tick();
    assert_eq!(game.0.lock().unwrap().log, ["submit"]);
    opts.mods.auto_submit.enabled = false;
    f.configure(&opts).unwrap();
    reset(4, true);
    tick();
    confirm();
    assert_eq!(game.0.lock().unwrap().log, ["target", "target"]);
    opts.mods.auto_target = false;
    opts.mods.auto_submit.enabled = true;
    f.configure(&opts).unwrap();
    reset(5, true);
    confirm();
    tick();
    assert_eq!(game.0.lock().unwrap().log, ["submit"]);
    opts.mods.auto_battle = true;
    opts.mods.auto_submit.enabled = false;
    f.configure(&opts).unwrap();
    reset(6, false);
    arm();
    f.events().emit(Event::BattleExited);
    tick();
    assert!(game.0.lock().unwrap().log.is_empty());
    arm();
    tick();
    assert_eq!(game.0.lock().unwrap().log, ["win", "submit"]);
    reset(7, false);
    arm();
    f.stop().unwrap();
    f.stop().unwrap();
    tick();
    arm();
    confirm();
    assert!(game.0.lock().unwrap().log.is_empty());
    f.configure(&opts).unwrap();
    tick();
    assert!(game.0.lock().unwrap().log.is_empty());
    arm();
    tick();
    assert_eq!(game.0.lock().unwrap().log, ["win", "submit"]);
}
