use harness_net::PrivacyMode;
use harness_store::{CloudOutsourcingPolicy, ModelCatalogEntry, ModelQuotaSnapshot};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloudTier {
    Fast,
    Expert,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudRoutingDecision {
    pub target_model_id: String,
    pub tier: CloudTier,
    pub reason: String,
}

fn quota_remaining_pct(quotas: &[ModelQuotaSnapshot], model_id: &str) -> f64 {
    quotas
        .iter()
        .find(|q| q.model_id == model_id)
        .map(|q| q.remaining_daily_pct)
        .unwrap_or(100.0)
}

fn tier_rank(model_id: &str, tier: CloudTier) -> u8 {
    let l = model_id.to_ascii_lowercase();
    match tier {
        CloudTier::Expert => {
            if l.contains("pro")
                || l.contains("sonnet")
                || l.contains("opus")
                || l.contains("gpt-4o")
                || l.contains("o3")
                || l.contains("deepseek-r1")
            {
                0
            } else if l.contains("gemini") && l.contains("flash") && !l.contains("lite") {
                1
            } else if l.contains("gemini") || l.contains("claude") || l.contains("gpt") {
                2
            } else {
                3
            }
        }
        CloudTier::Fast => {
            if l.contains("gemini") && l.contains("flash") {
                0
            } else if l.contains("pro") || l.contains("sonnet") || l.contains("gpt-4o") {
                1
            } else {
                2
            }
        }
    }
}

/// Returns `true` when `model_id` is already a top-tier flagship cloud reasoning model.
pub fn is_top_tier_expert_cloud_model(model_id: &str) -> bool {
    !model_id.starts_with("local::") && tier_rank(model_id, CloudTier::Expert) == 0
}

/// Selects the strongest reachable cloud model matching `tier` while respecting quota headroom
/// (>= 15% remaining daily quota preferred) and keeping paid-only models excluded unless
/// explicitly listed in `fallback_chain`.
pub fn select_tier_cloud_model(
    catalog: &[ModelCatalogEntry],
    quotas: &[ModelQuotaSnapshot],
    fallback_chain: &[String],
    tier: CloudTier,
) -> Option<String> {
    select_tier_cloud_model_excluding(catalog, quotas, fallback_chain, tier, None)
}

/// Variant of `select_tier_cloud_model` that skips a specific `exclude_model_id` (e.g., caller)
/// and excludes non-chat `:batch` endpoints.
pub fn select_tier_cloud_model_excluding(
    catalog: &[ModelCatalogEntry],
    quotas: &[ModelQuotaSnapshot],
    fallback_chain: &[String],
    tier: CloudTier,
    exclude_model_id: Option<&str>,
) -> Option<String> {
    let mut candidates: Vec<(&ModelCatalogEntry, f64, usize)> = catalog
        .iter()
        .filter(|c| {
            !c.id.starts_with("local::")
                && c.reachable
                && !c.id.to_ascii_lowercase().contains(":batch")
                && !exclude_model_id.is_some_and(|ex| c.id.eq_ignore_ascii_case(ex))
        })
        .filter_map(|c| {
            let chain_pos = fallback_chain
                .iter()
                .position(|id| id.trim() == c.id)
                .unwrap_or(usize::MAX);
            if c.requires_payment && chain_pos == usize::MAX {
                return None;
            }
            let pct = quota_remaining_pct(quotas, &c.id);
            if pct <= 0.5 {
                return None;
            }
            Some((c, pct, chain_pos))
        })
        .collect();

    candidates.sort_by(|(a, a_pct, a_chain), (b, b_pct, b_chain)| {
        let a_headroom = if *a_pct >= 15.0 { 0u8 } else { 1 };
        let b_headroom = if *b_pct >= 15.0 { 0u8 } else { 1 };
        a_headroom
            .cmp(&b_headroom)
            .then_with(|| tier_rank(&a.id, tier).cmp(&tier_rank(&b.id, tier)))
            .then_with(|| a_chain.cmp(b_chain))
            .then_with(|| b_pct.total_cmp(a_pct))
            .then_with(|| a.id.cmp(&b.id))
    });

    candidates.first().map(|(c, _, _)| c.id.clone())
}

/// Returns `true` when attached paths or user text indicate secret/credential material
/// so `CloudSecretGuard` keeps the turn strictly local.
pub fn touches_sensitive_context(user_text: &str, attached_files: &[String]) -> bool {
    if attached_files
        .iter()
        .any(|f| harness_tools::is_sensitive_secret_path(f))
    {
        return true;
    }
    let lower = user_text.to_ascii_lowercase();
    [
        ".env",
        "id_rsa",
        "private_key",
        "api_key",
        "secret_key",
        "password",
        "credentials.json",
    ]
    .iter()
    .any(|kw| lower.contains(kw))
}

fn classify_outsource_signal(
    user_text: &str,
    prompt_with_context_len: usize,
    attached_files: &[String],
    needs_multimodal_pdf: bool,
) -> Option<(CloudTier, &'static str)> {
    let lower = user_text.to_ascii_lowercase();

    let formal_keywords = [
        "prove ",
        "proof",
        "beweis",
        "induktion",
        "induction",
        "theorem",
        "lemma",
        "komplexität",
        "komplexitaet",
        "big-o",
        "korrektheit",
        "correctness",
        "semantik",
    ];
    if formal_keywords.iter().any(|k| lower.contains(k)) {
        return Some((CloudTier::Expert, "formal proof / theory reasoning"));
    }

    let complex_debug_keywords = [
        "root cause",
        "race condition",
        "deadlock",
        "memory leak",
        "segfault",
        "architect",
    ];
    if complex_debug_keywords.iter().any(|k| lower.contains(k)) {
        return Some((CloudTier::Expert, "deep debugging / architecture analysis"));
    }

    let academic_lang_keywords = [
        ".rkt", "racket", "scheme", ".tex", "latex", ".typ", "typst", ".hs", "haskell", "prolog",
    ];
    let action_verbs = [
        "solve", "löse", "loese", "fix", "debug", "check", "prüfe", "pruefe", "implement",
        "explain", "erkläre", "erklaere", "aufgabe", "übung", "uebung",
    ];
    let has_academic_lang = academic_lang_keywords.iter().any(|k| lower.contains(k))
        || attached_files.iter().any(|f| {
            let fl = f.to_ascii_lowercase();
            fl.ends_with(".rkt")
                || fl.ends_with(".tex")
                || fl.ends_with(".typ")
                || fl.ends_with(".hs")
        });
    if has_academic_lang && action_verbs.iter().any(|v| lower.contains(v)) {
        return Some((CloudTier::Expert, "academic / functional verification"));
    }

    if prompt_with_context_len >= 18_000 {
        return Some((CloudTier::Expert, "large multi-file / long-context payload"));
    }

    if needs_multimodal_pdf {
        return Some((CloudTier::Fast, "multimodal / math-heavy PDF synthesis"));
    }

    let has_attached_pdf = attached_files
        .iter()
        .any(|f| f.to_ascii_lowercase().ends_with(".pdf"));
    let large_pdf_context = prompt_with_context_len >= 9_000
        && [".pdf", "slide", "lecture", "vorlesung", "skript"]
            .iter()
            .any(|k| lower.contains(k));
    if has_attached_pdf || large_pdf_context {
        return Some((CloudTier::Fast, "PDF / lecture slide synthesis"));
    }

    let web_research_keywords = [
        "http://",
        "https://",
        "search online",
        "wikipedia",
        "latest version",
    ];
    if web_research_keywords.iter().any(|k| lower.contains(k)) {
        return Some((CloudTier::Fast, "live web / URL research"));
    }

    None
}

/// Evaluates whether an active local model turn in Hybrid Mode should be autonomously routed
/// to a tier-matched cloud model before step 1.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_pre_turn_cloud_routing(
    privacy_mode: PrivacyMode,
    policy: CloudOutsourcingPolicy,
    active_model_id: &str,
    user_text: &str,
    prompt_with_context_len: usize,
    attached_files: &[String],
    needs_multimodal_pdf: bool,
    catalog: &[ModelCatalogEntry],
    quotas: &[ModelQuotaSnapshot],
    fallback_chain: &[String],
) -> Option<CloudRoutingDecision> {
    if privacy_mode != PrivacyMode::Hybrid
        || policy != CloudOutsourcingPolicy::Autonomous
        || !active_model_id.starts_with("local::")
        || touches_sensitive_context(user_text, attached_files)
    {
        return None;
    }

    let (tier, reason) = classify_outsource_signal(
        user_text,
        prompt_with_context_len,
        attached_files,
        needs_multimodal_pdf,
    )?;
    let target_model_id = select_tier_cloud_model(catalog, quotas, fallback_chain, tier)?;
    Some(CloudRoutingDecision {
        target_model_id,
        tier,
        reason: reason.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use harness_store::ProviderKind;

    fn mk_entry(id: &str, reachable: bool, requires_payment: bool) -> ModelCatalogEntry {
        ModelCatalogEntry {
            id: id.into(),
            display_name: id.into(),
            provider: ProviderKind::GoogleGemini,
            context_window: 1_000_000,
            supports_thinking: true,
            supports_tools: true,
            supports_vision: true,
            tier_note: String::new(),
            quota_limit: None,
            reachable,
            reachability_reason: String::new(),
            antigravity_alias: None,
            requires_payment,
            prompt_price_per_token: None,
            completion_price_per_token: None,
        }
    }

    fn mk_quota(id: &str, pct: f64) -> ModelQuotaSnapshot {
        ModelQuotaSnapshot {
            model_id: id.into(),
            display_name: id.into(),
            provider: ProviderKind::GoogleGemini,
            context_window: 1_000_000,
            supports_thinking: true,
            supports_tools: true,
            remaining_daily_pct: pct,
            rpm_used: 0,
            rpm_limit: 15,
            tpm_used: 0,
            tpm_limit: 100_000,
            rpd_used: 0,
            rpd_limit: 100,
            tokens_today: 0,
            daily_token_limit: 1_000_000,
            prompt_tokens_today: 0,
            completion_tokens_today: 0,
            thinking_tokens_today: 0,
            reset_in_seconds: 3600,
            header_source: false,
            reachable: true,
            reachability_reason: String::new(),
            antigravity_alias: None,
            requires_payment: false,
        }
    }

    #[test]
    fn tier_selection_prefers_pro_for_expert_flash_for_fast_and_steps_down_on_low_quota() {
        let catalog = vec![
            mk_entry("gemini-3-flash-preview", true, false),
            mk_entry("gemini-2.5-pro", true, false),
            mk_entry("claude-sonnet-4-5", true, true),
        ];
        let healthy_quotas = vec![
            mk_quota("gemini-3-flash-preview", 95.0),
            mk_quota("gemini-2.5-pro", 80.0),
        ];

        assert_eq!(
            select_tier_cloud_model(&catalog, &healthy_quotas, &[], CloudTier::Expert).as_deref(),
            Some("gemini-2.5-pro")
        );
        assert_eq!(
            select_tier_cloud_model(&catalog, &healthy_quotas, &[], CloudTier::Fast).as_deref(),
            Some("gemini-3-flash-preview")
        );

        // Step down when Pro drops below 15% quota
        let low_pro_quotas = vec![
            mk_quota("gemini-3-flash-preview", 90.0),
            mk_quota("gemini-2.5-pro", 8.0),
        ];
        assert_eq!(
            select_tier_cloud_model(&catalog, &low_pro_quotas, &[], CloudTier::Expert).as_deref(),
            Some("gemini-3-flash-preview")
        );

        // Paid model stays excluded unless listed in fallback_chain
        assert_eq!(
            select_tier_cloud_model(
                &[mk_entry("claude-sonnet-4-5", true, true)],
                &[],
                &[],
                CloudTier::Expert
            ),
            None
        );
        assert_eq!(
            select_tier_cloud_model(
                &[mk_entry("claude-sonnet-4-5", true, true)],
                &[],
                &["claude-sonnet-4-5".into()],
                CloudTier::Expert
            )
            .as_deref(),
            Some("claude-sonnet-4-5")
        );
    }

    #[test]
    fn pre_turn_router_respects_strict_local_policy_and_secret_guard() {
        let catalog = vec![
            mk_entry("gemini-2.5-pro", true, false),
            mk_entry("gemini-3-flash-preview", true, false),
        ];
        assert!(evaluate_pre_turn_cloud_routing(
            PrivacyMode::StrictLocal,
            CloudOutsourcingPolicy::Autonomous,
            "local::qwen3.5:9b",
            "Prove correctness of mergesort",
            200,
            &[],
            false,
            &catalog,
            &[],
            &[]
        )
        .is_none());

        assert!(evaluate_pre_turn_cloud_routing(
            PrivacyMode::Hybrid,
            CloudOutsourcingPolicy::Manual,
            "local::qwen3.5:9b",
            "Prove correctness of mergesort",
            200,
            &[],
            false,
            &catalog,
            &[],
            &[]
        )
        .is_none());

        assert!(evaluate_pre_turn_cloud_routing(
            PrivacyMode::Hybrid,
            CloudOutsourcingPolicy::Autonomous,
            "local::qwen3.5:9b",
            "Inspect my .env api_key proof",
            200,
            &[".env".into()],
            false,
            &catalog,
            &[],
            &[]
        )
        .is_none());
    }

    #[test]
    fn pre_turn_router_routes_proofs_racket_and_pdfs_to_appropriate_tiers() {
        let catalog = vec![
            mk_entry("gemini-3-flash-preview", true, false),
            mk_entry("gemini-2.5-pro", true, false),
        ];

        let proof = evaluate_pre_turn_cloud_routing(
            PrivacyMode::Hybrid,
            CloudOutsourcingPolicy::Autonomous,
            "local::qwen3.5:9b",
            "Beweise mittels Induktion die Korrektheit.",
            300,
            &[],
            false,
            &catalog,
            &[],
            &[],
        )
        .unwrap();
        assert_eq!(proof.target_model_id, "gemini-2.5-pro");
        assert_eq!(proof.tier, CloudTier::Expert);

        let racket = evaluate_pre_turn_cloud_routing(
            PrivacyMode::Hybrid,
            CloudOutsourcingPolicy::Autonomous,
            "local::qwen3.5:9b",
            "Löse Aufgabe 3 in sheet03.rkt",
            300,
            &[],
            false,
            &catalog,
            &[],
            &[],
        )
        .unwrap();
        assert_eq!(racket.target_model_id, "gemini-2.5-pro");

        let pdf = evaluate_pre_turn_cloud_routing(
            PrivacyMode::Hybrid,
            CloudOutsourcingPolicy::Autonomous,
            "local::qwen3.5:9b",
            "Summarize this sheet",
            1200,
            &["blatt04.pdf".into()],
            false,
            &catalog,
            &[],
            &[],
        )
        .unwrap();
        assert_eq!(pdf.target_model_id, "gemini-3-flash-preview");
        assert_eq!(pdf.tier, CloudTier::Fast);

        let multimodal_pdf = evaluate_pre_turn_cloud_routing(
            PrivacyMode::Hybrid,
            CloudOutsourcingPolicy::Autonomous,
            "local::qwen3.5:9b",
            "Extract formulas",
            400,
            &[],
            true,
            &catalog,
            &[],
            &[],
        )
        .unwrap();
        assert_eq!(multimodal_pdf.target_model_id, "gemini-3-flash-preview");
        assert_eq!(multimodal_pdf.tier, CloudTier::Fast);
    }

    #[test]
    fn select_tier_cloud_model_excluding_skips_batch_and_caller() {
        let catalog = vec![
            ModelCatalogEntry {
                id: "openai/gpt-6.2-astra-pro:batch".into(),
                display_name: "Astra Batch".into(),
                provider: ProviderKind::OpenRouter,
                context_window: 200_000,
                supports_thinking: true,
                supports_tools: true,
                supports_vision: true,
                tier_note: "".into(),
                quota_limit: None,
                reachable: true,
                reachability_reason: "".into(),
                antigravity_alias: None,
                requires_payment: false,
                prompt_price_per_token: None,
                completion_price_per_token: None,
            },
            ModelCatalogEntry {
                id: "openai/gpt-6.2-astra-pro".into(),
                display_name: "Astra Pro".into(),
                provider: ProviderKind::OpenRouter,
                context_window: 200_000,
                supports_thinking: true,
                supports_tools: true,
                supports_vision: true,
                tier_note: "".into(),
                quota_limit: None,
                reachable: true,
                reachability_reason: "".into(),
                antigravity_alias: None,
                requires_payment: false,
                prompt_price_per_token: None,
                completion_price_per_token: None,
            },
            ModelCatalogEntry {
                id: "anthropic/claude-sonnet-4".into(),
                display_name: "Claude Sonnet 4".into(),
                provider: ProviderKind::OpenRouter,
                context_window: 200_000,
                supports_thinking: true,
                supports_tools: true,
                supports_vision: true,
                tier_note: "".into(),
                quota_limit: None,
                reachable: true,
                reachability_reason: "".into(),
                antigravity_alias: None,
                requires_payment: false,
                prompt_price_per_token: None,
                completion_price_per_token: None,
            },
        ];

        assert!(is_top_tier_expert_cloud_model("openai/gpt-6.2-astra-pro"));
        assert!(!is_top_tier_expert_cloud_model("local::gemma4:12b"));

        let picked = select_tier_cloud_model_excluding(
            &catalog,
            &[],
            &[],
            CloudTier::Expert,
            Some("openai/gpt-6.2-astra-pro"),
        )
        .unwrap();
        assert_eq!(picked, "anthropic/claude-sonnet-4");
    }
}
