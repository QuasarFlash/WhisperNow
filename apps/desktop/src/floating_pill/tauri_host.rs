use std::sync::Arc;

use serde::Deserialize;
use tauri::{
    LogicalSize, Manager as _, PhysicalPosition, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    WindowEvent,
    http::{Method, Request, Response, StatusCode, header},
};
use whispernow_domain::ipc::{AudioLevel, RecordingTrigger};

use crate::gateway::Gateway;
use crate::overlay::{MonitorArea, monitor_areas};

use super::{
    FilePillConfigStore, FloatingPillController, PillDictationPort, PillSize, PillSnapshot,
    PillWindowHost,
};

pub const FLOATING_PILL_WINDOW: &str = "floating-pill";
pub const PROTOCOL_SCHEME: &str = "wnpill";

const PILL_HTML: &str = include_str!("pill.html");
const PILL_CSS: &str = include_str!("pill.css");
const PILL_JS: &str = include_str!("pill.js");

const PILL_CSP: &str =
    "default-src 'self'; script-src 'self'; style-src 'self'; connect-src 'self'";

struct GatewayDictationPort {
    app: tauri::AppHandle,
}

impl PillDictationPort for GatewayDictationPort {
    fn toggle_recording(&self) {
        let Some(gateway) = self.app.try_state::<Gateway>() else {
            return;
        };
        if let Err(error) = gateway
            .backend
            .dictation
            .shortcut_pressed(RecordingTrigger::Toggle)
        {
            tracing::warn!(code = error.code, "floating pill toggle was ignored");
        }
    }

    fn cancel_recording(&self) {
        let Some(gateway) = self.app.try_state::<Gateway>() else {
            return;
        };
        if let Err(error) = gateway.backend.dictation.cancel() {
            tracing::debug!(code = error.code, "floating pill cancel was ignored");
        }
    }

    fn dismiss_error(&self) {
        if let Some(gateway) = self.app.try_state::<Gateway>() {
            gateway.backend.state.dismiss_error();
        }
    }

    fn open_settings(&self) {
        crate::show_settings_window(&self.app);
    }
}

struct TauriPillHost {
    app: tauri::AppHandle,
}

impl TauriPillHost {
    fn with_window(&self, op: impl FnOnce(&WebviewWindow) + Send + 'static) {
        crate::on_window(&self.app, FLOATING_PILL_WINDOW, op);
    }
}

impl PillWindowHost for TauriPillHost {
    fn monitors(&self) -> Vec<MonitorArea> {
        let primary = self.app.primary_monitor().ok().flatten().map(|m| {
            (
                m.position().x,
                m.position().y,
                m.size().width,
                m.size().height,
            )
        });
        let mut list = monitor_areas(&self.app);
        list.sort_by_key(|m| {
            let key = (m.bounds.x, m.bounds.y, m.bounds.width, m.bounds.height);
            Some(key) != primary
        });
        list
    }

    fn set_visible(&self, visible: bool) {
        self.with_window(move |window| {
            let result = if visible {
                window.show()
            } else {
                window.hide()
            };
            if let Err(error) = result {
                tracing::warn!(%error, visible, "floating pill visibility change failed");
            }
        });
    }

    fn set_bounds(&self, pos: (i32, i32), logical_size: (f64, f64)) {
        self.with_window(move |window| {
            // Set position first so logical size applies at the destination monitor's DPI.
            let placed = window
                .set_position(PhysicalPosition::new(pos.0, pos.1))
                .and_then(|()| window.set_size(LogicalSize::new(logical_size.0, logical_size.1)));
            if let Err(error) = placed {
                tracing::warn!(%error, "floating pill bounds could not be updated");
            }
        });
    }

    fn push_snapshot(&self, snapshot: &PillSnapshot) {
        let Ok(json) = serde_json::to_string(snapshot) else {
            return;
        };
        let script = format!("window.__wnPill && window.__wnPill.onState({json});");
        self.with_window(move |window| {
            let _ = window.eval(&script);
        });
    }

    fn push_level(&self, level: AudioLevel) {
        let Ok(json) = serde_json::to_string(&level) else {
            return;
        };
        let script = format!("window.__wnPill && window.__wnPill.onLevel({json});");
        self.with_window(move |window| {
            let _ = window.eval(&script);
        });
    }

    fn start_dragging(&self) {
        self.with_window(|window| {
            if let Err(error) = window.start_dragging() {
                tracing::debug!(%error, "floating pill drag could not start");
            }
        });
    }

    fn nudge_by(&self, dx: i32, dy: i32) -> Option<(i32, i32)> {
        let window = self.app.get_webview_window(FLOATING_PILL_WINDOW)?;
        let current = window.outer_position().ok()?;
        let next = (current.x.saturating_add(dx), current.y.saturating_add(dy));
        let _ = window.set_position(PhysicalPosition::new(next.0, next.1));
        Some(next)
    }
}

/// Composes the DI controller, stores it in Tauri managed state, creates the frameless
/// non-focusable pill window, and initializes it from `<app_data_dir>/floating_pill.json`.
pub fn attach(app: &tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let data_dir = app.path().app_data_dir()?;
    let store = Arc::new(FilePillConfigStore::new(&data_dir));
    let dictation = Arc::new(GatewayDictationPort {
        app: app.handle().clone(),
    });
    let host = Arc::new(TauriPillHost {
        app: app.handle().clone(),
    });
    let controller = Arc::new(FloatingPillController::new(store, dictation, host));
    app.manage(Arc::clone(&controller));

    let url = format!("{PROTOCOL_SCHEME}://localhost/")
        .parse()
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;
    let initial_size = controller.snapshot().size.logical_size();
    let window =
        WebviewWindowBuilder::new(app, FLOATING_PILL_WINDOW, WebviewUrl::CustomProtocol(url))
            .title("WhisperNow Pill — Floating Pill")
            .inner_size(initial_size.0, initial_size.1)
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .always_on_top(true)
            .visible_on_all_workspaces(true)
            .focused(false)
            .focusable(false)
            .skip_taskbar(true)
            .resizable(false)
            .visible(false)
            .build()?;
    let _ = window;

    controller.initialize_window();
    Ok(())
}

pub fn observe_state(app: &tauri::AppHandle, state: &whispernow_domain::ipc::AppState) {
    if let Some(controller) = app.try_state::<Arc<FloatingPillController>>() {
        controller.observe_state(state);
    }
}

pub fn observe_level(app: &tauri::AppHandle, level: AudioLevel) {
    if let Some(controller) = app.try_state::<Arc<FloatingPillController>>() {
        controller.observe_level(level);
    }
}

pub fn toggle_visible(app: &tauri::AppHandle) {
    if let Some(controller) = app.try_state::<Arc<FloatingPillController>>() {
        controller.toggle_visible();
    }
}

pub fn hide_pill(app: &tauri::AppHandle) {
    crate::hide_window(app, FLOATING_PILL_WINDOW);
}

pub fn handle_window_event(window: &tauri::Window, event: &WindowEvent) -> bool {
    if window.label() != FLOATING_PILL_WINDOW {
        return false;
    }
    match event {
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            if let Some(controller) = window
                .app_handle()
                .try_state::<Arc<FloatingPillController>>()
            {
                controller.set_visible(false);
            }
            true
        }
        WindowEvent::Moved(pos) => {
            if let Some(controller) = window
                .app_handle()
                .try_state::<Arc<FloatingPillController>>()
            {
                let moved = (pos.x, pos.y);
                let ctrl = Arc::clone(controller.inner());
                tauri::async_runtime::spawn_blocking(move || ctrl.record_moved(moved));
            }
            true
        }
        _ => true,
    }
}

#[derive(Deserialize)]
struct SizeBody {
    size: String,
}

#[derive(Deserialize)]
struct MenuBody {
    open: bool,
}

#[derive(Deserialize)]
struct OptionsBody {
    click_to_toggle: Option<bool>,
    show_when_idle: Option<bool>,
}

#[derive(Deserialize)]
struct MoveBody {
    dx: i32,
    dy: i32,
}

/// Serves embedded pill assets and same-origin JSON API routes for the floating pill webview.
#[must_use]
#[expect(
    clippy::needless_pass_by_value,
    reason = "signature required by tauri::Builder::register_uri_scheme_protocol"
)]
pub fn handle_protocol<R: tauri::Runtime>(
    ctx: tauri::UriSchemeContext<'_, R>,
    request: Request<Vec<u8>>,
) -> Response<Vec<u8>> {
    let path = request.uri().path();
    let method = request.method();

    if method == Method::GET {
        match path {
            "/" | "/index.html" => {
                return static_response("text/html; charset=utf-8", PILL_HTML.as_bytes());
            }
            "/pill.css" => return static_response("text/css; charset=utf-8", PILL_CSS.as_bytes()),
            "/pill.js" => {
                return static_response(
                    "application/javascript; charset=utf-8",
                    PILL_JS.as_bytes(),
                );
            }
            "/api/state" => {
                let Some(ctrl) = ctx.app_handle().try_state::<Arc<FloatingPillController>>() else {
                    return json_response(
                        StatusCode::SERVICE_UNAVAILABLE,
                        r#"{"error":"not_ready"}"#,
                    );
                };
                let body =
                    serde_json::to_string(&ctrl.snapshot()).unwrap_or_else(|_| "{}".to_owned());
                return json_response(StatusCode::OK, &body);
            }
            _ => return json_response(StatusCode::NOT_FOUND, r#"{"error":"not_found"}"#),
        }
    }

    if method != Method::POST {
        return json_response(
            StatusCode::METHOD_NOT_ALLOWED,
            r#"{"error":"method_not_allowed"}"#,
        );
    }

    let Some(ctrl) = ctx.app_handle().try_state::<Arc<FloatingPillController>>() else {
        return json_response(StatusCode::SERVICE_UNAVAILABLE, r#"{"error":"not_ready"}"#);
    };
    let ctrl = Arc::clone(ctrl.inner());
    let body = request.body();

    match path {
        "/api/toggle" => {
            ctrl.handle_toggle_click();
        }
        "/api/cancel" => {
            ctrl.handle_cancel_click();
        }
        "/api/drag" => {
            ctrl.start_dragging();
        }
        "/api/move" => {
            if let Ok(req) = serde_json::from_slice::<MoveBody>(body) {
                ctrl.nudge_by(req.dx, req.dy);
            }
        }
        "/api/size" => {
            if let Ok(req) = serde_json::from_slice::<SizeBody>(body)
                && let Some(size) = PillSize::parse(&req.size)
            {
                ctrl.set_size(size);
            } else {
                return json_response(StatusCode::BAD_REQUEST, r#"{"error":"invalid_size"}"#);
            }
        }
        "/api/menu" => {
            if let Ok(req) = serde_json::from_slice::<MenuBody>(body) {
                ctrl.set_menu_open(req.open);
            }
        }
        "/api/options" => {
            if let Ok(req) = serde_json::from_slice::<OptionsBody>(body) {
                if let Some(v) = req.click_to_toggle {
                    ctrl.set_click_to_toggle(v);
                }
                if let Some(v) = req.show_when_idle {
                    ctrl.set_show_when_idle(v);
                }
            }
        }
        "/api/reset-position" => {
            ctrl.reset_position();
        }
        "/api/hide" => {
            ctrl.set_visible(false);
        }
        "/api/open-settings" => {
            ctrl.open_settings();
        }
        _ => return json_response(StatusCode::NOT_FOUND, r#"{"error":"not_found"}"#),
    }

    let snap = serde_json::to_string(&ctrl.snapshot()).unwrap_or_else(|_| "{}".to_owned());
    json_response(StatusCode::OK, &snap)
}

fn static_response(content_type: &str, bytes: &[u8]) -> Response<Vec<u8>> {
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CACHE_CONTROL, "no-store")
        .header("Content-Security-Policy", PILL_CSP)
        .body(bytes.to_vec())
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

fn json_response(status: StatusCode, json: &str) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .body(json.as_bytes().to_vec())
        .unwrap_or_else(|_| Response::new(Vec::new()))
}
