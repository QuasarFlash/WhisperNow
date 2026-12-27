# Custom Providers & Model Routers

`WhisperNow Pill` adds a modular, dependency-injected custom provider registry on top of upstream `WhisperNow` while keeping every built-in provider (`LocalCleanup`, `Ollama`, `Custom`, `OpenAi`, `Anthropic`, `Gemini`, `OpenRouter`) 100% intact.

## Where It Appears

1. **Settings → AI Cleanup → Custom providers & routers** (`apps/ui/src/components/custom_providers.rs`)
   - Toggle **Use custom provider for AI cleanup** (`OFF` = built-in WhisperNow providers above; `ON` = routes cleanup through the selected custom provider and model, with optional `fallback_url` retry).
   - Pick any configured **Provider** and **Model** inline right inside Settings.
   - Click **Manage providers & JSON…** to open the full provider manager window.
2. **Models & Providers Manager** (`wnpill://localhost/providers`, also reachable from the floating pill `⋯` menu)
   - Add, edit, delete, activate, and **Test** providers (live `/v1/models`, `/api/tags`, or `/v1beta/models` model discovery merged into the provider's model list).
   - Toggle **Route Cleanup: ON / OFF** (synced with Settings).
   - **Restore Presets** non-destructively re-adds missing default presets without overwriting user entries or secrets.
   - **Download JSON** / **Copy JSON** exports redacted `custom_providers.json` (all `api_key` values stripped).
   - **Import JSON** loads a `.json` file or pasted JSON and preserves existing API keys for matching provider `id`s when the imported entry leaves `api_key` empty.

## Dependency-Injected Architecture

All registry logic lives in `apps/desktop/src/floating_pill/providers.rs`:

| Component | Role |
| :--- | :--- |
| `ProviderStore` trait | Persistence port (`FileProviderStore` → `<app_data_dir>/custom_providers.json`, atomic temp-write + rename) |
| `ProviderProbePort` trait | Connectivity & model discovery port (`ReqwestProviderProbe`, `redirect(Policy::none())`, 4s timeout) |
| `ProviderRegistry` | Thread-safe catalog orchestrator shared by `Backend` (`AiCleanup`), typed Tauri IPC commands, and `wnpill://localhost/api/providers/*` |
| `AiCleanup::custom_plan_override()` | Injects primary + optional fallback `RemoteCleanupTarget` into WhisperNow's real `whispernow_platform::complete` pipeline when `cleanup_enabled && use_for_cleanup` |

### Supported Provider Kinds

- `openai-compat` — RBdebian `llama-server` router, LiteLLM, Bifrost, vLLM, LM Studio, llama.cpp, any OpenAI-compatible API
- `ollama` — Ollama server (`/api/tags` probe, `/v1` completions)
- `openrouter` — OpenRouter API
- `anthropic` — Anthropic Messages API (`x-api-key`)
- `gemini` — Google Gemini API (`x-goog-api-key`, `/v1beta/models`)
- `local-gguf` — Local GGUF file path check (probe only; WhisperNow's built-in local llama.cpp cleanup runs via `WhisperNow model` above)

## Transport Security & Secret Handling

- **HTTPS required remotely**: Every non-loopback `base_url` and `fallback_url` is validated by `whispernow_domain::ProviderEndpoint::parse`. Plain `http://` is only allowed on loopback (`localhost`, `127.0.0.1`, `::1`).
- **No redirects**: `ReqwestProviderProbe` and `whispernow-platform` both use `redirect(Policy::none())` so bearer/`x-api-key`/`x-goog-api-key` headers are never forwarded across hosts.
- **No secret leakage**: `api_key` is never sent back to UI views (`has_api_key: bool` only), never written to logs, and always stripped by `export_redacted_json()`.

## Pre-Configured RBdebian Presets

Default catalog (`schema_version: 2`) ships with no hardcoded API keys — enter your local router/proxy key in the **Models & Providers** manager:

| Preset ID | Endpoint | Notes |
| :--- | :--- | :--- |
| `rbdebian-litellm` | `https://rbdebian.tailc323dd.ts.net:4000/v1` | **Default active preset.** Tailscale Serve HTTPS → LiteLLM Proxy (`litellm.service`) routing across 26 live models including **Basalt** (`muse-glimmer-30b-stq`, `swift-qwen4`, `qwen4-abliterated`, `inkling-2-mini-basalt` via `gpu-proxy.service` `:18080`), on-demand `llama-router`, and `openrouter-free`. Enter your LiteLLM master/virtual key in **Models & Providers**. |
| `rbdebian-llama` | `https://rbdebian.tailc323dd.ts.net:8080/v1` | Tailscale Serve HTTPS → RBdebian `llama-router.service` (auto-swapped on demand by `gpu-proxy.service` when Basalt yields the GPU). |
| `rbdebian-bifrost` | `http://127.0.0.1:5001/v1` | Disabled by default; Bifrost failover router. To reach remotely over Tailscale HTTPS, run `tailscale serve --bg --https=5001 http://127.0.0.1:5001` and update the URL to `https://rbdebian.tailc323dd.ts.net:5001/v1`. |
| `ollama-local` | `http://127.0.0.1:11434` | Local Ollama instance |
| `lmstudio-local` | `http://127.0.0.1:1234/v1` | Local LM Studio or `llama.cpp` server |
| `openrouter` | `https://openrouter.ai/api/v1` | Disabled by default; internet cloud routing |

## JSON Import/Export Schema (`schema_version: 2`)

```json
{
  "schema_version": 2,
  "use_for_cleanup": true,
  "active_provider_id": "rbdebian-litellm",
  "active_model": "muse-glimmer-30b-stq",
  "providers": [
    {
      "id": "rbdebian-litellm",
      "name": "RBdebian LiteLLM (Basalt + Local + Cloud)",
      "kind": "openai-compat",
      "base_url": "https://rbdebian.tailc323dd.ts.net:4000/v1",
      "fallback_url": "https://rbdebian.tailc323dd.ts.net:8080/v1",
      "api_key": "",
      "default_model": "muse-glimmer-30b-stq",
      "models": [
        "muse-glimmer-30b-stq",
        "muse-glimmer-30b-abliterated",
        "swift-qwen4",
        "qwen4-abliterated",
        "inkling-2-mini-basalt",
        "Gemma-4-E4B-Uncensored-Aggressive",
        "openrouter-free"
      ],
      "enabled": true
    }
  ]
}
```

## Note on Upstream Sync

This fork keeps upstream domain types (`LlmProvider`, `Settings`, `CleanupTarget`) untouched and adds only 4 minimal IPC commands (`get_custom_providers`, `set_custom_provider_mode`, `select_custom_provider`, `open_custom_providers`) plus the self-contained `apps/ui/src/components/custom_providers.rs` component.
