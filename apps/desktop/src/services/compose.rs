use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use whispernow_domain::{AppError, ErrorCategory};

use whispernow_core::{
    audio::AudioInput,
    llm::{LlmFuture, LlmRequest, LlmService},
};
use whispernow_platform::{
    AppPaths, CpalAudioInput, LocalCleanupService, ModelStore, SettingsLoad, SettingsStore,
    SherpaAsrEngine, silero_vad_model_path, silero_voice_activity,
};

use super::{
    Backend, Dictation, Events, StateCell,
    dictation::{AiCleanup, DictationParts},
    follow_cleanup_provider,
    history::{HistoryStore, OpenedHistory},
    models::ModelLibrary,
    output::Output,
    permissions::MicrophoneAccess,
    settings::SavedSettings,
    state::State,
};
use crate::floating_pill::{
    providers::{FileProviderStore, ProviderRegistry, ReqwestProviderProbe},
    skycua::{HttpSkyCuaDispatcher, SkyCuaDispatchPort, SkyCuaRouter},
};

pub(crate) struct Composition {
    pub(crate) backend: Backend,
    pub(crate) enable_autostart: bool,
}

impl Backend {
    pub(crate) fn compose(
        events: Events,
        native_wayland: bool,
        resource_dir: &Path,
        providers_dir: &Path,
    ) -> Result<Composition, AppError> {
        let paths = AppPaths::discover()
            .inspect_err(|error| tracing::warn!(%error, "application storage could not be found"))
            .map_err(|_| {
                AppError::new(
                    ErrorCategory::General,
                    "app_paths",
                    "Application storage is unavailable",
                )
            })?;
        let wayland_token_path = native_wayland.then(|| paths.wayland_remote_desktop_token_file());
        let output = Arc::new(Output::native(wayland_token_path));
        let audio: Arc<dyn AudioInput> = Arc::new(CpalAudioInput::new());
        let settings_paths = companion_settings_paths(&paths);
        let persistence = Arc::new(SettingsStore::new(settings_paths));
        let SettingsLoad {
            settings: persisted,
            notice: settings_notice,
            enable_autostart,
        } = persistence.load()?;
        let OpenedHistory {
            store: history,
            diagnostic: startup_history_warning,
        } = HistoryStore::open(paths.clone());
        let history = Arc::new(history);
        let llama_dir = llama_dir(resource_dir);
        let vad_model = silero_vad_model_path(resource_dir);
        let initial = State::new(persisted.selected_model_id().clone());
        let state = Arc::new(StateCell::new(initial, events));
        if let Some(warning) = startup_history_warning {
            state.publish_error(warning);
        }
        let settings = Arc::new(SavedSettings::new(
            Arc::clone(&persistence),
            Arc::clone(&state),
            persisted.clone(),
        ));
        settings.report_loaded(&persisted, settings_notice);
        let store = Arc::new(ModelStore::new(paths.clone()));
        store.sweep_stale();
        let cleanup_state = Arc::clone(&state);
        let local_cleanup = Arc::new(LocalCleanupService::new(
            llama_dir,
            Arc::clone(&store),
            move |device| cleanup_state.apply(|state| state.cleanup_device = device),
        ));
        follow_cleanup_provider(&local_cleanup, &persisted);
        let models = ModelLibrary::new(
            Arc::clone(&store),
            Arc::clone(&state),
            Arc::clone(&local_cleanup),
        );
        let providers = Arc::new(ProviderRegistry::new(
            Arc::new(FileProviderStore::new(providers_dir)),
            Arc::new(ReqwestProviderProbe),
        ));
        let cleanup = Arc::new(AiCleanup {
            service: Arc::new(ProviderRouter {
                local: Arc::clone(&local_cleanup),
            }),
            api_keys: persistence,
            custom_providers: Some(Arc::clone(&providers)),
        });
        let skycua = Arc::new(SkyCuaRouter::new(
            false,
            Arc::new(HttpSkyCuaDispatcher) as Arc<dyn SkyCuaDispatchPort>,
        ));
        let dictation = Dictation::spawn(DictationParts {
            state: Arc::clone(&state),
            settings: Arc::clone(&settings),
            history: Arc::clone(&history),
            audio: Arc::clone(&audio),
            models: store,
            voice_activity: Arc::new(move || silero_voice_activity(&vad_model)),
            cleanup,
            output: output.clone(),
            engine: Box::new(|| Box::new(SherpaAsrEngine::default())),
            skycua: Some(Arc::clone(&skycua)),
        })?;
        Ok(Composition {
            backend: Self {
                settings,
                history,
                audio,
                models,
                state,
                dictation,
                paths,
                output,
                microphone_access: MicrophoneAccess::default(),
                local_cleanup,
                providers,
                skycua,
            },
            enable_autostart,
        })
    }
}

/// Gives companion forks (like `WhisperNow Pill`) their own `settings.json` with a
/// non-conflicting default shortcut (`Ctrl+Shift+Space`) while still sharing the main
/// `WhisperNow` `models/` directory so 600+ MB ASR models are never duplicated.
fn companion_settings_paths(shared: &AppPaths) -> AppPaths {
    if std::env::var_os("WHISPERNOW_PILL_ISOLATED").is_none() {
        return shared.clone();
    }
    let Some(parent) = shared.config_dir().parent() else {
        return shared.clone();
    };
    let pill_root = parent.join("WhisperNowPill");
    let target = AppPaths::from_base_dirs(&pill_root, &pill_root);
    let dest = target.settings_file();
    if !dest.exists()
        && let Some(dir) = dest.parent()
        && std::fs::create_dir_all(dir).is_ok()
    {
        let mut seed = std::fs::read_to_string(shared.settings_file())
            .ok()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .unwrap_or_else(|| serde_json::json!({}));
        if let Some(obj) = seed.as_object_mut() {
            obj.insert(
                "recording_shortcut".to_owned(),
                serde_json::json!({ "modifiers": ["ctrl", "shift"], "key": "space" }),
            );
            obj.insert("setup".to_owned(), serde_json::json!("complete"));
            obj.insert("start_minimized".to_owned(), serde_json::json!(true));
        }
        if let Ok(json) = serde_json::to_string_pretty(&seed) {
            let _ = std::fs::write(&dest, json);
        }
    }
    target
}

/// On macOS the libraries sit in the bundle's `Contents/Frameworks/`, where they are signed. A
/// development build can point `WHISPERNOW_LLAMA_DIR` at a llama.cpp b12893 release instead.
fn llama_dir(resource_dir: &Path) -> PathBuf {
    if let Some(directory) = std::env::var_os("WHISPERNOW_LLAMA_DIR") {
        PathBuf::from(directory)
    } else if cfg!(target_os = "macos") {
        resource_dir.parent().map_or_else(
            || resource_dir.join("llama"),
            |contents| contents.join("Frameworks"),
        )
    } else {
        resource_dir.join("llama")
    }
}

struct ProviderRouter {
    local: Arc<LocalCleanupService>,
}

impl LlmService for ProviderRouter {
    fn complete(&self, request: LlmRequest) -> LlmFuture<'_> {
        match request {
            LlmRequest::Local {
                model,
                transcript,
                max_output_tokens,
                draft,
            } => Box::pin(
                self.local
                    .complete(model, transcript, max_output_tokens, draft),
            ),
            LlmRequest::Remote {
                target,
                api_key,
                prompt,
            } => Box::pin(whispernow_platform::complete(target, api_key, prompt)),
        }
    }
}
