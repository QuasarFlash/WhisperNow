//! Modular, dependency-injected `Hey Sky` / `SkyCUA Mesh` voice command interceptor.
//!
//! When a dictated transcript starts with `"Hey Sky"` (or `"OK Sky"` / `"Sky,"`), OR when
//! **Sky Mode** is toggled ON from the Floating Pill, the command is dispatched directly to
//! `http://127.0.0.1:8769/voice` instead of being pasted into the active window.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use whispernow_domain::ProviderEndpoint;

pub const DEFAULT_SKYCUA_ENDPOINT: &str = "http://127.0.0.1:8769/voice";
pub const DEFAULT_SKY_WAKE: &str = "hey sky";

/// Dependency-injected transport port for dispatching voice commands to `SkyCUA Mesh`.
pub trait SkyCuaDispatchPort: Send + Sync {
    fn dispatch(&self, command: &str, endpoint: &str) -> Result<(), String>;
}

pub struct HttpSkyCuaDispatcher;

impl SkyCuaDispatchPort for HttpSkyCuaDispatcher {
    fn dispatch(&self, command: &str, endpoint: &str) -> Result<(), String> {
        let validated = ProviderEndpoint::parse(endpoint)
            .map_err(|err| format!("Invalid SkyCUA endpoint: {err}"))?;
        let url = validated.expose_url().to_owned();
        let body = serde_json::json!({
            "text": command,
            "source": "whispernow-pill",
            "execute": true,
            "dry_run": false,
        });
        // Non-blocking background dispatch so WhisperNow Pill returns to Idle immediately.
        tauri::async_runtime::spawn(async move {
            let Ok(client) = reqwest::Client::builder()
                .timeout(Duration::from_secs(180))
                .redirect(reqwest::redirect::Policy::none())
                .build()
            else {
                tracing::warn!("SkyCUA HTTP client unavailable");
                return;
            };
            let mut req = client.post(&url).json(&body);
            if let Ok(token) = std::env::var("SKYCUA_MESH_TOKEN")
                && !token.trim().is_empty()
            {
                req = req.bearer_auth(token.trim());
            }
            match req.send().await {
                Ok(resp) if resp.status().is_success() => {
                    tracing::info!(status = %resp.status(), "SkyCUA Mesh executed voice command");
                }
                Ok(resp) => {
                    tracing::warn!(status = %resp.status(), "SkyCUA Mesh returned non-success status");
                }
                Err(err) => {
                    tracing::warn!(%err, "SkyCUA Mesh unreachable at configured endpoint");
                }
            }
        });
        Ok(())
    }
}

/// Checks whether `transcript` should be intercepted and routed to `SkyCUA Mesh`.
///
/// - When `sky_mode` is `true`, every non-empty transcript routes to `SkyCUA` (stripping any
///   optional wake prefix like `"Hey Sky,"`).
/// - When `sky_mode` is `false`, only transcripts starting with `wake_phrase` (or common
///   variants `"hey sky"`, `"ok sky"`, `"okay sky"`, `"hey skye"`, `"sky,"`) route to `SkyCUA`.
#[must_use]
pub fn match_sky_command(transcript: &str, wake_phrase: &str, sky_mode: bool) -> Option<String> {
    let trimmed = transcript.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(cmd) = strip_wake_prefix(trimmed, wake_phrase) {
        return (!cmd.is_empty()).then_some(cmd);
    }
    if sky_mode {
        return Some(trimmed.to_owned());
    }
    None
}

fn strip_wake_prefix(raw: &str, wake_phrase: &str) -> Option<String> {
    let lower = raw.to_ascii_lowercase();
    let custom = wake_phrase.trim().to_ascii_lowercase();
    let mut prefixes: Vec<&str> = Vec::new();
    if !custom.is_empty() {
        prefixes.push(&custom);
    }
    for builtin in ["hey skye", "hey sky", "okay sky", "ok sky", "hi sky", "sky"] {
        if !prefixes.contains(&builtin) {
            prefixes.push(builtin);
        }
    }
    for prefix in prefixes {
        if let Some(rest) = lower.strip_prefix(prefix) {
            let boundary = rest
                .chars()
                .next()
                .is_none_or(|c| !c.is_ascii_alphanumeric());
            if !boundary {
                continue;
            }
            // For bare "sky", require punctuation or at least 2 trailing words so normal
            // sentences like "Sky is blue" aren't swallowed when sky_mode is OFF.
            if prefix == "sky" {
                let has_punct = rest.starts_with([',', ':', '!']);
                let tail = raw[prefix.len()..].trim_start_matches(|c: char| {
                    c.is_whitespace() || matches!(c, ',' | ':' | '!' | '.' | '-')
                });
                let low_tail = tail.to_ascii_lowercase();
                let verb_like = [
                    "open ", "launch ", "write ", "click ", "scroll ", "tile ", "create ", "take ",
                    "search ", "go to ",
                ]
                .iter()
                .any(|v| low_tail.starts_with(v));
                if !has_punct && !verb_like {
                    continue;
                }
            }
            let sliced = raw[prefix.len()..].trim_start_matches(|c: char| {
                c.is_whitespace() || matches!(c, ',' | ':' | '!' | '.' | '-')
            });
            return Some(sliced.trim().to_owned());
        }
    }
    None
}

pub struct SkyCuaRouter {
    sky_mode: AtomicBool,
    endpoint: Mutex<String>,
    wake_phrase: Mutex<String>,
    dispatcher: Arc<dyn SkyCuaDispatchPort>,
}

impl SkyCuaRouter {
    #[must_use]
    pub fn new(sky_mode: bool, dispatcher: Arc<dyn SkyCuaDispatchPort>) -> Self {
        Self {
            sky_mode: AtomicBool::new(sky_mode),
            endpoint: Mutex::new(DEFAULT_SKYCUA_ENDPOINT.to_owned()),
            wake_phrase: Mutex::new(DEFAULT_SKY_WAKE.to_owned()),
            dispatcher,
        }
    }

    #[must_use]
    pub fn sky_mode(&self) -> bool {
        self.sky_mode.load(Ordering::Relaxed)
    }

    pub fn set_sky_mode(&self, enabled: bool) {
        self.sky_mode.store(enabled, Ordering::Relaxed);
    }

    /// Returns `true` if `transcript` was intercepted and dispatched to `SkyCUA Mesh`.
    #[must_use]
    pub fn maybe_dispatch(&self, transcript: &str) -> bool {
        let wake = self
            .wake_phrase
            .lock()
            .expect("sky wake lock poisoned")
            .clone();
        let Some(cmd) = match_sky_command(transcript, &wake, self.sky_mode()) else {
            return false;
        };
        let ep = self
            .endpoint
            .lock()
            .expect("sky endpoint lock poisoned")
            .clone();
        match self.dispatcher.dispatch(&cmd, &ep) {
            Ok(()) => {
                tracing::info!(
                    sky_mode = self.sky_mode(),
                    "routed voice command to SkyCUA Mesh"
                );
                true
            }
            Err(err) => {
                tracing::warn!(%err, "SkyCUA Mesh dispatch rejected");
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct RecordingDispatcher(Mutex<Vec<(String, String)>>);

    impl SkyCuaDispatchPort for RecordingDispatcher {
        fn dispatch(&self, command: &str, endpoint: &str) -> Result<(), String> {
            self.0
                .lock()
                .expect("rec lock")
                .push((command.to_owned(), endpoint.to_owned()));
            Ok(())
        }
    }

    #[test]
    fn matches_hey_sky_without_swallowing_normal_dictation() {
        assert_eq!(
            match_sky_command("Hey Sky, open Word and write an essay.", "hey sky", false),
            Some("open Word and write an essay.".to_owned())
        );
        assert_eq!(
            match_sky_command("OK Sky open Chrome", "hey sky", false),
            Some("open Chrome".to_owned())
        );
        assert_eq!(
            match_sky_command("Sky, tile Word and Chrome", "hey sky", false),
            Some("tile Word and Chrome".to_owned())
        );
        assert_eq!(
            match_sky_command("Sky is blue today.", "hey sky", false),
            None
        );
        assert_eq!(
            match_sky_command("Please send the report on Friday.", "hey sky", false),
            None
        );
    }

    #[test]
    fn sky_mode_routes_all_utterances_and_strips_optional_prefix() {
        let disp = Arc::new(RecordingDispatcher(Mutex::new(Vec::new())));
        let router = SkyCuaRouter::new(false, Arc::clone(&disp) as Arc<dyn SkyCuaDispatchPort>);

        assert!(!router.maybe_dispatch("regular dictated text"));
        assert!(router.maybe_dispatch("Hey Sky, take a screenshot"));

        router.set_sky_mode(true);
        assert!(router.maybe_dispatch("open chrome and go to youtube.com"));
        assert!(router.maybe_dispatch("Hey Sky, open notepad"));

        let calls = disp.0.lock().expect("rec lock");
        assert_eq!(calls.len(), 3);
        assert_eq!(calls[0].0, "take a screenshot");
        assert_eq!(calls[1].0, "open chrome and go to youtube.com");
        assert_eq!(calls[2].0, "open notepad");
    }
}
