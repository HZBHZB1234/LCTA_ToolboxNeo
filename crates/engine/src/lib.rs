use anyhow::{anyhow, bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex,
    },
};

pub mod providers;
pub mod storage;
pub mod workbench;
pub use storage::*;
/// Monotonic task counters. The scheduler publishes a bounded, display-only
/// set of per-account totals and short translated excerpts for the local UI.
#[derive(Default)]
pub struct Traffic {
    pub network: Mutex<Value>,
    pub requests: AtomicUsize,
    pub replies: AtomicUsize,
    pub reviews: AtomicUsize,
    pub terms: AtomicUsize,
    pub tokens: AtomicUsize,
    pub memory: AtomicUsize,
    pub rules: AtomicUsize,
}
#[derive(Default)]
pub struct Job {
    pub traffic: Traffic,
    pub events: Mutex<Vec<Value>>,
    pub stop: AtomicBool,
    pub stats: Mutex<Value>,
    pub wake: tokio::sync::Notify,
    pub dispatching: AtomicBool,
    pub progress: Mutex<(String, u32)>,
}
impl Job {
    pub fn routing(&self) -> Value {
        let t = &self.traffic;
        let events = self.events.lock().unwrap_or_else(|p| p.into_inner());
        json!({
            "requests": t.requests.load(Ordering::Relaxed),
            "replies": t.replies.load(Ordering::Relaxed),
            "reviews": t.reviews.load(Ordering::Relaxed),
            "terms": t.terms.load(Ordering::Relaxed),
            "tokens": t.tokens.load(Ordering::Relaxed),
            "memory": t.memory.load(Ordering::Relaxed),
            "rules": t.rules.load(Ordering::Relaxed),
            "switches": events.len(),
            "last":events.last(),
            "network":*t.network.lock().unwrap_or_else(|p|p.into_inner())
        })
    }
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
