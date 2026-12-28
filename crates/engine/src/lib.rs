use anyhow::{anyhow, bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

pub mod providers;
pub mod storage;
pub mod workbench;
pub use storage::*;
#[derive(Default)]
pub struct Job {
    pub events: Mutex<Vec<Value>>,
    pub stop: AtomicBool,
    pub stats: Mutex<Value>,
    pub wake: tokio::sync::Notify,
    pub dispatching: AtomicBool,
    pub progress: Mutex<(String, u32)>,
}
impl Job {
    pub fn set(&self, text: &str, pct: u32) {
        *self.progress.lock().unwrap_or_else(|p| p.into_inner()) = (text.to_owned(), pct)
    }
    pub fn check(&self) -> Result<()> {
        ensure!(!self.stop.load(Ordering::Relaxed), "已取消操作");
        Ok(())
    }
}
pub fn stamp() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

pub mod batch;
