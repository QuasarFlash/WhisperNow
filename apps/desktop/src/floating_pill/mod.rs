//! Self-contained, dependency-injected Floating Pill module for `WhisperNow`.
//!
//! Designed specifically for clean fork maintenance against `stephan271c/WhisperNow`:
//! - Persists to its own `<data_dir>/floating_pill.json` (never alters upstream `settings.json`).
//! - Serves its own tiny HTML/CSS/JS UI via custom `wnpill://` scheme (never alters `apps/ui`
//!   or upstream `capabilities/` / `COMMAND_NAMES`).
//! - All side effects (config storage, dictation control, window hosting) are injected traits so
//!   every behavior is unit-testable without Tauri or audio hardware.

pub mod config;
pub mod geometry;
pub mod logs;
pub mod providers;
pub mod skycua;
mod tauri_host;

#[cfg(test)]
mod tests;

use std::sync::{Arc, Mutex};

use serde::Serialize;
use whispernow_domain::ipc::{AppState, AudioLevel, Phase};

pub use config::{FilePillConfigStore, PillConfig, PillConfigStore, PillSize};
pub use logs::init_logging;
pub use tauri_host::{
    PROTOCOL_SCHEME, attach, handle_protocol, handle_window_event, hide_logs, hide_pill,
    hide_providers, observe_level, observe_state, open_logs, open_providers,
    suppresses_default_bar, toggle_visible,
};

use crate::overlay::MonitorArea;

/// Dependency-injected port to `WhisperNow`'s dictation backend and navigation.
pub trait PillDictationPort: Send + Sync {
    fn toggle_recording(&self);
    fn cancel_recording(&self);
    fn dismiss_error(&self);
    fn open_settings(&self);
}

/// Dependency-injected port to the OS floating window host.
pub trait PillWindowHost: Send + Sync {
    fn monitors(&self) -> Vec<MonitorArea>;
    fn set_visible(&self, visible: bool);
    fn set_bounds(&self, pos: (i32, i32), logical_size: (f64, f64));
    fn push_snapshot(&self, snapshot: &PillSnapshot);
    fn push_level(&self, level: AudioLevel);
    fn start_dragging(&self);
    fn nudge_by(&self, dx: i32, dy: i32) -> Option<(i32, i32)>;
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "JSON view snapshot flags map directly to pill UI toggles"
)]
pub struct PillSnapshot {
    pub phase: String,
    pub status: String,
    pub error: Option<String>,
    pub size: PillSize,
    pub visible: bool,
    pub click_to_toggle: bool,
    pub show_when_idle: bool,
    pub hide_default_bar: bool,
    pub logging_enabled: bool,
    pub sky_mode: bool,
    pub can_cancel: bool,
    pub has_session: bool,
    pub session: Option<u64>,
    pub menu_open: bool,
}

#[derive(Debug)]
struct PillInner {
    config: PillConfig,
    menu_open: bool,
    phase: Phase,
    error: Option<String>,
    last_position: Option<(i32, i32)>,
}

pub struct FloatingPillController {
    store: Arc<dyn PillConfigStore>,
    dictation: Arc<dyn PillDictationPort>,
    host: Arc<dyn PillWindowHost>,
    inner: Mutex<PillInner>,
}

impl FloatingPillController {
    #[must_use]
    pub fn new(
        store: Arc<dyn PillConfigStore>,
        dictation: Arc<dyn PillDictationPort>,
        host: Arc<dyn PillWindowHost>,
    ) -> Self {
        let config = store.load();
        let last_position = config.position;
        Self {
            store,
            dictation,
            host,
            inner: Mutex::new(PillInner {
                config,
                menu_open: false,
                phase: Phase::Idle,
                error: None,
                last_position,
            }),
        }
    }

    #[must_use]
    pub fn snapshot(&self) -> PillSnapshot {
        let inner = self.inner.lock().expect("floating pill lock poisoned");
        build_snapshot(&inner)
    }

    pub fn initialize_window(&self) {
        let (pos, logical, visible, snap) = {
            let mut inner = self.inner.lock().expect("floating pill lock poisoned");
            let active = is_active_phase(&inner.phase);
            let logical = active_logical_size(inner.config.size, inner.menu_open, active);
            let pos = self.resolve_position(&inner, logical);
            inner.last_position = Some(pos);
            let visible = should_show(&inner);
            (pos, logical, visible, build_snapshot(&inner))
        };
        self.host.set_bounds(pos, logical);
        self.host.set_visible(visible);
        self.host.push_snapshot(&snap);
    }

    pub fn handle_toggle_click(&self) -> bool {
        let (allowed, is_error) = {
            let inner = self.inner.lock().expect("floating pill lock poisoned");
            (inner.config.click_to_toggle, inner.phase == Phase::Error)
        };
        if !allowed {
            return false;
        }
        if is_error {
            self.dictation.dismiss_error();
        }
        self.dictation.toggle_recording();
        true
    }

    pub fn handle_cancel_click(&self) {
        let is_error = self
            .inner
            .lock()
            .expect("floating pill lock poisoned")
            .phase
            == Phase::Error;
        if is_error {
            self.dictation.dismiss_error();
        } else {
            self.dictation.cancel_recording();
        }
    }

    pub fn open_settings(&self) {
        self.dictation.open_settings();
    }

    pub fn start_dragging(&self) {
        self.host.start_dragging();
    }

    pub fn nudge_by(&self, dx: i32, dy: i32) {
        if let Some(pos) = self.host.nudge_by(dx, dy) {
            self.record_moved(pos);
        }
    }

    pub fn set_size(&self, size: PillSize) {
        let (pos, logical, snap, cfg) = {
            let mut inner = self.inner.lock().expect("floating pill lock poisoned");
            let active = is_active_phase(&inner.phase);
            let old_logical = active_logical_size(inner.config.size, inner.menu_open, active);
            let new_logical = active_logical_size(size, inner.menu_open, active);
            let monitors = self.host.monitors();
            let current_pos = self.resolve_position(&inner, old_logical);
            let next_pos =
                geometry::resize_around_center(current_pos, old_logical, new_logical, &monitors);
            inner.config.size = size;
            inner.config.position = Some(next_pos);
            inner.last_position = Some(next_pos);
            (
                next_pos,
                new_logical,
                build_snapshot(&inner),
                inner.config.clone(),
            )
        };
        let _ = self.store.save(&cfg);
        self.host.set_bounds(pos, logical);
        self.host.push_snapshot(&snap);
    }

    pub fn set_menu_open(&self, open: bool) {
        let (pos, logical, snap) = {
            let mut inner = self.inner.lock().expect("floating pill lock poisoned");
            if inner.menu_open == open {
                return;
            }
            let active = is_active_phase(&inner.phase);
            let old_logical = active_logical_size(inner.config.size, inner.menu_open, active);
            let new_logical = active_logical_size(inner.config.size, open, active);
            let monitors = self.host.monitors();
            let current_pos = self.resolve_position(&inner, old_logical);
            let next_pos = geometry::clamp_origin(current_pos, new_logical, &monitors);
            inner.menu_open = open;
            inner.last_position = Some(next_pos);
            (next_pos, new_logical, build_snapshot(&inner))
        };
        self.host.set_bounds(pos, logical);
        self.host.push_snapshot(&snap);
    }

    pub fn set_visible(&self, visible: bool) {
        let (pos, logical, show, snap, cfg) = {
            let mut inner = self.inner.lock().expect("floating pill lock poisoned");
            inner.config.visible = visible;
            if !visible {
                inner.menu_open = false;
            }
            let active = is_active_phase(&inner.phase);
            let logical = active_logical_size(inner.config.size, inner.menu_open, active);
            let pos = self.resolve_position(&inner, logical);
            inner.last_position = Some(pos);
            (
                pos,
                logical,
                should_show(&inner),
                build_snapshot(&inner),
                inner.config.clone(),
            )
        };
        let _ = self.store.save(&cfg);
        if show {
            self.host.set_bounds(pos, logical);
        }
        self.host.set_visible(show);
        self.host.push_snapshot(&snap);
    }

    pub fn toggle_visible(&self) {
        let next = !self
            .inner
            .lock()
            .expect("floating pill lock poisoned")
            .config
            .visible;
        self.set_visible(next);
    }

    pub fn set_click_to_toggle(&self, enabled: bool) {
        let (snap, cfg) = {
            let mut inner = self.inner.lock().expect("floating pill lock poisoned");
            inner.config.click_to_toggle = enabled;
            (build_snapshot(&inner), inner.config.clone())
        };
        let _ = self.store.save(&cfg);
        self.host.push_snapshot(&snap);
    }

    pub fn set_show_when_idle(&self, enabled: bool) {
        let (show, snap, cfg) = {
            let mut inner = self.inner.lock().expect("floating pill lock poisoned");
            inner.config.show_when_idle = enabled;
            (
                should_show(&inner),
                build_snapshot(&inner),
                inner.config.clone(),
            )
        };
        let _ = self.store.save(&cfg);
        self.host.set_visible(show);
        self.host.push_snapshot(&snap);
    }

    pub fn set_logging_enabled(&self, enabled: bool) {
        let (snap, cfg) = {
            let mut inner = self.inner.lock().expect("floating pill lock poisoned");
            inner.config.logging_enabled = enabled;
            (build_snapshot(&inner), inner.config.clone())
        };
        logs::global_buffer().set_enabled(enabled);
        let _ = self.store.save(&cfg);
        self.host.push_snapshot(&snap);
    }

    pub fn set_hide_default_bar(&self, enabled: bool) {
        let (snap, cfg) = {
            let mut inner = self.inner.lock().expect("floating pill lock poisoned");
            inner.config.hide_default_bar = enabled;
            (build_snapshot(&inner), inner.config.clone())
        };
        let _ = self.store.save(&cfg);
        self.host.push_snapshot(&snap);
    }

    pub fn set_sky_mode(&self, enabled: bool) {
        let (snap, cfg) = {
            let mut inner = self.inner.lock().expect("floating pill lock poisoned");
            inner.config.sky_mode = enabled;
            (build_snapshot(&inner), inner.config.clone())
        };
        let _ = self.store.save(&cfg);
        self.host.push_snapshot(&snap);
    }

    #[must_use]
    pub fn sky_mode(&self) -> bool {
        self.inner
            .lock()
            .expect("floating pill lock poisoned")
            .config
            .sky_mode
    }

    #[must_use]
    pub fn suppresses_default_bar(&self) -> bool {
        let inner = self.inner.lock().expect("floating pill lock poisoned");
        inner.config.visible && inner.config.hide_default_bar
    }

    #[must_use]
    pub fn logging_enabled(&self) -> bool {
        self.inner
            .lock()
            .expect("floating pill lock poisoned")
            .config
            .logging_enabled
    }

    pub fn reset_position(&self) {
        let (pos, logical, snap, cfg) = {
            let mut inner = self.inner.lock().expect("floating pill lock poisoned");
            inner.config.position = None;
            inner.menu_open = false;
            let active = is_active_phase(&inner.phase);
            let logical = active_logical_size(inner.config.size, false, active);
            let pos = self.resolve_position(&inner, logical);
            inner.last_position = Some(pos);
            (pos, logical, build_snapshot(&inner), inner.config.clone())
        };
        let _ = self.store.save(&cfg);
        self.host.set_bounds(pos, logical);
        self.host.push_snapshot(&snap);
    }

    pub fn record_moved(&self, pos: (i32, i32)) {
        let cfg = {
            let mut inner = self.inner.lock().expect("floating pill lock poisoned");
            // Do not overwrite user's resting position while temporarily expanded for menu.
            if inner.menu_open {
                return;
            }
            if inner.config.position == Some(pos) {
                return;
            }
            inner.config.position = Some(pos);
            inner.last_position = Some(pos);
            inner.config.clone()
        };
        let _ = self.store.save(&cfg);
    }

    pub fn observe_state(&self, state: &AppState) {
        let (show, resize_to, snap) = {
            let mut inner = self.inner.lock().expect("floating pill lock poisoned");
            let was_active = is_active_phase(&inner.phase);
            let old_logical = active_logical_size(inner.config.size, inner.menu_open, was_active);
            inner.phase = state.phase.clone();
            inner.error = state.error.as_ref().map(|e| e.summary.clone());
            let now_active = is_active_phase(&inner.phase);
            let resize_to = if now_active != was_active && !inner.menu_open {
                let new_logical = active_logical_size(inner.config.size, false, now_active);
                let monitors = self.host.monitors();
                let current_pos = self.resolve_position(&inner, old_logical);
                let next_pos = geometry::resize_around_center(
                    current_pos,
                    old_logical,
                    new_logical,
                    &monitors,
                );
                inner.last_position = Some(next_pos);
                Some((next_pos, new_logical))
            } else {
                None
            };
            (should_show(&inner), resize_to, build_snapshot(&inner))
        };
        if let Some((pos, logical)) = resize_to {
            self.host.set_bounds(pos, logical);
        }
        self.host.set_visible(show);
        self.host.push_snapshot(&snap);
    }

    pub fn observe_level(&self, level: AudioLevel) {
        let forward = {
            let inner = self.inner.lock().expect("floating pill lock poisoned");
            should_show(&inner) && matches!(inner.phase, Phase::Recording { .. })
        };
        if forward {
            self.host.push_level(level);
        }
    }

    fn resolve_position(&self, inner: &PillInner, logical: (f64, f64)) -> (i32, i32) {
        let monitors = self.host.monitors();
        if let Some(saved) = inner.last_position.or(inner.config.position) {
            return geometry::clamp_origin(saved, logical, &monitors);
        }
        if let Some(primary) = monitors.first() {
            return geometry::default_origin(primary, inner.config.size);
        }
        (40, 40)
    }
}

const fn is_active_phase(phase: &Phase) -> bool {
    matches!(
        phase,
        Phase::Recording { .. } | Phase::Processing { .. } | Phase::Error
    )
}

const fn active_logical_size(size: PillSize, menu_open: bool, active: bool) -> (f64, f64) {
    if menu_open {
        size.menu_logical_size()
    } else {
        size.logical_size_for(active)
    }
}

const fn should_show(inner: &PillInner) -> bool {
    if !inner.config.visible {
        return false;
    }
    if inner.config.show_when_idle {
        return true;
    }
    !matches!(
        inner.phase,
        Phase::Idle | Phase::Paused | Phase::ClearingData | Phase::Updating
    )
}

fn build_snapshot(inner: &PillInner) -> PillSnapshot {
    let (phase_name, status, can_cancel, session) = match &inner.phase {
        Phase::Idle => ("idle", "Click to talk", false, None),
        Phase::Recording { session, .. } => ("listening", "Listening", true, Some(*session)),
        Phase::Processing { cleaning_up: false } => ("transcribing", "Transcribing…", true, None),
        Phase::Processing { cleaning_up: true } => ("cleaning_up", "Cleaning up…", true, None),
        Phase::Paused => ("paused", "Paused", false, None),
        Phase::ClearingData => ("paused", "Clearing…", false, None),
        Phase::Updating => ("paused", "Updating…", false, None),
        Phase::Error => (
            "error",
            inner.error.as_deref().unwrap_or("Error"),
            true,
            None,
        ),
    };
    PillSnapshot {
        phase: phase_name.to_owned(),
        status: status.to_owned(),
        error: inner.error.clone(),
        size: inner.config.size,
        visible: inner.config.visible,
        click_to_toggle: inner.config.click_to_toggle,
        show_when_idle: inner.config.show_when_idle,
        hide_default_bar: inner.config.hide_default_bar,
        logging_enabled: inner.config.logging_enabled,
        sky_mode: inner.config.sky_mode,
        can_cancel,
        has_session: session.is_some(),
        session,
        menu_open: inner.menu_open,
    }
}
