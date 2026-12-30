//! Private Win64 leaves called only by this synchronous test.
use super::*;
use crate::hooks::{Abi, PatchGate, PatchGuard, Target};

std::arch::global_asm!(
    r#"
.text
.macro control_leaf name, result
.p2align 4
.globl \name
\name:
mov eax, \result
ret
.endm
control_leaf c7_roll, 1
control_leaf c7_tick, 0
control_leaf c7_add, 0
control_leaf c7_enemy, 0
control_leaf c7_abno, 0
control_leaf c7_remain, 8
control_leaf c7_can, 0
control_leaf c7_model_can, 0
control_leaf c7_activate, 0
control_leaf c7_part, 0
control_leaf c7_player, 0
.p2align 4
.globl c7_hp
c7_hp:
mov eax, 0
mov eax, edx
ret
"#
);

unsafe extern "system" {
    fn c7_hp(
        stat: usize,
        hp: i32,
        src: i32,
        time: i32,
        attacker: usize,
        action: usize,
        coin: usize,
        keyword: i32,
        disable: u8,
        ignore: u8,
    ) -> i32;
    fn c7_part(
        stat: usize,
        hp: i32,
        src: i32,
        time: i32,
        attacker: usize,
        action: usize,
        coin: usize,
        keyword: i32,
        disable: u8,
        ignore: u8,
    ) -> i32;
    fn c7_player(
        stat: usize,
        hp: i32,
        src: i32,
        time: i32,
        attacker: usize,
        action: usize,
        coin: usize,
        keyword: i32,
        disable: u8,
        ignore: u8,
    ) -> i32;
    fn c7_roll(coin: usize, prob: f32, action: usize) -> u8;
    fn c7_tick(stage: usize, time: f32);
    fn c7_add(unit: usize, time: i32);
    fn c7_enemy(unit: usize, time: i32);
    fn c7_abno(unit: usize, time: i32);
    fn c7_remain(manager: usize, total: u8) -> i32;
    fn c7_can(manager: usize) -> u8;
    fn c7_model_can(model: usize) -> u8;
    fn c7_activate(manager: usize, level: i32, id: i32);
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
    let hp = &[P, I32, I32, I32, P, P, P, I32, I8, I8];
    let (addr, args, ret): (*const (), &[Abi], _) = match m.0.get() {
        4 => (c7_roll as *const (), &[P, F32, P], Some(I8)),
        14 => (c7_hp as *const (), hp, Some(I32)),
        15 => (c7_part as *const (), hp, Some(I32)),
        16 => (c7_player as *const (), hp, Some(I32)),
        21 => (c7_tick as *const (), &[P, F32], None),
        22 => (c7_add as *const (), &[P, I32], None),
        23 => (c7_enemy as *const (), &[P, I32], None),
        24 => (c7_abno as *const (), &[P, I32], None),
        25 => (c7_remain as *const (), &[P, I8], Some(I32)),
        26 => (c7_can as *const (), &[P], Some(I8)),
        27 => (c7_model_can as *const (), &[P], Some(I8)),
        28 => (c7_activate as *const (), &[P, I32, I32], None),
        _ => return Err(Error::MethodNotFound),
    };
    // SAFETY: matching signatures above, no callers outside this test.
    unsafe { Target::new(nz(addr as usize), args, ret, Arc::new(Gate)) }
}

#[test]
fn toggles_share_entries_and_restore_and_pause_cancels_pending() {
    let rt = Arc::new(Game::default());
    let mut f = features(rt.clone());
    let mut opts = Options::default();
    let hit = |attacker| unsafe { c7_hp(4, 16, 0, 0, attacker, 5, 0, 2268, 0, 0) };
    let roll = || unsafe { c7_roll(3, 0.4, 0) };
    let face = || enum_number(Class(nz(5)), rt.read(instance(3, 3)).unwrap()).unwrap();
    let tick = || unsafe { c7_tick(1, 0.02) };
    f.action(&Action::M13 { value: 20 }).unwrap();
    assert_eq!(receipt(&f, ModId::M13).hits, 0);
    assert_eq!(receipt(&f, ModId::M13).value, Some(20.into()));
    opts.mods.lethal_damage = true;
    opts.mods.max_sanity = true;
    opts.mods.coin_face = CoinFace::Heads;
    opts.mods.preserve_saplings = true;
    f.configure(&opts).unwrap();
    f.configure(&opts).unwrap();
    f.action(&Action::M13 { value: 7 }).unwrap();
    assert_eq!(hit(11), 16);
    assert_eq!(hit(10), 7);
    assert_eq!(hit(10), 0);
    assert_eq!(receipt(&f, ModId::M13).hits, 1);
    assert_eq!(receipt(&f, ModId::M13).value, Some(7.into()));
    assert_eq!(receipt(&f, ModId::M14).hits, 1);
    tick();
    assert_eq!(rt.mp.load(Ordering::Relaxed), 37);
    assert_eq!(receipt(&f, ModId::A12).hits, 1);
    assert_eq!(roll(), 1);
    assert_eq!(face(), 1);
    opts.mods.coin_face = CoinFace::Tails;
    opts.mods.kill_on_spawn = true;
    opts.mods.max_sanity = false;
    f.configure(&opts).unwrap();
    assert_eq!(roll(), 1);
    assert_eq!(face(), 2);
    rt.mp.store(-15, Ordering::Relaxed);
    unsafe {
        c7_add(10, 0);
        c7_add(11, 0);
        c7_enemy(11, 0);
        assert_eq!(c7_remain(2, 0), 2);
        assert_eq!(c7_can(2), 1);
        assert_eq!(c7_model_can(23), 1);
        c7_activate(2, 1, 1);
    }
    assert_eq!(rt.read(instance(9, 23)), Ok(count(0)));
    assert_eq!(receipt(&f, ModId::M16).error, None);
    assert_eq!(*rt.dead.lock().unwrap(), [12]);
    std::thread::sleep(Duration::from_millis(210));
    tick();
    tick();
    assert_eq!(*rt.dead.lock().unwrap(), [12, 11]);
    assert_eq!(rt.mp.load(Ordering::Relaxed), -15);
    assert_eq!(receipt(&f, ModId::M15).hits, 1);
    f.configure(&Options::default()).unwrap();
    assert_eq!(face(), 1);
    assert_eq!(hit(10), 16);
    assert_eq!(rt.read(instance(9, 23)), Ok(count(3)));
    assert_eq!(rt.read(instance(6, 2)), Ok(reference_value(30)));
    assert_eq!(unsafe { c7_remain(2, 1) }, 8);
    assert_eq!(unsafe { c7_can(2) }, 0);
    f.action(&Action::M13 { value: 0 }).unwrap();
    f.stop().unwrap();
    f.stop().unwrap();
    assert_eq!(receipt(&f, ModId::M13).value, None);
    f.configure(&Options::default()).unwrap();
    assert_eq!(hit(10), 16);
}
