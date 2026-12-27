//! Modular, dependency-injected Custom Model & Model Provider registry.
//!
//! Persists independently at `<app_data_dir>/custom_providers.json` so upstream
//! `WhisperNow` `settings.json` stays untouched and future upstream updates rebase cleanly.
//! Supports adding, editing, deleting, activating, testing, and JSON import/export of
//! providers and custom model lists across `openai-compat`, `ollama`, `openrouter`,
//! `anthropic`, and `local-gguf`.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

pub const PROVIDERS_FILE_NAME: &str = "custom_providers.json";

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProviderKind {
    #[default]
    OpenaiCompat,
    Ollama,
    Openrouter,
    Anthropic,
    LocalGguf,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct ModelProvider {
    pub id: String,
    pub name: String,
    pub kind: ProviderKind,
    pub base_url: String,
    pub fallback_url: String,
    pub api_key: String,
    pub default_model: String,
    pub models: Vec<String>,
    pub enabled: bool,
}

impl Default for ModelProvider {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            kind: ProviderKind::OpenaiCompat,
            base_url: String::new(),
            fallback_url: String::new(),
            api_key: String::new(),
            default_model: String::new(),
            models: Vec::new(),
            enabled: true,
        }
    }
}

/// Redacted view returned to the UI & JSON exports so API keys are never leaked.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ProviderView {
    pub id: String,
    pub name: String,
    pub kind: ProviderKind,
    pub base_url: String,
    pub fallback_url: String,
    pub has_api_key: bool,
    pub default_model: String,
    pub models: Vec<String>,
    pub enabled: bool,
    pub active: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct ProviderCatalog {
    pub schema_version: u32,
    pub active_provider_id: String,
    pub active_model: String,
    pub providers: Vec<ModelProvider>,
}

impl Default for ProviderCatalog {
    fn default() -> Self {
        Self {
            schema_version: 1,
            active_provider_id: "rbdebian-brain".to_owned(),
            active_model: "Qwen3-VL-8B-Thinking-Heretic".to_owned(),
            providers: default_providers(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct CatalogView {
    pub active_provider_id: String,
    pub active_model: String,
    pub providers: Vec<ProviderView>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ProbeResult {
    pub ok: bool,
    pub latency_ms: u64,
    pub url: String,
    pub models: Vec<String>,
    pub detail: String,
}

#[must_use]
pub fn default_providers() -> Vec<ModelProvider> {
    vec![
        ModelProvider {
            id: "rbdebian-brain".to_owned(),
            name: "RBdebian Brain".to_owned(),
            kind: ProviderKind::OpenaiCompat,
            base_url: "http://192.168.216.110:8110".to_owned(),
            fallback_url: "http://100.79.209.85:8110".to_owned(),
            api_key: String::new(),
            default_model: "Qwen3-VL-8B-Thinking-Heretic".to_owned(),
            models: vec![
                "Qwen3-VL-8B-Thinking-Heretic".to_owned(),
                "Cosmos3-Nano-VLM".to_owned(),
                "Gemma-4-E4B-Uncensored".to_owned(),
            ],
            enabled: true,
        },
        ModelProvider {
            id: "ollama-local".to_owned(),
            name: "Ollama (Local)".to_owned(),
            kind: ProviderKind::Ollama,
            base_url: "http://127.0.0.1:11434".to_owned(),
            fallback_url: String::new(),
            api_key: String::new(),
            default_model: "llama3.2".to_owned(),
            models: vec!["llama3.2".to_owned()],
            enabled: true,
        },
        ModelProvider {
            id: "lmstudio-local".to_owned(),
            name: "LM Studio / llama.cpp".to_owned(),
            kind: ProviderKind::OpenaiCompat,
            base_url: "http://127.0.0.1:1234/v1".to_owned(),
            fallback_url: String::new(),
            api_key: String::new(),
            default_model: "local-model".to_owned(),
            models: vec!["local-model".to_owned()],
            enabled: true,
        },
        ModelProvider {
            id: "openrouter".to_owned(),
            name: "OpenRouter".to_owned(),
            kind: ProviderKind::Openrouter,
            base_url: "https://openrouter.ai/api/v1".to_owned(),
            fallback_url: String::new(),
            api_key: String::new(),
            default_model: "openrouter/free".to_owned(),
            models: vec!["openrouter/free".to_owned()],
            enabled: false,
        },
    ]
}

/// Dependency-injected persistence port for custom providers.
pub trait ProviderStore: Send + Sync {
    fn load(&self) -> ProviderCatalog;
    fn save(&self, catalog: &ProviderCatalog) -> io::Result<()>;
}

/// Dependency-injected connectivity/model-discovery probe port.
pub trait ProviderProbePort: Send + Sync {
    fn probe(&self, provider: &ModelProvider) -> ProbeResult;
}

pub struct FileProviderStore {
    path: PathBuf,
}

impl FileProviderStore {
    #[must_use]
    pub fn new(app_data_dir: &Path) -> Self {
        Self {
            path: app_data_dir.join(PROVIDERS_FILE_NAME),
        }
    }
}

impl ProviderStore for FileProviderStore {
    fn load(&self) -> ProviderCatalog {
        let Ok(raw) = fs::read_to_string(&self.path) else {
            return ProviderCatalog::default();
        };
        serde_json::from_str::<ProviderCatalog>(raw.trim_start_matches('\u{feff}'))
            .unwrap_or_default()
    }

    fn save(&self, catalog: &ProviderCatalog) -> io::Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(catalog)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, json)?;
        fs::rename(&tmp, &self.path)
    }
}

pub struct ReqwestProviderProbe;

impl ProviderProbePort for ReqwestProviderProbe {
    fn probe(&self, provider: &ModelProvider) -> ProbeResult {
        if provider.kind == ProviderKind::LocalGguf {
            let exists = Path::new(&provider.base_url).exists();
            return ProbeResult {
                ok: exists,
                latency_ms: 0,
                url: provider.base_url.clone(),
                models: if exists {
                    provider.models.clone()
                } else {
                    Vec::new()
                },
                detail: if exists {
                    "Local GGUF path found".to_owned()
                } else {
                    "Local GGUF path not found".to_owned()
                },
            };
        }

        let mut urls = Vec::new();
        if !provider.base_url.is_empty() {
            urls.push(provider.base_url.clone());
        }
        if !provider.fallback_url.is_empty() {
            urls.push(provider.fallback_url.clone());
        }
        let Ok(client) = reqwest::Client::builder()
            .timeout(Duration::from_secs(4))
            .build()
        else {
            return ProbeResult {
                ok: false,
                latency_ms: 0,
                url: String::new(),
                models: Vec::new(),
                detail: "HTTP client unavailable".to_owned(),
            };
        };

        let mut last_err = "No endpoint URL configured".to_owned();
        for base in urls {
            let endpoint = probe_endpoint(provider.kind, &base);
            let started = Instant::now();
            let mut req = client.get(&endpoint);
            if !provider.api_key.is_empty() {
                if provider.kind == ProviderKind::Anthropic {
                    req = req.header("x-api-key", &provider.api_key);
                } else {
                    req = req.bearer_auth(&provider.api_key);
                }
            }
            let sent = tauri::async_runtime::block_on(async {
                let resp = req.send().await?;
                let status = resp.status();
                let text = resp.text().await.unwrap_or_default();
                Ok::<_, reqwest::Error>((status, text))
            });
            match sent {
                Ok((status, text)) if status.is_success() => {
                    let latency_ms =
                        u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
                    let models = parse_models_json(provider.kind, &text);
                    return ProbeResult {
                        ok: true,
                        latency_ms,
                        url: base,
                        detail: format!("Connected ({latency_ms} ms, {} models)", models.len()),
                        models,
                    };
                }
                Ok((status, _)) => {
                    last_err = format!("HTTP {status} from {endpoint}");
                }
                Err(err) => {
                    last_err = format!("{endpoint}: {err}");
                }
            }
        }
        ProbeResult {
            ok: false,
            latency_ms: 0,
            url: provider.base_url.clone(),
            models: Vec::new(),
            detail: last_err,
        }
    }
}

fn probe_endpoint(kind: ProviderKind, base: &str) -> String {
    let clean = base.trim_end_matches('/');
    match kind {
        ProviderKind::Ollama => format!("{clean}/api/tags"),
        ProviderKind::OpenaiCompat | ProviderKind::Openrouter | ProviderKind::Anthropic => {
            if clean.ends_with("/v1") {
                format!("{clean}/models")
            } else {
                format!("{clean}/v1/models")
            }
        }
        ProviderKind::LocalGguf => clean.to_owned(),
    }
}

fn parse_models_json(kind: ProviderKind, raw: &str) -> Vec<String> {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(raw) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    match kind {
        ProviderKind::Ollama => {
            if let Some(arr) = val.get("models").and_then(serde_json::Value::as_array) {
                for item in arr {
                    if let Some(name) = item.get("name").and_then(serde_json::Value::as_str) {
                        out.push(name.to_owned());
                    }
                }
            }
        }
        _ => {
            if let Some(arr) = val.get("data").and_then(serde_json::Value::as_array) {
                for item in arr {
                    if let Some(id) = item.get("id").and_then(serde_json::Value::as_str) {
                        out.push(id.to_owned());
                    }
                }
            } else if let Some(arr) = val.get("models").and_then(serde_json::Value::as_array) {
                for item in arr {
                    if let Some(id) = item
                        .as_str()
                        .or_else(|| item.get("id").and_then(serde_json::Value::as_str))
                    {
                        out.push(id.to_owned());
                    }
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out.truncate(120);
    out
}

pub fn slug_id(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('-');
    let id = trimmed.chars().take(40).collect::<String>();
    if id.is_empty() {
        "custom-provider".to_owned()
    } else {
        id
    }
}

pub fn sanitize_provider(mut p: ModelProvider) -> Result<ModelProvider, &'static str> {
    p.name = p.name.trim().chars().take(64).collect();
    p.base_url = p.base_url.trim().trim_end_matches('/').to_owned();
    p.fallback_url = p.fallback_url.trim().trim_end_matches('/').to_owned();
    p.default_model = p.default_model.trim().to_owned();
    p.api_key = p.api_key.trim().to_owned();
    if p.name.is_empty() {
        return Err("Provider name is required");
    }
    if p.base_url.is_empty() {
        return Err("Base URL or path is required");
    }
    if p.id.trim().is_empty() {
        p.id = slug_id(&p.name);
    } else {
        p.id = slug_id(&p.id);
    }
    p.models = p
        .models
        .into_iter()
        .map(|m| m.trim().to_owned())
        .filter(|m| !m.is_empty())
        .collect();
    if !p.default_model.is_empty() && !p.models.contains(&p.default_model) {
        p.models.insert(0, p.default_model.clone());
    }
    if p.default_model.is_empty()
        && let Some(first) = p.models.first()
    {
        p.default_model.clone_from(first);
    }
    p.models.dedup();
    Ok(p)
}

pub struct ProviderRegistry {
    store: Arc<dyn ProviderStore>,
    probe: Arc<dyn ProviderProbePort>,
    catalog: Mutex<ProviderCatalog>,
}

impl ProviderRegistry {
    #[must_use]
    pub fn new(store: Arc<dyn ProviderStore>, probe: Arc<dyn ProviderProbePort>) -> Self {
        let catalog = store.load();
        Self {
            store,
            probe,
            catalog: Mutex::new(catalog),
        }
    }

    #[must_use]
    pub fn view(&self) -> CatalogView {
        let cat = self.catalog.lock().expect("provider catalog lock poisoned");
        build_view(&cat)
    }

    pub fn upsert(&self, raw: ModelProvider) -> Result<CatalogView, &'static str> {
        let mut clean = sanitize_provider(raw)?;
        let (view, snap) = {
            let mut cat = self.catalog.lock().expect("provider catalog lock poisoned");
            if let Some(existing) = cat.providers.iter_mut().find(|p| p.id == clean.id) {
                // Keep existing secret if UI left api_key blank during edit.
                if clean.api_key.is_empty() {
                    clean.api_key.clone_from(&existing.api_key);
                }
                *existing = clean;
            } else {
                cat.providers.push(clean);
            }
            (build_view(&cat), cat.clone())
        };
        let _ = self.store.save(&snap);
        Ok(view)
    }

    pub fn remove(&self, id: &str) -> Result<CatalogView, &'static str> {
        let (view, snap) = {
            let mut cat = self.catalog.lock().expect("provider catalog lock poisoned");
            if cat.providers.len() <= 1 {
                return Err("At least one provider must remain");
            }
            let before = cat.providers.len();
            cat.providers.retain(|p| p.id != id);
            if cat.providers.len() == before {
                return Err("Provider not found");
            }
            if cat.active_provider_id == id
                && let Some((fid, fmodel)) = cat
                    .providers
                    .first()
                    .map(|p| (p.id.clone(), p.default_model.clone()))
            {
                cat.active_provider_id = fid;
                cat.active_model = fmodel;
            }
            (build_view(&cat), cat.clone())
        };
        let _ = self.store.save(&snap);
        Ok(view)
    }

    pub fn set_active(&self, provider_id: &str, model: &str) -> Result<CatalogView, &'static str> {
        let (view, snap) = {
            let mut cat = self.catalog.lock().expect("provider catalog lock poisoned");
            let chosen = model.trim();
            let (next_id, next_model) = {
                let Some(prov) = cat.providers.iter_mut().find(|p| p.id == provider_id) else {
                    return Err("Provider not found");
                };
                let m = if chosen.is_empty() {
                    prov.default_model.clone()
                } else {
                    if !prov.models.iter().any(|x| x == chosen) {
                        prov.models.push(chosen.to_owned());
                    }
                    chosen.to_owned()
                };
                (prov.id.clone(), m)
            };
            cat.active_provider_id = next_id;
            cat.active_model = next_model;
            (build_view(&cat), cat.clone())
        };
        let _ = self.store.save(&snap);
        Ok(view)
    }

    pub fn test_provider(&self, id: &str) -> Result<ProbeResult, &'static str> {
        let prov = {
            let cat = self.catalog.lock().expect("provider catalog lock poisoned");
            cat.providers
                .iter()
                .find(|p| p.id == id)
                .cloned()
                .ok_or("Provider not found")?
        };
        let result = self.probe.probe(&prov);
        if result.ok && !result.models.is_empty() {
            let snap = {
                let mut cat = self.catalog.lock().expect("provider catalog lock poisoned");
                if let Some(p) = cat.providers.iter_mut().find(|x| x.id == id) {
                    for m in &result.models {
                        if !p.models.contains(m) {
                            p.models.push(m.clone());
                        }
                    }
                    if p.default_model.is_empty()
                        && let Some(first) = p.models.first()
                    {
                        p.default_model.clone_from(first);
                    }
                }
                cat.clone()
            };
            let _ = self.store.save(&snap);
        }
        Ok(result)
    }

    #[must_use]
    pub fn export_redacted_json(&self) -> String {
        let mut cat = self
            .catalog
            .lock()
            .expect("provider catalog lock poisoned")
            .clone();
        for p in &mut cat.providers {
            p.api_key.clear();
        }
        serde_json::to_string_pretty(&cat).unwrap_or_else(|_| "{}".to_owned())
    }

    pub fn import_json(&self, raw: &str) -> Result<CatalogView, &'static str> {
        let parsed: ProviderCatalog = serde_json::from_str(raw.trim_start_matches('\u{feff}'))
            .map_err(|_| "Invalid JSON catalog")?;
        if parsed.providers.is_empty() {
            return Err("Catalog contains no providers");
        }
        let mut cleaned = Vec::new();
        for p in parsed.providers {
            cleaned.push(sanitize_provider(p)?);
        }
        let (view, snap) = {
            let mut cat = self.catalog.lock().expect("provider catalog lock poisoned");
            // Preserve existing secrets for matching IDs when importing redacted configs.
            for p in &mut cleaned {
                if p.api_key.is_empty()
                    && let Some(old) = cat.providers.iter().find(|o| o.id == p.id)
                {
                    p.api_key.clone_from(&old.api_key);
                }
            }
            let active_id = if cleaned.iter().any(|p| p.id == parsed.active_provider_id) {
                parsed.active_provider_id
            } else {
                cleaned[0].id.clone()
            };
            let active_model = if parsed.active_model.trim().is_empty() {
                cleaned
                    .iter()
                    .find(|p| p.id == active_id)
                    .map_or_default(|p| p.default_model.clone())
            } else {
                parsed.active_model
            };
            *cat = ProviderCatalog {
                schema_version: 1,
                active_provider_id: active_id,
                active_model,
                providers: cleaned,
            };
            (build_view(&cat), cat.clone())
        };
        let _ = self.store.save(&snap);
        Ok(view)
    }
}

fn build_view(cat: &ProviderCatalog) -> CatalogView {
    let providers = cat
        .providers
        .iter()
        .map(|p| ProviderView {
            id: p.id.clone(),
            name: p.name.clone(),
            kind: p.kind,
            base_url: p.base_url.clone(),
            fallback_url: p.fallback_url.clone(),
            has_api_key: !p.api_key.is_empty(),
            default_model: p.default_model.clone(),
            models: p.models.clone(),
            enabled: p.enabled,
            active: p.id == cat.active_provider_id,
        })
        .collect();
    CatalogView {
        active_provider_id: cat.active_provider_id.clone(),
        active_model: cat.active_model.clone(),
        providers,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MemStore(Mutex<ProviderCatalog>);
    impl ProviderStore for MemStore {
        fn load(&self) -> ProviderCatalog {
            self.0.lock().expect("mem store").clone()
        }
        fn save(&self, catalog: &ProviderCatalog) -> io::Result<()> {
            *self.0.lock().expect("mem store") = catalog.clone();
            Ok(())
        }
    }

    struct FakeProbe;
    impl ProviderProbePort for FakeProbe {
        fn probe(&self, provider: &ModelProvider) -> ProbeResult {
            ProbeResult {
                ok: true,
                latency_ms: 12,
                url: provider.base_url.clone(),
                models: vec!["discovered-a".to_owned(), "discovered-b".to_owned()],
                detail: "ok".to_owned(),
            }
        }
    }

    #[test]
    fn crud_activate_preserve_secret_and_export_redacted() {
        let store = Arc::new(MemStore(Mutex::new(ProviderCatalog::default())));
        let reg = ProviderRegistry::new(store, Arc::new(FakeProbe));

        reg.upsert(ModelProvider {
            id: String::new(),
            name: "My vLLM".to_owned(),
            kind: ProviderKind::OpenaiCompat,
            base_url: "http://127.0.0.1:8000/v1/".to_owned(),
            fallback_url: String::new(),
            api_key: "sk-secret-test".to_owned(),
            default_model: "qwen-2.5".to_owned(),
            models: vec!["qwen-2.5".to_owned()],
            enabled: true,
        })
        .expect("upsert");

        // Updating without re-entering API key preserves stored key.
        let view = reg
            .upsert(ModelProvider {
                id: "my-vllm".to_owned(),
                name: "My vLLM Renamed".to_owned(),
                kind: ProviderKind::OpenaiCompat,
                base_url: "http://127.0.0.1:8000/v1".to_owned(),
                default_model: "qwen-3".to_owned(),
                ..ModelProvider::default()
            })
            .expect("update");
        let saved = view
            .providers
            .iter()
            .find(|p| p.id == "my-vllm")
            .expect("exists");
        assert!(saved.has_api_key);
        assert_eq!(saved.name, "My vLLM Renamed");

        // Probe merges discovered models cleanly.
        let probe = reg.test_provider("my-vllm").expect("probe");
        assert!(probe.ok);
        assert_eq!(probe.models.len(), 2);

        // Export strips API keys completely.
        let exported = reg.export_redacted_json();
        assert!(!exported.contains("sk-secret-test"));

        // Re-importing redacted JSON keeps existing stored secret.
        let reimported = reg.import_json(&exported).expect("reimport");
        assert!(
            reimported
                .providers
                .iter()
                .find(|p| p.id == "my-vllm")
                .expect("exists")
                .has_api_key
        );

        let after_del = reg.remove("my-vllm").expect("remove");
        assert!(after_del.providers.iter().all(|p| p.id != "my-vllm"));
    }

    #[test]
    fn parse_models_handles_openai_and_ollama_payloads() {
        let oai = r#"{"data":[{"id":"b-model"},{"id":"a-model"}]}"#;
        assert_eq!(
            parse_models_json(ProviderKind::OpenaiCompat, oai),
            vec!["a-model", "b-model"]
        );
        let oll = r#"{"models":[{"name":"gemma3:4b"},{"name":"llama3.2"}]}"#;
        assert_eq!(
            parse_models_json(ProviderKind::Ollama, oll),
            vec!["gemma3:4b", "llama3.2"]
        );
    }
}
