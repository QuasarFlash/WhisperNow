//! Lightweight, toggleable, hard-bounded in-memory ring-buffer log store.
//!
//! - **Zero disk growth**: keeps logs strictly in RAM (max `MAX_ENTRIES` entries, truncated
//!   messages) unless the user clicks Copy.
//! - **Near-zero overhead when OFF**: an `AtomicBool` fast-path returns before taking any lock
//!   or formatting strings.
//! - **Credential hygiene**: suppresses `rig` and `rig_core` targets just like upstream
//!   `whispernow_platform::init_logging()`.

use std::{
    collections::VecDeque,
    fmt,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use tracing::{
    Event, Level, Subscriber,
    field::{Field, Visit},
};
use tracing_subscriber::{EnvFilter, Layer, layer::Context, prelude::*};

pub const MAX_ENTRIES: usize = 200;
pub const MAX_MESSAGE_CHARS: usize = 360;

static GLOBAL_LOGS: OnceLock<Arc<RingLogBuffer>> = OnceLock::new();

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

impl LogLevel {
    #[must_use]
    pub const fn from_tracing(level: Level) -> Self {
        match level {
            Level::ERROR => Self::Error,
            Level::WARN => Self::Warn,
            Level::INFO => Self::Info,
            Level::DEBUG | Level::TRACE => Self::Debug,
        }
    }

    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "debug" | "trace" | "all" => Some(Self::Debug),
            "info" => Some(Self::Info),
            "warn" | "warning" => Some(Self::Warn),
            "error" | "err" => Some(Self::Error),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct LogEntry {
    pub id: u64,
    pub ts_ms: u64,
    pub level: LogLevel,
    pub target: String,
    pub message: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct LogSnapshot {
    pub enabled: bool,
    pub capacity: usize,
    pub count: usize,
    pub approx_bytes: usize,
    pub last_id: u64,
    pub entries: Vec<LogEntry>,
}

pub struct RingLogBuffer {
    enabled: AtomicBool,
    next_id: AtomicU64,
    capacity: usize,
    entries: Mutex<VecDeque<LogEntry>>,
}

impl RingLogBuffer {
    #[must_use]
    pub fn new(capacity: usize, enabled: bool) -> Self {
        let cap = capacity.max(16);
        Self {
            enabled: AtomicBool::new(enabled),
            next_id: AtomicU64::new(1),
            capacity: cap,
            entries: Mutex::new(VecDeque::with_capacity(cap)),
        }
    }

    #[must_use]
    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
    }

    pub fn record(&self, level: LogLevel, target: &str, message: &str) {
        if !self.is_enabled() {
            return;
        }
        if target == "rig"
            || target.starts_with("rig::")
            || target == "rig_core"
            || target.starts_with("rig_core::")
        {
            return;
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let ts_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
        let entry = LogEntry {
            id,
            ts_ms,
            level,
            target: truncate_chars(target, 64),
            message: truncate_chars(message, MAX_MESSAGE_CHARS),
        };
        let mut buf = self.entries.lock().expect("ring log lock poisoned");
        if buf.len() >= self.capacity {
            buf.pop_front();
        }
        buf.push_back(entry);
    }

    pub fn clear(&self) {
        let mut buf = self.entries.lock().expect("ring log lock poisoned");
        buf.clear();
        buf.shrink_to(self.capacity.min(32));
    }

    #[must_use]
    pub fn snapshot(&self, min_level: Option<LogLevel>, since_id: u64) -> LogSnapshot {
        let buf = self.entries.lock().expect("ring log lock poisoned");
        let min = min_level.unwrap_or(LogLevel::Debug);
        let mut approx_bytes = 0usize;
        let mut entries = Vec::new();
        for item in buf.iter() {
            approx_bytes = approx_bytes.saturating_add(item.target.len() + item.message.len() + 32);
            if item.id > since_id && item.level >= min {
                entries.push(item.clone());
            }
        }
        let last_id = buf.back().map_or(since_id, |e| e.id);
        LogSnapshot {
            enabled: self.is_enabled(),
            capacity: self.capacity,
            count: buf.len(),
            approx_bytes,
            last_id,
            entries,
        }
    }
}

fn truncate_chars(raw: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (idx, ch) in raw.chars().enumerate() {
        if idx >= max_chars {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

#[derive(Default)]
struct MessageVisitor {
    message: String,
    fields: String,
}

impl Visit for MessageVisitor {
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            value.clone_into(&mut self.message);
        } else {
            self.append_field(field.name(), value);
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        let formatted = format!("{value:?}");
        if field.name() == "message" {
            self.message = formatted;
        } else {
            self.append_field(field.name(), &formatted);
        }
    }
}

impl MessageVisitor {
    fn append_field(&mut self, name: &str, value: &str) {
        if !self.fields.is_empty() {
            self.fields.push(' ');
        }
        self.fields.push_str(name);
        self.fields.push('=');
        self.fields.push_str(value);
    }

    fn finish(self) -> String {
        if self.fields.is_empty() {
            self.message
        } else if self.message.is_empty() {
            self.fields
        } else {
            format!("{} ({})", self.message, self.fields)
        }
    }
}

struct PillLogLayer {
    buffer: Arc<RingLogBuffer>,
}

impl<S: Subscriber> Layer<S> for PillLogLayer {
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        if !self.buffer.is_enabled() {
            return;
        }
        let meta = event.metadata();
        let mut visitor = MessageVisitor::default();
        event.record(&mut visitor);
        self.buffer.record(
            LogLevel::from_tracing(*meta.level()),
            meta.target(),
            &visitor.finish(),
        );
    }
}

/// Returns the global bounded ring-buffer log store.
#[must_use]
pub fn global_buffer() -> Arc<RingLogBuffer> {
    Arc::clone(GLOBAL_LOGS.get_or_init(|| Arc::new(RingLogBuffer::new(MAX_ENTRIES, true))))
}

/// Initializes `tracing` with stderr output plus the lightweight bounded in-memory ring buffer.
/// Keeps upstream's `rig=off` / `rig_core=off` credential redaction rule.
pub fn init_logging() {
    let buffer = global_buffer();
    let mut filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    for directive in ["rig=off", "rig_core=off"] {
        if let Ok(parsed) = directive.parse() {
            filter = filter.add_directive(parsed);
        }
    }
    let fmt_layer = tracing_subscriber::fmt::layer().with_target(true);
    let ring_layer = PillLogLayer { buffer };
    let _ = tracing_subscriber::registry()
        .with(filter)
        .with(fmt_layer)
        .with(ring_layer)
        .try_init();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_buffer_bounds_capacity_and_truncates_messages() {
        let buf = RingLogBuffer::new(20, true);
        let huge = "x".repeat(1_000);
        for i in 0..35 {
            buf.record(LogLevel::Info, "test::target", &format!("{i}: {huge}"));
        }
        let snap = buf.snapshot(None, 0);
        assert_eq!(snap.count, 20);
        assert_eq!(snap.capacity, 20);
        assert!(
            snap.entries
                .first()
                .is_some_and(|e| e.message.starts_with("15:"))
        );
        assert!(
            snap.entries
                .iter()
                .all(|e| e.message.chars().count() <= MAX_MESSAGE_CHARS + 1)
        );
    }

    #[test]
    fn disabled_buffer_records_nothing() {
        let buf = RingLogBuffer::new(16, false);
        buf.record(LogLevel::Error, "app", "should not be stored");
        assert_eq!(buf.snapshot(None, 0).count, 0);

        buf.set_enabled(true);
        buf.record(LogLevel::Warn, "app", "stored now");
        assert_eq!(buf.snapshot(None, 0).count, 1);
    }

    #[test]
    fn snapshot_filters_by_level_and_since_id_and_redacts_rig() {
        let buf = RingLogBuffer::new(16, true);
        buf.record(LogLevel::Info, "rig_core::client", "secret-url");
        buf.record(LogLevel::Info, "whispernow", "started");
        buf.record(LogLevel::Warn, "whispernow", "shortcut taken");
        buf.record(LogLevel::Error, "whispernow", "boom");

        let all = buf.snapshot(None, 0);
        assert_eq!(all.count, 3);
        let warns = buf.snapshot(Some(LogLevel::Warn), 0);
        assert_eq!(warns.entries.len(), 2);
        let delta = buf.snapshot(None, warns.entries[0].id);
        assert_eq!(delta.entries.len(), 1);
        assert_eq!(delta.entries[0].message, "boom");

        buf.clear();
        assert_eq!(buf.snapshot(None, 0).count, 0);
    }
}
