use dioxus::prelude::*;
use whispernow_domain::ipc::{CustomProviderCatalogSummary, SelectCustomProviderRequest};

use super::ui::{Button, ButtonVariant, Section, Select, SettingRow, Toggle};
use crate::client;

/// Modular custom providers section mounted below the built-in AI Cleanup controls so
/// every built-in `WhisperNow` provider remains available alongside `RBdebian`, LAN/HTTPS,
/// local, and internet OpenAI-compatible providers.
#[component]
pub(super) fn CustomProvidersSection(disabled: bool) -> Element {
    let mut catalog = use_signal(|| Option::<CustomProviderCatalogSummary>::None);
    let mut error_msg = use_signal(|| Option::<String>::None);
    let mut busy = use_signal(|| false);

    use_effect(move || {
        spawn(async move {
            match client::call::<CustomProviderCatalogSummary>("get_custom_providers").await {
                Ok(data) => {
                    catalog.set(Some(data));
                    error_msg.set(None);
                }
                Err(err) => error_msg.set(Some(err.summary)),
            }
        });
    });

    let current = catalog.read().clone();
    let Some(summary) = current else {
        return rsx! {
            Section { id: "custom-providers", title: "Custom providers & routers",
                if let Some(err) = error_msg.read().clone() {
                    p { class: "field-error-message", role: "alert", "{err}" }
                } else {
                    p { class: "section-note", role: "status", "Loading custom providers…" }
                }
            }
        };
    };

    let active_id = summary.active_provider_id.clone();
    let active_provider = summary
        .providers
        .iter()
        .find(|p| p.id == active_id)
        .cloned();
    let active_model = if summary.active_model.is_empty() {
        active_provider
            .as_ref()
            .map_or_default(|p| p.default_model.clone())
    } else {
        summary.active_model.clone()
    };
    let model_options: Vec<(String, String)> =
        active_provider.as_ref().map_or_else(Vec::new, |p| {
            let mut list = p.models.clone();
            if !p.default_model.is_empty() && !list.contains(&p.default_model) {
                list.insert(0, p.default_model.clone());
            }
            if !active_model.is_empty() && !list.contains(&active_model) {
                list.insert(0, active_model.clone());
            }
            list.into_iter().map(|m| (m.clone(), m)).collect()
        });
    let provider_options: Vec<(String, String)> = summary
        .providers
        .iter()
        .map(|p| {
            let label = if p.has_api_key {
                format!("{} (key saved)", p.name)
            } else {
                p.name.clone()
            };
            (p.id.clone(), label)
        })
        .collect();
    let endpoint_desc = active_provider.as_ref().map(|p| {
        if p.fallback_url.is_empty() {
            format!("{} · {}", p.kind, p.base_url)
        } else {
            format!("{} · {} (fallback: {})", p.kind, p.base_url, p.fallback_url)
        }
    });
    let providers_for_pick = summary.providers;
    let controls_disabled = disabled || busy();

    rsx! {
        Section { id: "custom-providers", title: "Custom providers & routers",
            p { class: "section-note",
                "Keep built-in WhisperNow providers above intact, or toggle routing here to send cleanup to RBdebian (Llama Router / LiteLLM / Bifrost), Ollama, LM Studio, or any HTTPS internet API."
            }
            if let Some(err) = error_msg.read().clone() {
                p { class: "field-error-message", role: "alert", "{err}" }
            }
            SettingRow {
                id: "custom-provider-mode",
                title: "Use custom provider for AI cleanup",
                description: Some(
                    if summary.use_for_cleanup {
                        "Active: cleanup routes through the selected custom provider below (requires \"Use AI cleanup\" on).".to_owned()
                    } else {
                        "Off: cleanup uses the built-in WhisperNow provider selected above.".to_owned()
                    }
                ),
                Toggle {
                    checked: summary.use_for_cleanup,
                    disabled: controls_disabled,
                    onchange: move |enabled: bool| {
                        busy.set(true);
                        spawn(async move {
                            match client::invoke::<bool, CustomProviderCatalogSummary>(
                                "set_custom_provider_mode",
                                enabled,
                            )
                            .await
                            {
                                Ok(updated) => {
                                    catalog.set(Some(updated));
                                    error_msg.set(None);
                                }
                                Err(err) => error_msg.set(Some(err.summary)),
                            }
                            busy.set(false);
                        });
                    }
                }
            }
            SettingRow {
                id: "custom-provider-select",
                title: "Provider",
                description: endpoint_desc,
                Select {
                    value: active_id.clone(),
                    options: provider_options,
                    disabled: controls_disabled,
                    onchange: move |id: String| {
                        let next_model = providers_for_pick
                            .iter()
                            .find(|p| p.id == id)
                            .map_or_default(|p| p.default_model.clone());
                        busy.set(true);
                        spawn(async move {
                            let req = SelectCustomProviderRequest {
                                id,
                                model: next_model,
                                enable: false,
                            };
                            match client::invoke::<SelectCustomProviderRequest, CustomProviderCatalogSummary>(
                                "select_custom_provider",
                                req,
                            )
                            .await
                            {
                                Ok(updated) => {
                                    catalog.set(Some(updated));
                                    error_msg.set(None);
                                }
                                Err(err) => error_msg.set(Some(err.summary)),
                            }
                            busy.set(false);
                        });
                    }
                }
            }
            if !model_options.is_empty() {
                SettingRow {
                    id: "custom-provider-model",
                    title: "Model",
                    Select {
                        value: active_model,
                        options: model_options,
                        disabled: controls_disabled,
                        onchange: move |model: String| {
                            let id = active_id.clone();
                            busy.set(true);
                            spawn(async move {
                                let req = SelectCustomProviderRequest {
                                    id,
                                    model,
                                    enable: false,
                                };
                                match client::invoke::<SelectCustomProviderRequest, CustomProviderCatalogSummary>(
                                    "select_custom_provider",
                                    req,
                                )
                                .await
                                {
                                    Ok(updated) => {
                                        catalog.set(Some(updated));
                                        error_msg.set(None);
                                    }
                                    Err(err) => error_msg.set(Some(err.summary)),
                                }
                                busy.set(false);
                            });
                        }
                    }
                }
            }
            SettingRow {
                id: "custom-provider-manage",
                title: "Add, test & import/export",
                description: Some("Manage providers, store API keys, discover models, or import/export custom_providers.json (secrets redacted on export).".to_owned()),
                div { class: "credential-actions",
                    Button {
                        id: "custom-provider-refresh",
                        variant: ButtonVariant::Ghost,
                        disabled: controls_disabled,
                        onclick: move |_| {
                            busy.set(true);
                            spawn(async move {
                                match client::call::<CustomProviderCatalogSummary>("get_custom_providers").await {
                                    Ok(updated) => {
                                        catalog.set(Some(updated));
                                        error_msg.set(None);
                                    }
                                    Err(err) => error_msg.set(Some(err.summary)),
                                }
                                busy.set(false);
                            });
                        },
                        "Refresh"
                    }
                    Button {
                        id: "custom-provider-open-manager",
                        variant: ButtonVariant::Secondary,
                        onclick: move |_| {
                            spawn(async move {
                                let _ = client::call::<()>("open_custom_providers").await;
                            });
                        },
                        "Manage providers & JSON…"
                    }
                }
            }
        }
    }
}
