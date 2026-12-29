// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Slows down guessing. Kept in memory only, so no list of visitors is ever written down.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Throttle(Mutex<HashMap<String, (u32, Instant)>>);

impl Throttle {
    /// Has this key already failed `max` times within `window`?
    pub fn blocked(&self, key: &str, max: u32, window: Duration) -> bool {
        let m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        m.get(key).is_some_and(|(n, t)| *n >= max && t.elapsed() < window)
    }

    pub fn miss(&self, key: &str, window: Duration) {
        let mut m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if m.len() > 20_000 {
            m.retain(|_, (_, t)| t.elapsed() < Duration::from_secs(3600));
            if m.len() > 20_000 {
                m.clear();
            }
        }
        let e = m.entry(key.to_string()).or_insert((0, Instant::now()));
        if e.1.elapsed() >= window {
            *e = (0, Instant::now());
        }
        e.0 += 1;
    }

    /// Count and check in one go, for things that are limited even when they succeed.
    pub fn take(&self, key: &str, max: u32, window: Duration) -> bool {
        if self.blocked(key, max, window) {
            return false;
        }
        self.miss(key, window);
        true
    }

    pub fn clear(&self, key: &str) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).remove(key);
    }
}
