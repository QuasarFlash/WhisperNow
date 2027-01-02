use std::{sync::Arc, time::Instant};

use whispernow_core::{
    CancellationToken,
    llm::{CleanupFallback, LlmService, clean_up},
    workflow::PreparedTranscript,
};
use whispernow_domain::CleanupTarget;
use whispernow_platform::SettingsStore;

use crate::floating_pill::providers::ProviderRegistry;

#[derive(Clone)]
pub(crate) struct CleanupPlan {
    pub(crate) target: CleanupTarget,
    /// Whether the credential store holds the provider's API key, so it is asked only then.
    pub(crate) key_saved: bool,
    /// When true, route through `AiCleanup::custom_providers` (with fallback URL retry).
    pub(crate) use_custom: bool,
}

pub(crate) struct AiCleanup {
    pub(crate) service: Arc<dyn LlmService>,
    /// Read when a call is prepared, so settings snapshots and recording start never wait on
    /// the OS credential store.
    pub(crate) api_keys: Arc<SettingsStore>,
    /// Optional DI registry for custom remote/local/RBdebian providers.
    pub(crate) custom_providers: Option<Arc<ProviderRegistry>>,
}

impl AiCleanup {
    /// Returns a `CleanupPlan` override when the custom provider registry has
    /// `use_for_cleanup` enabled and resolves to a valid endpoint + model.
    pub(super) fn custom_plan_override(&self) -> Option<CleanupPlan> {
        let reg = self.custom_providers.as_ref()?;
        let (targets, _) = reg.active_cleanup_routes()?;
        let primary = targets.into_iter().next()?;
        Some(CleanupPlan {
            target: CleanupTarget::Remote(primary),
            key_saved: false,
            use_custom: true,
        })
    }

    pub(super) fn apply(
        &self,
        prepared: &mut PreparedTranscript,
        plan: &CleanupPlan,
        cancellation: &CancellationToken,
    ) {
        let started = Instant::now();
        let result = self.run(plan, &prepared.final_text, cancellation);
        if let Err(fallback) = &result
            && *fallback != CleanupFallback::Cancelled
        {
            tracing::warn!(?fallback, "AI cleanup kept the recognized text");
        }
        tracing::info!(
            stage = "cleanup",
            duration_ms = started.elapsed().as_secs_f64() * 1_000.0,
            outcome = if result.is_ok() {
                "completed"
            } else {
                "fallback"
            },
            custom_provider = plan.use_custom,
            "batch pipeline stage completed"
        );
        prepared.apply_cleanup(result);
    }

    fn run(
        &self,
        plan: &CleanupPlan,
        deterministic_text: &str,
        cancellation: &CancellationToken,
    ) -> Result<String, CleanupFallback> {
        if plan.use_custom
            && let Some(reg) = &self.custom_providers
            && let Some((targets, api_key)) = reg.active_cleanup_routes()
        {
            let mut last_err = CleanupFallback::ProviderFailed(
                whispernow_core::llm::LlmError::TemporarilyUnavailable,
            );
            for (idx, target) in targets.into_iter().enumerate() {
                let origin = target.provider.endpoint().origin();
                let res = if matches!(
                    target.provider,
                    whispernow_domain::RemoteProvider::Custom(_)
                        | whispernow_domain::RemoteProvider::Ollama(_)
                ) {
                    tauri::async_runtime::block_on(
                        crate::floating_pill::providers::fast_openai_cleanup(
                            &target,
                            api_key.as_ref(),
                            deterministic_text,
                            cancellation,
                        ),
                    )
                    .map_err(|err| match err {
                        whispernow_core::llm::LlmError::Cancelled => CleanupFallback::Cancelled,
                        other => CleanupFallback::ProviderFailed(other),
                    })
                } else {
                    tauri::async_runtime::block_on(clean_up(
                        self.service.as_ref(),
                        deterministic_text,
                        &CleanupTarget::Remote(target),
                        api_key.clone(),
                        cancellation,
                    ))
                };
                match res {
                    Ok(text) => {
                        tracing::info!(
                            route_index = idx,
                            origin,
                            "custom provider AI cleanup completed"
                        );
                        return Ok(text);
                    }
                    Err(CleanupFallback::Cancelled) => return Err(CleanupFallback::Cancelled),
                    Err(err) => {
                        tracing::warn!(
                            route_index = idx,
                            origin,
                            ?err,
                            "custom provider AI cleanup route failed"
                        );
                        last_err = err;
                    }
                }
            }
            return Err(last_err);
        }

        let api_key = if let CleanupTarget::Remote(target) = &plan.target
            && plan.key_saved
        {
            // An unreadable key leaves the call without one; the provider then rejects it
            // and the transcript keeps its deterministic text.
            self.api_keys
                .api_key(target.provider.provider())
                .inspect_err(|error| {
                    tracing::warn!(
                        code = error.code,
                        "the LLM provider API key could not be read"
                    );
                })
                .ok()
                .flatten()
        } else {
            None
        };
        tauri::async_runtime::block_on(clean_up(
            self.service.as_ref(),
            deterministic_text,
            &plan.target,
            api_key,
            cancellation,
        ))
    }
}
