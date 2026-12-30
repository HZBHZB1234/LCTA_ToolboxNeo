//! Private MS x64 leaf functions. Only one test owns and calls these.
use super::*;
use crate::hooks::{Abi, PatchGate, PatchGuard};

std::arch::global_asm!(
    r#"
.text
.macro neo_leaf name
.p2align 4
.globl \name
\name:
mov eax, 7
.endm

neo_leaf neo_mod_hp
mov eax, edx
ret
neo_leaf neo_mod_die
mov [rdx], eax
ret
neo_leaf neo_mod_instant
ret
neo_leaf neo_mod_ignore
ret
neo_leaf neo_mod_mp
mov eax, [rcx]
mov [rcx], edx
sub eax, edx
ret
neo_leaf neo_mod_clash
mov eax, r8d
ret
neo_leaf neo_mod_preview
mov eax, r8d
ret
neo_leaf neo_mod_coin
ret
neo_leaf neo_mod_expected_coin
ret
neo_leaf neo_mod_render
ret
"#
);

unsafe extern "system" {
    fn neo_mod_render();
    fn neo_mod_hp(
        unit: usize,
        hp: i32,
        src: i32,
        time: i32,
        killer: usize,
        action: usize,
        coin: usize,
        keyword: i32,
        a: u8,
        b: u8,
        c: u8,
    ) -> i32;
    fn neo_mod_die(
        unit: usize,
        flag: *mut i32,
        action: usize,
        coin: usize,
        src: i32,
        keyword: i32,
        time: i32,
    );
    fn neo_mod_instant(unit: usize, src: i32, time: i32, killer: usize, action: usize);
    fn neo_mod_ignore(unit: usize, src: i32, time: i32, killer: usize, action: usize);
    fn neo_mod_mp(unit: *mut i32, mp: i32) -> i32;
    fn neo_mod_clash(
        unit: usize,
        action: usize,
        base: i32,
        other: usize,
        result: i32,
        count: i32,
    ) -> i32;
    fn neo_mod_preview(unit: usize, action: usize, base: i32, other: usize, result: i32) -> i32;
    fn neo_mod_coin(unit: usize, action: usize, other: usize, coin: usize) -> i32;
    fn neo_mod_expected_coin(
        unit: usize,
        action: usize,
        coin: usize,
        roll: i32,
        target: usize,
    ) -> i32;
}

struct Gate;
impl PatchGuard for Gate {}
impl PatchGate for Gate {
    fn enter(&self) -> Result<Box<dyn PatchGuard + '_>> {
        Ok(Box::new(Gate))
    }
}

pub(super) fn target(method: Method) -> Result<Target> {
    use Abi::{Pointer as P, I32, I8};
    let (address, args, ret): (*const (), &[Abi], _) = match method.0.get() {
        11 => (neo_mod_mp as *const (), &[P, I32], Some(I32)),
        23 => (neo_mod_render as *const (), &[], None),
        13 => (
            neo_mod_hp as *const (),
            &[P, I32, I32, I32, P, P, P, I32, I8, I8, I8],
            Some(I32),
        ),
        14 => (neo_mod_die as *const (), &[P, P, P, P, I32, I32, I32], None),
        15 => (neo_mod_instant as *const (), &[P, I32, I32, P, P], None),
        16 => (neo_mod_ignore as *const (), &[P, I32, I32, P, P], None),
        17 => (
            neo_mod_clash as *const (),
            &[P, P, I32, P, I32, I32],
            Some(I32),
        ),
        18 => (
            neo_mod_preview as *const (),
            &[P, P, I32, P, I32],
            Some(I32),
        ),
        19 => (neo_mod_coin as *const (), &[P, P, P, P], Some(I32)),
        20 => (
            neo_mod_expected_coin as *const (),
            &[P, P, P, I32, P],
            Some(I32),
        ),
        _ => return Err(Error::MethodNotFound),
    };
    // SAFETY: the only caller is the synchronous test below. Each leaf has
    // a private, straight-line prologue and the indicated Win64 signature.
    unsafe { Target::new(nz(address as usize), args, ret, Arc::new(Gate)) }
}

pub(super) fn change_mp(rt: &Battle, index: usize, value: i32) -> i32 {
    // SAFETY: this cell belongs to the test, with no concurrent accesses.
    unsafe { neo_mod_mp(rt.mp[index].as_ptr(), value) }
}

#[test]
fn shared_hp_ownership_guards_sp_commands_and_both_adders() {
    let rt = Arc::new(Battle {
        hooks: true,
        ..Default::default()
    });
    let mut f = features(rt.clone());
    let ally = rt.ally(0).0.get();
    let enemy = 2;
    let mut options = Options::default();
    options.mods.speed = enabled(2000);
    options.mods.damage_dealt = enabled(200);
    options.mods.damage_taken = enabled(50);
    options.mods.protect_hp = true;
    options.mods.protect_sp = true;
    options.mods.clash_bonus = enabled(-8);
    options.mods.coin_bonus = enabled(12);
    f.configure(&options).unwrap();
    f.configure(&options).unwrap();
    // SAFETY: private no-argument tick runs on this test's thread.
    unsafe { neo_mod_render() };
    assert_eq!(rt.time_scale.load(Ordering::Relaxed), 10f32.to_bits());
    rt.time_scale.store(0.75f32.to_bits(), Ordering::Relaxed);
    unsafe { neo_mod_render() };
    assert_eq!(
        receipt(&f, ModId::M02).error.as_deref(),
        Some("time_conflict")
    );

    // SAFETY: hp and the adders never dereference these opaque test
    // identities. The only write in Die is through the test's local flag.
    let hp = |unit, value, source, attacker, action| unsafe {
        neo_mod_hp(unit, value, source, 39, attacker, action, 0, 2268, 0, 0, 0)
    };
    let die = |unit, source| {
        let mut flag = 0;
        unsafe { neo_mod_die(unit, &mut flag, 0, 0, source, 2268, 39) };
        flag
    };
    assert_eq!(hp(enemy, 20, 0, ally, 9), 10);
    assert_eq!(hp(enemy, 20, 0, enemy, 0), 20);
    assert_eq!(hp(enemy, 20, 0, 0, 0), 20);
    assert_eq!(hp(enemy, 35, 0, ally, 0), 35);
    assert_eq!(hp(ally, 20, 0, enemy, 0), 25);
    assert_eq!(hp(ally, 20, 0, enemy, 9), 20); // action belongs to ally
    assert_eq!(hp(ally, 0, 0, enemy, 0), 15);
    assert_eq!(hp(ally, 0, 9, enemy, 0), 0);
    assert_eq!(hp(ally, 0, 1, 0, 0), 1);
    assert_eq!(die(ally, 0), 0);
    assert_eq!(die(ally, 9), 7);
    assert_eq!(die(enemy, 0), 7);
    assert_eq!(receipt(&f, ModId::M04).hits, 1);
    assert_eq!(receipt(&f, ModId::M05).hits, 2);
    assert_eq!(receipt(&f, ModId::M07).hits, 2);
    assert_eq!(change_mp(&rt, 0, 3), 0);
    assert_eq!(change_mp(&rt, 0, 18), -8);
    assert_eq!(change_mp(&rt, 1, -25), -5);
    assert_eq!(change_mp(&rt, 1, -40), 0);
    f.action(&Action::M10 {
        target: AllyOrTeam::Ally(0),
        value: -40,
    })
    .unwrap();
    assert_eq!(change_mp(&rt, 0, -45), 0);
    assert_eq!(receipt(&f, ModId::M09).hits, 3);
    unsafe {
        assert_eq!(neo_mod_clash(ally, 0, 20, 0, 0, 1), 12);
        assert_eq!(neo_mod_preview(ally, 0, i32::MIN, 0, 0), i32::MIN);
        assert_eq!(neo_mod_preview(enemy, 0, 30, 0, 0), 30);
        assert_eq!(neo_mod_coin(ally, 0, 0, 0), 19);
        assert_eq!(neo_mod_expected_coin(ally, 0, 0, 0, 0), 19);
        assert_eq!(neo_mod_coin(enemy, 0, 0, 0), 7);
    }
    options.mods.damage_dealt.enabled = false;
    options.mods.damage_taken.value = 500;
    options.mods.damage_layer = DamageLayer::Health;
    options.mods.clash_bonus.value = 1000;
    f.configure(&options).unwrap();
    assert_eq!(hp(enemy, 20, 0, ally, 0), 20);
    assert_eq!(hp(ally, 20, 0, enemy, 0), 1);
    assert_eq!(
        unsafe { neo_mod_preview(ally, 0, i32::MAX - 1, 0, 0) },
        i32::MAX
    );
    options.mods.protect_hp = false;
    f.configure(&options).unwrap();
    assert_eq!(hp(ally, 20, 0, enemy, 0), 0);
    assert_eq!(die(ally, 0), 7);

    f.configure(&Options::default()).unwrap();
    assert_eq!(rt.time_scale.load(Ordering::Relaxed), 0.75f32.to_bits());
    assert_eq!(
        receipt(&f, ModId::M02).error.as_deref(),
        Some("time_conflict")
    );
    assert_eq!(hp(ally, 20, 0, enemy, 0), 20);
    assert_eq!(change_mp(&rt, 0, -45), 5);
    assert_eq!(unsafe { neo_mod_coin(ally, 0, 0, 0) }, 7);

    // Re-arm with M07 as physical owner, then switch to M04 alone.
    let mut options = Options::default();
    options.mods.protect_hp = true;
    f.configure(&options).unwrap();
    assert_eq!(hp(ally, 0, 0, enemy, 0), 1);
    options.mods.protect_hp = false;
    options.mods.damage_dealt = enabled(200);
    f.configure(&options).unwrap();
    assert_eq!(hp(enemy, 20, 0, ally, 0), 10);
    f.stop().unwrap();
    f.stop().unwrap();
    assert_eq!(hp(enemy, 20, 0, ally, 0), 20);
}
