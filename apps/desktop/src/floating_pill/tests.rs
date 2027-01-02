use std::{
    io,
    sync::{Arc, Mutex},
};

use whispernow_domain::{
    WindowGeometry,
    ipc::{AppState, AudioLevel, ModelState, Phase, RecordingTrigger},
};

use crate::overlay::MonitorArea;

use super::{
    FloatingPillController, PillConfig, PillConfigStore, PillDictationPort, PillSize, PillSnapshot,
    PillWindowHost, geometry,
};

struct MemoryStore {
    config: Mutex<PillConfig>,
    saves: Mutex<usize>,
}

impl MemoryStore {
    fn new(config: PillConfig) -> Self {
        Self {
            config: Mutex::new(config),
            saves: Mutex::new(0),
        }
    }

    fn saved(&self) -> PillConfig {
        self.config.lock().expect("memory store lock").clone()
    }

    fn save_count(&self) -> usize {
        *self.saves.lock().expect("save count lock")
    }
}

impl PillConfigStore for MemoryStore {
    fn load(&self) -> PillConfig {
        self.saved()
    }

    fn save(&self, config: &PillConfig) -> io::Result<()> {
        *self.config.lock().expect("memory store lock") = config.clone();
        *self.saves.lock().expect("save count lock") += 1;
        Ok(())
    }
}

#[derive(Default)]
struct FakeDictation {
    toggles: Mutex<usize>,
    cancels: Mutex<usize>,
    dismisses: Mutex<usize>,
    settings_opens: Mutex<usize>,
}

impl PillDictationPort for FakeDictation {
    fn toggle_recording(&self) {
        *self.toggles.lock().expect("toggles lock") += 1;
    }

    fn cancel_recording(&self) {
        *self.cancels.lock().expect("cancels lock") += 1;
    }

    fn dismiss_error(&self) {
        *self.dismisses.lock().expect("dismisses lock") += 1;
    }

    fn open_settings(&self) {
        *self.settings_opens.lock().expect("settings lock") += 1;
    }
}

type RecordedBounds = ((i32, i32), (f64, f64));

struct FakeHost {
    monitors: Vec<MonitorArea>,
    visible: Mutex<Vec<bool>>,
    bounds: Mutex<Vec<RecordedBounds>>,
    snapshots: Mutex<Vec<PillSnapshot>>,
    levels: Mutex<Vec<AudioLevel>>,
}

impl FakeHost {
    fn new(monitors: Vec<MonitorArea>) -> Self {
        Self {
            monitors,
            visible: Mutex::new(Vec::new()),
            bounds: Mutex::new(Vec::new()),
            snapshots: Mutex::new(Vec::new()),
            levels: Mutex::new(Vec::new()),
        }
    }

    fn last_visible(&self) -> Option<bool> {
        self.visible.lock().expect("visible lock").last().copied()
    }

    fn last_bounds(&self) -> Option<((i32, i32), (f64, f64))> {
        self.bounds.lock().expect("bounds lock").last().copied()
    }
}

impl PillWindowHost for FakeHost {
    fn monitors(&self) -> Vec<MonitorArea> {
        self.monitors.clone()
    }

    fn set_visible(&self, visible: bool) {
        self.visible.lock().expect("visible lock").push(visible);
    }

    fn set_bounds(&self, pos: (i32, i32), logical_size: (f64, f64)) {
        self.bounds
            .lock()
            .expect("bounds lock")
            .push((pos, logical_size));
    }

    fn push_snapshot(&self, snapshot: &PillSnapshot) {
        self.snapshots
            .lock()
            .expect("snapshots lock")
            .push(snapshot.clone());
    }

    fn push_level(&self, level: AudioLevel) {
        self.levels.lock().expect("levels lock").push(level);
    }

    fn start_dragging(&self) {}

    fn nudge_by(&self, dx: i32, dy: i32) -> Option<(i32, i32)> {
        Some((100 + dx, 100 + dy))
    }
}

fn primary_monitor() -> MonitorArea {
    MonitorArea {
        bounds: WindowGeometry {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        },
        work_area: WindowGeometry {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        },
        scale_factor: 1.0,
    }
}

fn app_state(phase: Phase) -> AppState {
    AppState {
        phase,
        selected_model_id: whispernow_domain::ModelId::default(),
        model_state: ModelState::Ready,
        last_transcript: None,
        error: None,
        active_downloads: Vec::new(),
        setup_test: None,
        failed_download: None,
        cleanup_device: None,
    }
}

#[test]
fn click_to_toggle_starts_and_stops_when_enabled() {
    let store = Arc::new(MemoryStore::new(PillConfig::default()));
    let dictation = Arc::new(FakeDictation::default());
    let host = Arc::new(FakeHost::new(vec![primary_monitor()]));
    let ctrl = FloatingPillController::new(store, Arc::clone(&dictation) as _, host);

    assert!(ctrl.handle_toggle_click());
    assert!(ctrl.handle_toggle_click());
    assert_eq!(*dictation.toggles.lock().expect("toggles"), 2);

    ctrl.set_click_to_toggle(false);
    assert!(!ctrl.handle_toggle_click());
    assert_eq!(*dictation.toggles.lock().expect("toggles"), 2);
}

#[test]
fn size_presets_resize_around_center_and_persist() {
    let start_cfg = PillConfig {
        size: PillSize::Small,
        position: Some((500, 400)),
        ..PillConfig::default()
    };
    let store = Arc::new(MemoryStore::new(start_cfg));
    let dictation = Arc::new(FakeDictation::default());
    let host = Arc::new(FakeHost::new(vec![primary_monitor()]));
    let ctrl =
        FloatingPillController::new(Arc::clone(&store) as _, dictation, Arc::clone(&host) as _);

    ctrl.set_size(PillSize::Large);
    assert_eq!(store.saved().size, PillSize::Large);
    let (pos, logical) = host.last_bounds().expect("bounds set");
    assert_eq!(logical, PillSize::Large.logical_size());
    // Center of Small (500 + 136/2, 400 + 38/2) == (568, 419)
    // Center of Large (pos.0 + 284/2, pos.1 + 60/2) == (568, 419)
    assert_eq!((pos.0 + 142, pos.1 + 30), (568, 419));
}

#[test]
fn show_when_idle_controls_visibility_across_phases() {
    let store = Arc::new(MemoryStore::new(PillConfig {
        show_when_idle: false,
        ..PillConfig::default()
    }));
    let dictation = Arc::new(FakeDictation::default());
    let host = Arc::new(FakeHost::new(vec![primary_monitor()]));
    let ctrl = FloatingPillController::new(store, dictation, Arc::clone(&host) as _);

    ctrl.observe_state(&app_state(Phase::Idle));
    assert_eq!(host.last_visible(), Some(false));

    ctrl.observe_state(&app_state(Phase::Recording {
        trigger: RecordingTrigger::Toggle,
        session: 7,
    }));
    assert_eq!(host.last_visible(), Some(true));
    ctrl.observe_level(AudioLevel {
        rms: 0.25,
        elapsed_ms: 1200,
    });
    assert_eq!(host.levels.lock().expect("levels").len(), 1);

    ctrl.observe_state(&app_state(Phase::Idle));
    assert_eq!(host.last_visible(), Some(false));
}

#[test]
fn drag_position_persists_but_menu_expansion_does_not_overwrite_it() {
    let store = Arc::new(MemoryStore::new(PillConfig::default()));
    let dictation = Arc::new(FakeDictation::default());
    let host = Arc::new(FakeHost::new(vec![primary_monitor()]));
    let ctrl = FloatingPillController::new(Arc::clone(&store) as _, dictation, host);

    ctrl.record_moved((320, 240));
    assert_eq!(store.saved().position, Some((320, 240)));
    let count_before = store.save_count();

    ctrl.set_menu_open(true);
    ctrl.record_moved((320, 100));
    assert_eq!(store.saved().position, Some((320, 240)));
    assert_eq!(store.save_count(), count_before);
}

#[test]
fn clamp_origin_keeps_pill_inside_monitor_work_area() {
    let monitors = vec![primary_monitor()];
    let clamped = geometry::clamp_origin((5000, 5000), PillSize::Large.logical_size(), &monitors);
    assert_eq!(clamped, (1920 - 284, 1040 - 60));
    let neg = geometry::clamp_origin((-500, -200), PillSize::Medium.logical_size(), &monitors);
    assert_eq!(neg, (0, 0));
}

#[test]
fn suppresses_default_bar_only_when_pill_and_toggle_enabled() {
    let store = Arc::new(MemoryStore::new(PillConfig::default()));
    let dictation = Arc::new(FakeDictation::default());
    let host = Arc::new(FakeHost::new(vec![primary_monitor()]));
    let ctrl = FloatingPillController::new(store, dictation, host);

    assert!(ctrl.suppresses_default_bar());
    ctrl.set_hide_default_bar(false);
    assert!(!ctrl.suppresses_default_bar());
    ctrl.set_hide_default_bar(true);
    ctrl.set_visible(false);
    assert!(!ctrl.suppresses_default_bar());
}

#[test]
fn file_store_round_trips_config() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = super::FilePillConfigStore::new(dir.path());
    let cfg = PillConfig {
        visible: false,
        size: PillSize::Large,
        position: Some((123, 456)),
        click_to_toggle: false,
        show_when_idle: false,
        hide_default_bar: false,
        logging_enabled: false,
        sky_mode: true,
    };
    store.save(&cfg).expect("save config");
    assert_eq!(store.load(), cfg);
}

#[test]
fn sky_mode_toggles_and_persists() {
    let store = Arc::new(MemoryStore::new(PillConfig::default()));
    let dictation = Arc::new(FakeDictation::default());
    let host = Arc::new(FakeHost::new(vec![primary_monitor()]));
    let ctrl = FloatingPillController::new(Arc::clone(&store) as _, dictation, host);

    assert!(!ctrl.sky_mode());
    ctrl.set_sky_mode(true);
    assert!(ctrl.sky_mode());
    assert!(store.saved().sky_mode);
    ctrl.set_sky_mode(false);
    assert!(!ctrl.sky_mode());
    assert!(!store.saved().sky_mode);
}
