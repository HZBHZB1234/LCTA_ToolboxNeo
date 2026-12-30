//! Bounded raw state access with an ownership/restore ledger.
//!
//! Callers resolve a field (offset + type kind) through `MemberResolver`
//! first and pass the object's validated size bound. Every write records the
//! object, offset, original value, last written value, generation, thread and
//! restore policy. Restoration only writes back when the current value still
//! equals the last value written by this process and the thread matches.
#![cfg(windows)]
use crate::members::TypeKind;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

pub const MAX_OBJECT_BYTES: usize = 1024 * 1024;
pub const MAX_BYTES_READ: usize = 64 * 1024;
pub const DEFAULT_MAX_RECORDS: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FieldKey {
    pub object: usize,
    pub offset: usize,
}

impl FieldKey {
    pub fn new(object: usize, offset: usize) -> Self {
        Self { object, offset }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    Bool(bool),
    I32(i32),
    U32(u32),
    I64(i64),
    U64(u64),
    F32(f32),
    F64(f64),
    Ptr(usize),
}

impl Value {
    pub fn kind(&self) -> TypeKind {
        match self {
            Value::Bool(_) => TypeKind::Boolean,
            Value::I32(_) => TypeKind::I4,
            Value::U32(_) => TypeKind::U4,
            Value::I64(_) => TypeKind::I8,
            Value::U64(_) => TypeKind::U8,
            Value::F32(_) => TypeKind::R4,
            Value::F64(_) => TypeKind::R8,
            Value::Ptr(_) => TypeKind::Pointer,
        }
    }
    pub fn size(&self) -> usize {
        match self {
            Value::Bool(_) => 1,
            Value::I32(_) | Value::U32(_) | Value::F32(_) => 4,
            Value::I64(_) | Value::U64(_) | Value::F64(_) | Value::Ptr(_) => 8,
        }
    }
    fn bits(&self) -> u64 {
        match self {
            Value::Bool(v) => u64::from(*v),
            Value::I32(v) => *v as i64 as u64,
            Value::U32(v) => u64::from(*v),
            Value::I64(v) => *v as u64,
            Value::U64(v) => *v,
            Value::F32(v) => u64::from(v.to_bits()),
            Value::F64(v) => v.to_bits(),
            Value::Ptr(v) => *v as u64,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestorePolicy {
    /// Restore on stop/pause when the value is still ours.
    RestoreOnStop,
    /// Keep the record for an explicit later restore.
    Manual,
    /// Never attempt to restore (e.g. one-way side effects).
    Irreversible,
}

impl RestorePolicy {
    pub fn name(self) -> &'static str {
        match self {
            RestorePolicy::RestoreOnStop => "restore_on_stop",
            RestorePolicy::Manual => "manual",
            RestorePolicy::Irreversible => "irreversible",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WriteRecord {
    pub key: FieldKey,
    pub kind: TypeKind,
    pub original: Value,
    pub last_written: Value,
    pub policy: RestorePolicy,
    pub generation: u64,
    pub thread_id: u32,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StateError {
    NullObject,
    OutOfBounds { offset: usize, size: usize, bound: usize },
    KindMismatch { expected: TypeKind, actual: TypeKind },
    UnsupportedKind(TypeKind),
    LimitExceeded,
    InvalidArrayLayout,
    ReadFailed,
}

impl StateError {
    pub fn code(&self) -> &'static str {
        match self {
            StateError::NullObject => "state_null_object",
            StateError::OutOfBounds { .. } => "state_out_of_bounds",
            StateError::KindMismatch { .. } => "state_kind_mismatch",
            StateError::UnsupportedKind(_) => "state_unsupported_kind",
            StateError::LimitExceeded => "state_limit_exceeded",
            StateError::InvalidArrayLayout => "state_invalid_array_layout",
            StateError::ReadFailed => "state_read_failed",
        }
    }
}

impl std::fmt::Display for StateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StateError::OutOfBounds { offset, size, bound } => {
                write!(f, "state access out of bounds: {offset}+{size} > {bound}")
            }
            other => write!(f, "{}", other.code()),
        }
    }
}

impl std::error::Error for StateError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RestoreOutcome {
    Restored,
    NotOwned,
    WrongThread,
    Deferred,
    Unreadable,
    Irreversible,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestoreEntry {
    pub key: FieldKey,
    pub label: String,
    pub outcome: RestoreOutcome,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RestoreReport {
    pub restored: usize,
    pub skipped: usize,
    pub failed: usize,
    pub complete: bool,
    pub entries: Vec<RestoreEntry>,
}

#[derive(Clone, Copy, Debug)]
pub struct ArrayLayout {
    pub length_offset: usize,
    pub data_offset: usize,
    pub element_size: usize,
    pub max_elements: usize,
}

impl Default for ArrayLayout {
    fn default() -> Self {
        // Unity 64-bit IL2CPP reference array: header 32 bytes, 8-byte elements.
        Self {
            length_offset: 24,
            data_offset: 32,
            element_size: 8,
            max_elements: 4096,
        }
    }
}

pub struct StateStore {
    records: Mutex<HashMap<FieldKey, WriteRecord>>,
    generation: AtomicU64,
    max_records: usize,
}

impl Default for StateStore {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_RECORDS)
    }
}

impl StateStore {
    pub fn new(max_records: usize) -> Self {
        Self {
            records: Mutex::new(HashMap::new()),
            generation: AtomicU64::new(1),
            max_records: max_records.max(1),
        }
    }

    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    pub fn pending_count(&self) -> usize {
        self.records.lock().map(|r| r.len()).unwrap_or(0)
    }

    pub fn records(&self) -> Vec<WriteRecord> {
        self.records
            .lock()
            .map(|r| r.values().cloned().collect())
            .unwrap_or_default()
    }

    /// Invalidates the current generation and discards pending restore
    /// records without touching the game (objects are considered stale).
    pub fn advance_generation(&self) -> u64 {
        let next = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        if let Ok(mut records) = self.records.lock() {
            records.clear();
        }
        next
    }

    fn check_range(offset: usize, size: usize, bound: usize) -> Result<(), StateError> {
        if bound == 0 || bound > MAX_OBJECT_BYTES {
            return Err(StateError::OutOfBounds {
                offset,
                size,
                bound,
            });
        }
        let end = offset.checked_add(size).ok_or(StateError::OutOfBounds {
            offset,
            size,
            bound,
        })?;
        if end > bound {
            return Err(StateError::OutOfBounds {
                offset,
                size,
                bound,
            });
        }
        Ok(())
    }

    pub fn read(&self, key: FieldKey, kind: TypeKind, bound: usize) -> Result<Value, StateError> {
        if key.object == 0 {
            return Err(StateError::NullObject);
        }
        let size = kind.size().ok_or(StateError::UnsupportedKind(kind))?;
        if size != 1 && size != 4 && size != 8 {
            return Err(StateError::UnsupportedKind(kind));
        }
        Self::check_range(key.offset, size, bound)?;
        let address = key.object.wrapping_add(key.offset);
        unsafe {
            match kind {
                TypeKind::Boolean => Ok(Value::Bool(*(address as *const u8) != 0)),
                TypeKind::I4 => Ok(Value::I32(std::ptr::read_unaligned(address as *const i32))),
                TypeKind::U4 => Ok(Value::U32(std::ptr::read_unaligned(address as *const u32))),
                TypeKind::I8 => Ok(Value::I64(std::ptr::read_unaligned(address as *const i64))),
                TypeKind::U8 => Ok(Value::U64(std::ptr::read_unaligned(address as *const u64))),
                TypeKind::R4 => Ok(Value::F32(f32::from_bits(std::ptr::read_unaligned(
                    address as *const u32,
                )))),
                TypeKind::R8 => Ok(Value::F64(f64::from_bits(std::ptr::read_unaligned(
                    address as *const u64,
                )))),
                TypeKind::Pointer | TypeKind::String | TypeKind::Class | TypeKind::Array
                | TypeKind::SzArray | TypeKind::Object => {
                    Ok(Value::Ptr(std::ptr::read_unaligned(address as *const usize)))
                }
                other => Err(StateError::UnsupportedKind(other)),
            }
        }
    }

    pub fn write(
        &self,
        key: FieldKey,
        kind: TypeKind,
        value: Value,
        bound: usize,
        policy: RestorePolicy,
        label: &str,
    ) -> Result<Value, StateError> {
        if value.kind() != kind {
            // Pointer-like kinds all share Ptr values.
            let pointer_like = matches!(value, Value::Ptr(_))
                && matches!(
                    kind,
                    TypeKind::Pointer | TypeKind::String | TypeKind::Class | TypeKind::Array
                        | TypeKind::SzArray | TypeKind::Object
                );
            if !pointer_like {
                return Err(StateError::KindMismatch {
                    expected: kind,
                    actual: value.kind(),
                });
            }
        }
        let old = self.read(key, kind, bound)?;
        let thread_id = crate::win::current_thread_id();
        let generation = self.generation();
        let mut records = self
            .records
            .lock()
            .map_err(|_| StateError::LimitExceeded)?;
        if !records.contains_key(&key) && records.len() >= self.max_records {
            return Err(StateError::LimitExceeded);
        }
        let entry = records.entry(key).or_insert_with(|| WriteRecord {
            key,
            kind,
            original: old,
            last_written: value,
            policy,
            generation,
            thread_id,
            label: label.to_string(),
        });
        entry.last_written = value;
        entry.kind = kind;
        entry.policy = policy;
        drop(records);
        // Raw write.
        let address = key.object.wrapping_add(key.offset);
        let bits = value.bits();
        unsafe {
            match kind {
                TypeKind::Boolean => *(address as *mut u8) = u8::from(bits != 0),
                TypeKind::I4 | TypeKind::U4 | TypeKind::R4 => {
                    std::ptr::write_unaligned(address as *mut u32, bits as u32)
                }
                TypeKind::I8 | TypeKind::U8 | TypeKind::R8 | TypeKind::Pointer
                | TypeKind::String | TypeKind::Class | TypeKind::Array | TypeKind::SzArray
                | TypeKind::Object => {
                    std::ptr::write_unaligned(address as *mut u64, bits)
                }
                other => return Err(StateError::UnsupportedKind(other)),
            }
        }
        Ok(old)
    }

    pub fn read_bytes(
        &self,
        address: usize,
        offset: usize,
        len: usize,
        bound: usize,
    ) -> Result<Vec<u8>, StateError> {
        if address == 0 {
            return Err(StateError::NullObject);
        }
        if len > MAX_BYTES_READ {
            return Err(StateError::LimitExceeded);
        }
        Self::check_range(offset, len, bound)?;
        let ptr = address.wrapping_add(offset) as *const u8;
        Ok(unsafe { std::slice::from_raw_parts(ptr, len).to_vec() })
    }

    /// Reads a reference array using an explicit layout and returns its
    /// pointer elements. Bounds are checked against the caller's object bound
    /// and the layout's element cap.
    pub fn read_array_pointers(
        &self,
        array: usize,
        bound: usize,
        layout: ArrayLayout,
    ) -> Result<Vec<usize>, StateError> {
        if array == 0 {
            return Err(StateError::NullObject);
        }
        if layout.element_size != std::mem::size_of::<usize>()
            || layout.length_offset + std::mem::size_of::<usize>() > layout.data_offset
            || layout.data_offset > bound
            || layout.max_elements == 0
        {
            return Err(StateError::InvalidArrayLayout);
        }
        Self::check_range(layout.length_offset, 8, bound)?;
        let length = unsafe {
            std::ptr::read_unaligned(array.wrapping_add(layout.length_offset) as *const usize)
        };
        if length > layout.max_elements {
            return Err(StateError::LimitExceeded);
        }
        Self::check_range(layout.data_offset, length.saturating_mul(8), bound)?;
        let mut out = Vec::with_capacity(length);
        for index in 0..length {
            let ptr = unsafe {
                std::ptr::read_unaligned(
                    array.wrapping_add(layout.data_offset + index * 8) as *const usize,
                )
            };
            out.push(ptr);
        }
        Ok(out)
    }

    /// Restores `RestoreOnStop` records in reverse write order. Values that
    /// were changed by a third party are abandoned (never overwritten) and
    /// reported as not owned. This method must run on the owning thread.
    pub fn restore_all(&self) -> RestoreReport {
        let current_thread = crate::win::current_thread_id();
        let mut records = match self.records.lock() {
            Ok(guard) => guard,
            Err(_) => {
                return RestoreReport {
                    failed: 1,
                    complete: false,
                    ..Default::default()
                }
            }
        };
        let current_generation = self.generation();
        let mut keys: Vec<FieldKey> = records.keys().copied().collect();
        keys.sort_by_key(|k| (k.object, k.offset));
        let mut report = RestoreReport {
            complete: true,
            ..Default::default()
        };
        for key in keys.into_iter().rev() {
            let Some(record) = records.get(&key).cloned() else {
                continue;
            };
            let entry = |outcome| RestoreEntry {
                key,
                label: record.label.clone(),
                outcome,
            };
            if record.policy == RestorePolicy::Irreversible {
                report.skipped += 1;
                report.entries.push(entry(RestoreOutcome::Irreversible));
                continue;
            }
            if record.policy == RestorePolicy::Manual || record.generation != current_generation {
                report.skipped += 1;
                report.entries.push(entry(RestoreOutcome::Deferred));
                continue;
            }
            if record.thread_id != current_thread {
                report.failed += 1;
                report.complete = false;
                report.entries.push(entry(RestoreOutcome::WrongThread));
                continue;
            }
            let current = match self.read(record.key, record.kind, MAX_OBJECT_BYTES) {
                Ok(v) => v,
                Err(_) => {
                    report.failed += 1;
                    report.complete = false;
                    report.entries.push(entry(RestoreOutcome::Unreadable));
                    continue;
                }
            };
            if current != record.last_written {
                // A third party changed the value; never overwrite it.
                report.failed += 1;
                report.complete = false;
                records.remove(&key);
                report.entries.push(entry(RestoreOutcome::NotOwned));
                continue;
            }
            let address = record.key.object.wrapping_add(record.key.offset);
            let bits = record.original.bits();
            unsafe {
                match record.kind {
                    TypeKind::Boolean => *(address as *mut u8) = u8::from(bits != 0),
                    TypeKind::I4 | TypeKind::U4 | TypeKind::R4 => {
                        std::ptr::write_unaligned(address as *mut u32, bits as u32)
                    }
                    _ => std::ptr::write_unaligned(address as *mut u64, bits),
                }
            }
            records.remove(&key);
            report.restored += 1;
            report.entries.push(entry(RestoreOutcome::Restored));
        }
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[repr(C, align(8))]
    struct Buffer([u8; 96]);
    impl Buffer {
        fn new() -> Self {
            Self([0u8; 96])
        }
        fn addr(&self) -> usize {
            self.0.as_ptr() as usize
        }
        fn len(&self) -> usize {
            self.0.len()
        }
    }

    unsafe fn read_u8(addr: usize) -> u8 {
        *(addr as *const u8)
    }
    unsafe fn read_i32(addr: usize) -> i32 {
        std::ptr::read_unaligned(addr as *const i32)
    }
    unsafe fn write_i32(addr: usize, value: i32) {
        std::ptr::write_unaligned(addr as *mut i32, value);
    }

    #[test]
    fn primitive_roundtrip_and_bounds() {
        let buf = Buffer::new();
        let store = StateStore::default();
        let base = buf.addr();
        store
            .write(
                FieldKey::new(base, 8),
                TypeKind::I4,
                Value::I32(-42),
                buf.len(),
                RestorePolicy::RestoreOnStop,
                "hp",
            )
            .unwrap();
        assert_eq!(
            store.read(FieldKey::new(base, 8), TypeKind::I4, buf.len()).unwrap(),
            Value::I32(-42)
        );
        store
            .write(
                FieldKey::new(base, 16),
                TypeKind::R4,
                Value::F32(1.5),
                buf.len(),
                RestorePolicy::Manual,
                "speed",
            )
            .unwrap();
        assert_eq!(
            store.read(FieldKey::new(base, 16), TypeKind::R4, buf.len()).unwrap(),
            Value::F32(1.5)
        );
        store
            .write(
                FieldKey::new(base, 20),
                TypeKind::Boolean,
                Value::Bool(true),
                buf.len(),
                RestorePolicy::RestoreOnStop,
                "flag",
            )
            .unwrap();
        assert_eq!(unsafe { read_u8(base + 20) }, 1);
        store
            .write(
                FieldKey::new(base, 24),
                TypeKind::Pointer,
                Value::Ptr(0x1122_3344),
                buf.len(),
                RestorePolicy::RestoreOnStop,
                "ptr",
            )
            .unwrap();
        assert_eq!(
            store.read(FieldKey::new(base, 24), TypeKind::Pointer, buf.len()).unwrap(),
            Value::Ptr(0x1122_3344)
        );
        // Bounds and kind checks.
        assert_eq!(
            store
                .read(FieldKey::new(base, 92), TypeKind::I8, buf.len())
                .unwrap_err()
                .code(),
            "state_out_of_bounds"
        );
        assert_eq!(
            store
                .read(FieldKey::new(0, 0), TypeKind::I4, buf.len())
                .unwrap_err()
                .code(),
            "state_null_object"
        );
        assert_eq!(
            store
                .write(
                    FieldKey::new(base, 8),
                    TypeKind::R4,
                    Value::I32(1),
                    buf.len(),
                    RestorePolicy::RestoreOnStop,
                    "bad"
                )
                .unwrap_err()
                .code(),
            "state_kind_mismatch"
        );
        assert_eq!(
            store
                .read(FieldKey::new(base, 0), TypeKind::ValueType, buf.len())
                .unwrap_err()
                .code(),
            "state_unsupported_kind"
        );
    }

    #[test]
    fn restore_only_owned_values_and_newest_first() {
        let buf = Buffer::new();
        let base = buf.addr();
        unsafe { write_i32(base + 8, 7) };
        let store = StateStore::default();
        // First write records the original value 7, second overwrites.
        store
            .write(
                FieldKey::new(base, 8),
                TypeKind::I4,
                Value::I32(100),
                buf.len(),
                RestorePolicy::RestoreOnStop,
                "hp",
            )
            .unwrap();
        store
            .write(
                FieldKey::new(base, 12),
                TypeKind::I4,
                Value::I32(200),
                buf.len(),
                RestorePolicy::RestoreOnStop,
                "mp",
            )
            .unwrap();
        assert_eq!(store.pending_count(), 2);
        let report = store.restore_all();
        assert!(report.complete);
        assert_eq!(report.restored, 2);
        assert_eq!(store.pending_count(), 0);
        assert_eq!(unsafe { read_i32(base + 8) }, 7);
        assert_eq!(unsafe { read_i32(base + 12) }, 0);
        // Report entries are newest-first (highest address written last here).
        assert_eq!(report.entries[0].key.offset, 12);
        assert_eq!(report.entries[0].outcome, RestoreOutcome::Restored);

        // Third-party modification must not be overwritten.
        store
            .write(
                FieldKey::new(base, 8),
                TypeKind::I4,
                Value::I32(55),
                buf.len(),
                RestorePolicy::RestoreOnStop,
                "hp",
            )
            .unwrap();
        unsafe { write_i32(base + 8, 999) };
        let report = store.restore_all();
        assert!(!report.complete);
        assert_eq!(report.entries[0].outcome, RestoreOutcome::NotOwned);
        assert_eq!(unsafe { read_i32(base + 8) }, 999);
        assert_eq!(store.pending_count(), 0);
        // Manual and irreversible policies are deferred/not restored.
        store
            .write(
                FieldKey::new(base, 16),
                TypeKind::I4,
                Value::I32(3),
                buf.len(),
                RestorePolicy::Manual,
                "manual",
            )
            .unwrap();
        store
            .write(
                FieldKey::new(base, 20),
                TypeKind::I4,
                Value::I32(4),
                buf.len(),
                RestorePolicy::Irreversible,
                "oneway",
            )
            .unwrap();
        let report = store.restore_all();
        assert!(report.complete);
        assert_eq!(report.restored, 0);
        assert_eq!(report.skipped, 2);
        assert_eq!(unsafe { read_i32(base + 16) }, 3);
    }

    #[test]
    fn restore_requires_owning_thread_and_respects_limits_and_generations() {
        let buf = Buffer::new();
        let base = buf.addr();
        let store = Arc::new(StateStore::new(1));
        store
            .write(
                FieldKey::new(base, 8),
                TypeKind::I4,
                Value::I32(1),
                buf.len(),
                RestorePolicy::RestoreOnStop,
                "a",
            )
            .unwrap();
        // Limit is enforced for new keys.
        assert_eq!(
            store
                .write(
                    FieldKey::new(base, 12),
                    TypeKind::I4,
                    Value::I32(2),
                    buf.len(),
                    RestorePolicy::RestoreOnStop,
                    "b",
                )
                .unwrap_err()
                .code(),
            "state_limit_exceeded"
        );
        // Restoring from a different thread is refused and leaves the record.
        let store2 = store.clone();
        let report = std::thread::spawn(move || store2.restore_all())
            .join()
            .unwrap();
        assert!(!report.complete);
        assert_eq!(report.entries[0].outcome, RestoreOutcome::WrongThread);
        assert_eq!(store.pending_count(), 1);
        // Domain/generation change discards stale records without writing.
        store.advance_generation();
        assert_eq!(store.pending_count(), 0);
        assert_eq!(store.restore_all().restored, 0);
    }

    #[test]
    fn array_layout_helper_is_bounded() {
        let mut storage = vec![0u8; 32 + 3 * 8];
        storage[24..32].copy_from_slice(&3usize.to_le_bytes());
        for i in 0..3usize {
            storage[32 + i * 8..40 + i * 8].copy_from_slice(&(0x1000 + i).to_le_bytes());
        }
        let base = storage.as_mut_ptr() as usize;
        let store = StateStore::default();
        let values = store
            .read_array_pointers(base, storage.len(), ArrayLayout::default())
            .unwrap();
        assert_eq!(values, vec![0x1000, 0x1001, 0x1002]);
        let mut bad = ArrayLayout::default();
        bad.max_elements = 2;
        assert_eq!(
            store
                .read_array_pointers(base, storage.len(), bad)
                .unwrap_err()
                .code(),
            "state_limit_exceeded"
        );
        assert_eq!(
            store
                .read_array_pointers(base, 24, ArrayLayout::default())
                .unwrap_err()
                .code(),
            "state_invalid_array_layout"
        );
    }
}
