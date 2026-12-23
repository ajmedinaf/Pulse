//! Ready-made company situations. Figures are illustrative.

use super::{Inputs, catalog::ModelId};

#[derive(Clone, Debug, serde::Serialize)]
pub struct Preset {
    pub id: &'static str,
    pub title: &'static str,
    pub blurb: &'static str,
    pub inputs: Inputs,
}

fn preset(id: &'static str, title: &'static str, blurb: &'static str, inputs: Inputs) -> Preset {
    Preset {
        id,
        title,
        blurb,
        inputs,
    }
}

pub fn presets() -> Vec<Preset> {
    let base = Inputs::default;
    vec![
        preset(
            "internal-assistant",
            "Internal assistant",
            "500 employees asking questions and drafting text",
            base(),
        ),
        preset(
            "support-chat",
            "Customer support chat",
            "20,000 customers, long days, sharp peaks",
            Inputs {
                users: 20_000.0,
                active_share: 0.1,
                requests_per_user_day: 6.0,
                input_tokens: 2_000.0,
                output_tokens: 250.0,
                active_hours: 16.0,
                days_per_month: 30.0,
                peak_factor: 4.0,
                monthly_growth: 0.08,
                max_ttft_s: 1.5,
                ..base()
            },
        ),
        preset(
            "document-analysis",
            "Confidential document analysis",
            "150 analysts, long documents, data stays in house",
            Inputs {
                users: 150.0,
                active_share: 0.5,
                requests_per_user_day: 20.0,
                input_tokens: 12_000.0,
                output_tokens: 800.0,
                peak_factor: 2.5,
                monthly_growth: 0.03,
                max_ttft_s: 6.0,
                data_must_stay: true,
                ..base()
            },
        ),
        preset(
            "code-assistant",
            "Engineering code assistant",
            "300 developers, many short, fast completions",
            Inputs {
                users: 300.0,
                active_share: 0.7,
                requests_per_user_day: 80.0,
                input_tokens: 3_000.0,
                output_tokens: 200.0,
                peak_factor: 2.5,
                min_tokens_per_s: 30.0,
                max_ttft_s: 1.0,
                ..base()
            },
        ),
        preset(
            "back-office",
            "Back-office automation",
            "3 million short classifications a day, around the clock",
            Inputs {
                users: 10_000.0,
                active_share: 1.0,
                requests_per_user_day: 300.0,
                input_tokens: 600.0,
                output_tokens: 20.0,
                active_hours: 24.0,
                days_per_month: 30.0,
                peak_factor: 2.0,
                monthly_growth: 0.02,
                max_ttft_s: 3.0,
                min_tokens_per_s: 10.0,
                model: ModelId::Llm8b,
                ..base()
            },
        ),
        preset(
            "enterprise-rollout",
            "Company-wide rollout",
            "25,000 employees and growing: the two options come close",
            Inputs {
                users: 25_000.0,
                active_share: 0.6,
                requests_per_user_day: 15.0,
                input_tokens: 2_500.0,
                output_tokens: 500.0,
                monthly_growth: 0.04,
                horizon_months: 36,
                ..base()
            },
        ),
    ]
}

pub fn find(id: &str) -> Option<Preset> {
    presets().into_iter().find(|p| p.id == id)
}
