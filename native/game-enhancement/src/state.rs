//! Field ownership belongs to a single feature for the lifetime of a change.
use crate::runtime::{Error, Result, Runtime, Slot, Value};
use neo_game_enhancement::FeatureId;
use std::collections::BTreeMap;

const MAX_SLOTS: usize = 1024;
const MAX_BYTES: usize = 4096;

fn check(value: &Value) -> Result<()> {
    match value {
        Value::Void => Err(Error::FieldType),
        Value::String(Some(s)) if s.len() > MAX_BYTES => Err(Error::StateLimit),
        Value::ValueType(_, b) | Value::Bytes(b) if b.len() > MAX_BYTES => Err(Error::StateLimit),
        _ => Ok(()),
    }
}

struct Change {
    owner: FeatureId,
    original: Value,
    written: Value,
}

#[derive(Default)]
pub struct StateStore {
    changes: BTreeMap<Slot, Change>,
}

impl StateStore {
    pub fn write(
        &mut self,
        rt: &dyn Runtime,
        owner: FeatureId,
        slot: Slot,
        value: Value,
    ) -> Result<()> {
        check(&value)?;
        if let Some(change) = self.changes.get_mut(&slot) {
            if owner != change.owner || !rt.compare_exchange(slot, &change.written, &value)? {
                return Err(Error::StateConflict);
            }
            change.written = value;
        } else {
            if self.changes.len() >= MAX_SLOTS {
                return Err(Error::StateLimit);
            }
            let original = rt.read(slot)?;
            check(&original)?;
            if !rt.compare_exchange(slot, &original, &value)? {
                return Err(Error::StateConflict);
            }
            self.changes.insert(
                slot,
                Change {
                    owner,
                    original,
                    written: value,
                },
            );
        }
        Ok(())
    }

    /// Keep failed entries so a later stop can retry. Continue past conflicts.
    pub fn restore(&mut self, rt: &dyn Runtime, owner: FeatureId) -> Result<()> {
        let mut result = Ok(());
        self.changes.retain(|&slot, change| {
            if change.owner != owner {
                return true;
            }
            let restored = match rt.read(slot) {
                Ok(now) if now.same(&change.original) => true,
                Ok(now) if now.same(&change.written) => {
                    matches!(
                        rt.compare_exchange(slot, &change.written, &change.original),
                        Ok(true)
                    ) && rt.read(slot).is_ok_and(|v| v.same(&change.original))
                }
                _ => false,
            };
            if !restored {
                result = Err(Error::RestoreIncomplete);
            }
            !restored
        });
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::{Field, Receiver};
    use neo_game_enhancement::DisplayId;
    use std::{num::NonZeroUsize, sync::Mutex, time::Duration};

    const A: FeatureId = FeatureId::Display(DisplayId::E01);
    const B: FeatureId = FeatureId::Display(DisplayId::E02);
    fn slot(index: usize) -> Slot {
        Slot {
            field: Field(NonZeroUsize::new(index).unwrap()),
            on: Receiver::Static,
        }
    }

    #[derive(Default)]
    struct Fields(Mutex<BTreeMap<Slot, Value>>);
    impl Runtime for Fields {
        fn wait_ready(&self, _: Duration) -> Result<()> {
            Ok(())
        }
        fn read(&self, slot: Slot) -> Result<Value> {
            Ok(self
                .0
                .lock()
                .unwrap()
                .get(&slot)
                .cloned()
                .unwrap_or(Value::I32(0)))
        }
        fn compare_exchange(&self, slot: Slot, expected: &Value, next: &Value) -> Result<bool> {
            let mut map = self.0.lock().unwrap();
            let value = map.entry(slot).or_insert(Value::I32(0));
            if !value.same(expected) {
                return Ok(false);
            }
            *value = next.clone();
            Ok(true)
        }
    }

    #[test]
    fn preserves_first_value_and_retries_only_conflicts() {
        let rt = Fields::default();
        let mut store = StateStore::default();
        for i in [1, 2, 1] {
            store.write(&rt, A, slot(i), Value::I32(3)).unwrap();
        }
        store.write(&rt, A, slot(1), Value::I32(4)).unwrap();
        assert_eq!(
            store.write(&rt, B, slot(1), Value::I32(7)),
            Err(Error::StateConflict)
        );
        rt.0.lock().unwrap().insert(slot(1), Value::I32(9));
        assert_eq!(
            store.write(&rt, A, slot(1), Value::I32(5)),
            Err(Error::StateConflict)
        );
        assert_eq!(store.restore(&rt, A), Err(Error::RestoreIncomplete));
        assert_eq!(rt.read(slot(1)), Ok(Value::I32(9)));
        assert_eq!(rt.read(slot(2)), Ok(Value::I32(0)));
        rt.0.lock().unwrap().insert(slot(1), Value::I32(4));
        store.restore(&rt, A).unwrap();
        assert_eq!(rt.read(slot(1)), Ok(Value::I32(0)));
        assert!(store.changes.is_empty());
    }

    #[test]
    fn bounded_and_bit_exact() {
        let rt = Fields::default();
        let mut store = StateStore::default();
        assert_eq!(
            store.write(&rt, A, slot(1), Value::Bytes(vec![0; MAX_BYTES + 1])),
            Err(Error::StateLimit)
        );
        for i in 1..=MAX_SLOTS {
            store.write(&rt, A, slot(i), Value::I32(1)).unwrap();
        }
        assert_eq!(
            store.write(&rt, A, slot(MAX_SLOTS + 1), Value::I32(2)),
            Err(Error::StateLimit)
        );
        assert!(!Value::F32(-0.).same(&Value::F32(0.)));
        assert!(Value::F32(f32::NAN).same(&Value::F32(f32::NAN)));
    }
}
