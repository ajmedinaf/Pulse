//! One flat, serializable description of a company's situation.

use super::catalog::{ApiTierId, GpuId, ModelId, Quant};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Inputs {
    // Demand
    pub users: f64,
    /// Share of users active on a working day.
    pub active_share: f64,
    pub requests_per_user_day: f64,
    pub input_tokens: f64,
    pub output_tokens: f64,
    pub active_hours: f64,
    pub days_per_month: f64,
    /// Peak-hour request rate divided by the average rate during active hours.
    pub peak_factor: f64,
    /// Compound monthly user growth as a fraction.
    pub monthly_growth: f64,
    pub horizon_months: u32,
    // Objectives and constraints
    pub max_ttft_s: f64,
    pub min_tokens_per_s: f64,
    pub data_must_stay: bool,
    pub high_availability: bool,
    // Model and hardware
    pub model: ModelId,
    pub quant: Quant,
    pub gpu: GpuId,
    pub api_tier: ApiTierId,
    // Price overrides
    pub api_input_usd_per_m: Option<f64>,
    pub api_output_usd_per_m: Option<f64>,
    pub api_tpm_limit: Option<f64>,
    pub gpu_price_usd: Option<f64>,
    pub amortization_months: f64,
    /// Server, networking and rack cost as a fraction of GPU price.
    pub server_overhead: f64,
    pub kwh_usd: f64,
    pub pue: f64,
    pub ops_usd_month: f64,
    // Engine assumptions
    pub target_utilization: f64,
    pub max_batch: u32,
    // Calibration from a Pulse measurement (per replica)
    pub measured_tokens_per_s: Option<f64>,
    pub measured_concurrency: Option<u32>,
    pub measured_ttft_s: Option<f64>,
}

impl Default for Inputs {
    fn default() -> Self {
        Self {
            users: 500.0,
            active_share: 0.6,
            requests_per_user_day: 12.0,
            input_tokens: 1_500.0,
            output_tokens: 400.0,
            active_hours: 9.0,
            days_per_month: 22.0,
            peak_factor: 3.0,
            monthly_growth: 0.05,
            horizon_months: 24,
            max_ttft_s: 2.0,
            min_tokens_per_s: 20.0,
            data_must_stay: false,
            high_availability: true,
            model: ModelId::Llm32b,
            quant: Quant::Int8,
            gpu: GpuId::Auto,
            api_tier: ApiTierId::Auto,
            api_input_usd_per_m: None,
            api_output_usd_per_m: None,
            api_tpm_limit: None,
            gpu_price_usd: None,
            amortization_months: 36.0,
            server_overhead: 0.35,
            kwh_usd: 0.15,
            pue: 1.4,
            ops_usd_month: 4_000.0,
            target_utilization: 0.7,
            max_batch: 256,
            measured_tokens_per_s: None,
            measured_concurrency: None,
            measured_ttft_s: None,
        }
    }
}

fn within(name: &str, value: f64, min: f64, max: f64) -> Result<(), String> {
    if value.is_finite() && value >= min && value <= max {
        Ok(())
    } else {
        Err(format!("{name} must be between {min} and {max}"))
    }
}

impl Inputs {
    pub fn validate(&self) -> Result<(), String> {
        within("users", self.users, 1.0, 10_000_000.0)?;
        within("active_share", self.active_share, 0.001, 1.0)?;
        within(
            "requests_per_user_day",
            self.requests_per_user_day,
            0.01,
            10_000.0,
        )?;
        within("input_tokens", self.input_tokens, 1.0, 200_000.0)?;
        within("output_tokens", self.output_tokens, 1.0, 32_000.0)?;
        within("active_hours", self.active_hours, 1.0, 24.0)?;
        within("days_per_month", self.days_per_month, 1.0, 31.0)?;
        within("peak_factor", self.peak_factor, 1.0, 50.0)?;
        within("monthly_growth", self.monthly_growth, 0.0, 0.5)?;
        within("horizon_months", f64::from(self.horizon_months), 1.0, 60.0)?;
        within("max_ttft_s", self.max_ttft_s, 0.1, 600.0)?;
        within("min_tokens_per_s", self.min_tokens_per_s, 0.1, 1_000.0)?;
        within("amortization_months", self.amortization_months, 1.0, 120.0)?;
        within("server_overhead", self.server_overhead, 0.0, 5.0)?;
        within("kwh_usd", self.kwh_usd, 0.0, 5.0)?;
        within("pue", self.pue, 1.0, 3.0)?;
        within("ops_usd_month", self.ops_usd_month, 0.0, 1e7)?;
        within("target_utilization", self.target_utilization, 0.1, 0.95)?;
        within("max_batch", f64::from(self.max_batch), 1.0, 1024.0)?;
        for (name, value) in [
            ("api_input_usd_per_m", self.api_input_usd_per_m),
            ("api_output_usd_per_m", self.api_output_usd_per_m),
            ("gpu_price_usd", self.gpu_price_usd),
        ] {
            if let Some(v) = value {
                within(name, v, 0.0, 1e7)?;
            }
        }
        if let Some(v) = self.api_tpm_limit {
            within("api_tpm_limit", v, 1.0, 1e12)?;
        }
        if let Some(v) = self.measured_ttft_s {
            within("measured_ttft_s", v, 0.0, 600.0)?;
        }
        match (self.measured_tokens_per_s, self.measured_concurrency) {
            (None, None) => {}
            (Some(tps), Some(c)) => {
                within("measured_tokens_per_s", tps, 0.01, 1e7)?;
                within("measured_concurrency", f64::from(c), 1.0, 10_000.0)?;
                if self.gpu == GpuId::Auto {
                    return Err(
                        "measurements describe one machine: set gpu to the hardware you measured"
                            .into(),
                    );
                }
            }
            _ => {
                return Err(
                    "measured_tokens_per_s and measured_concurrency must be set together".into(),
                );
            }
        }
        Ok(())
    }

    /// Apply `key=value` overrides using the same field names as the JSON file.
    pub fn with_overrides<S: AsRef<str>>(&self, pairs: &[S]) -> Result<Self, String> {
        let mut value = serde_json::to_value(self).map_err(|e| e.to_string())?;
        let map = value.as_object_mut().ok_or("inputs are not an object")?;
        for pair in pairs {
            let (key, raw) = pair
                .as_ref()
                .split_once('=')
                .ok_or_else(|| format!("expected key=value, got '{}'", pair.as_ref()))?;
            if !map.contains_key(key) {
                return Err(format!(
                    "unknown parameter '{key}'; see `pulse plan --params`"
                ));
            }
            let parsed = serde_json::from_str(raw).unwrap_or_else(|_| Value::String(raw.into()));
            map.insert(key.into(), parsed);
        }
        serde_json::from_value(value).map_err(|e| format!("invalid value: {e}"))
    }
}
