use super::*;
use std::{collections::BTreeMap, sync::atomic::AtomicU8};

#[derive(Default)]
pub(super) struct Coins {
    hooks: Hooks,
    active: Option<Arc<Rolls>>,
}

struct Rolls {
    coin: Class,
    result: Class,
    field: Field,
    face: AtomicU8,
    // Each completed roll starts a new ownership interval, including rerolls.
    changes: Mutex<BTreeMap<Slot, (Value, StateStore)>>,
    stats: Stats,
}

impl Rolls {
    fn apply(&self, rt: &Arc<dyn Runtime>, coin: Object) -> Result<bool> {
        let face = match CoinFace::try_from(self.face.load(Ordering::Acquire)) {
            Ok(CoinFace::Heads) => 1,
            Ok(CoinFace::Tails) => 2,
            _ => return Ok(false),
        };
        if !rt.is_instance(coin, self.coin)? {
            return Err(Error::InstanceType);
        }
        let slot = slot(self.field, coin);
        let original = rt.read(slot)?;
        let rolled = enum_number(self.result, original.clone())?;
        let mut changes = self.changes.try_lock().map_err(|_| Error::StateConflict)?;
        // The engine just rolled again, so the previous result is obsolete.
        changes.remove(&slot);
        if rolled == 0 {
            return Ok(false);
        }
        if !matches!(rolled, 1 | 2) {
            return Err(Error::FieldType);
        }
        if rolled == face {
            return Ok(true);
        }
        if changes.len() >= 1024 {
            return Err(Error::StateLimit);
        }
        let forced = match original {
            Value::I32(_) => Value::I32(face),
            _ => enum_value(self.result, face),
        };
        let mut ledger = StateStore::default();
        with_ledger(rt, ModId::A11, &mut ledger, |ctx| {
            ctx.write(slot, forced.clone())
        })?;
        changes.insert(slot, (forced, ledger));
        Ok(true)
    }

    fn restore(&self, rt: &dyn Runtime) -> Result<()> {
        let mut changes = self.changes.lock().map_err(|_| Error::RestoreIncomplete)?;
        changes.retain(|&slot, (forced, ledger)| {
            // InitResult or a later game write has already ended this roll.
            if rt.read(slot).is_ok_and(|now| !now.same(forced)) {
                return false;
            }
            ledger.restore(rt, FeatureId::Mod(ModId::A11)).is_err()
        });
        if changes.is_empty() {
            Ok(())
        } else {
            Err(Error::RestoreIncomplete)
        }
    }
}

impl Feature for Coins {
    fn id(&self) -> FeatureId {
        FeatureId::Mod(ModId::A11)
    }

    fn configure(&mut self, ctx: &mut FeatureContext<'_>, options: &Options) -> Result<()> {
        if let Some(rolls) = &self.active {
            rolls.stats.clear();
        }
        let face = options.mods.coin_face;
        let value = u8::from(face);
        ctx.out.receipt.value = Some(value.into());
        ctx.out.receipt.message =
            (face != CoinFace::Off).then(|| "影响所有阵营和事件投掷，保留游戏随机流程".into());
        if face == CoinFace::Off {
            return self.stop(ctx);
        }
        if let Some(rolls) = &self.active {
            rolls.face.store(value, Ordering::Release);
            return Ok(());
        }
        let rt = ctx.runtime.clone();
        let coin = rt.class("", "CoinModel")?;
        let rolls = Arc::new(Rolls {
            coin,
            result: rt.class("", "COIN_RESULT")?,
            field: rt.field(coin, "_result")?,
            face: AtomicU8::new(value),
            changes: Mutex::default(),
            stats: Stats::default(),
        });
        let action = rt.class("", "BattleActionModel")?;
        let roll = rt.method(coin, "Roll", &[Type::F32, Type::Object(action)], Type::Bool)?;
        let state = rolls.clone();
        // SAFETY: D 76134. Successful Roll has set _result. The bool means a
        // valid roll (both HEAD and TAIL), and must not be changed to false.
        unsafe {
            self.hooks.add(ctx, roll, move |call| {
                if call.phase() == Phase::After && call.result() == Some(1) {
                    state
                        .stats
                        .record(this(call).and_then(|coin| state.apply(&rt, coin)));
                }
            })?;
        }
        self.active = Some(rolls);
        Ok(())
    }

    fn feedback(&self, out: Output<'_>) {
        if let Some(rolls) = &self.active {
            rolls.stats.report(out.receipt);
        }
    }

    fn stop(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        self.hooks.remove(ctx)?;
        if let Some(rolls) = &self.active {
            rolls.restore(ctx.runtime.as_ref())?;
        }
        self.active = None;
        ctx.restore()
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{instance, obj, Game};
    use super::*;

    #[test]
    fn select_reroll_restore_and_release_on_reset() {
        let rt: Arc<dyn Runtime> = Arc::new(Game::default());
        let coin = rt.class("", "CoinModel").unwrap();
        let result = rt.class("", "COIN_RESULT").unwrap();
        let state = Rolls {
            coin,
            result,
            field: rt.field(coin, "_result").unwrap(),
            face: AtomicU8::new(0),
            changes: Mutex::default(),
            stats: Stats::default(),
        };
        let field = instance(3, 3);
        let apply = |face: CoinFace| {
            state.face.store(face.into(), Ordering::Release);
            state.apply(&rt, obj(3))
        };
        assert_eq!(apply(CoinFace::Off), Ok(false));
        assert_eq!(apply(CoinFace::Heads), Ok(true));
        assert_eq!(rt.read(field), Ok(enum_value(result, 1)));
        state.restore(rt.as_ref()).unwrap();
        assert_eq!(rt.read(field), Ok(enum_value(result, 2)));
        assert_eq!(apply(CoinFace::Heads), Ok(true));
        assert_eq!(apply(CoinFace::Tails), Ok(true));
        assert_eq!(rt.read(field), Ok(enum_value(result, 2)));
        assert_eq!(
            rt.compare_exchange(field, &enum_value(result, 2), &enum_value(result, 0)),
            Ok(true)
        );
        state.restore(rt.as_ref()).unwrap();
        assert_eq!(rt.read(field), Ok(enum_value(result, 0)));
        assert_eq!(apply(CoinFace::Heads), Ok(false));
    }
}
