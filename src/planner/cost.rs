//! Monthly cost of owned hardware and of a hosted API.

use super::{
    Inputs,
    catalog::{ApiTier, Gpu},
    demand::Demand,
};
use serde::Serialize;

const HOURS_PER_MONTH: f64 = 730.0;

#[derive(Clone, Copy, Debug, Serialize)]
pub struct OwnCost {
    pub capex_usd: f64,
    pub amortization_usd: f64,
    pub power_usd: f64,
    pub operations_usd: f64,
    pub total_usd: f64,
}

pub fn own_cost(i: &Inputs, gpu: &Gpu, gpus: u32) -> OwnCost {
    let n = f64::from(gpus);
    let capex = n * i.gpu_price_usd.unwrap_or(gpu.price_usd) * (1.0 + i.server_overhead);
    let amortization = capex / i.amortization_months;
    // Conservative: GPUs draw their rated power all month.
    let power = n * gpu.watts / 1000.0 * HOURS_PER_MONTH * i.pue * i.kwh_usd;
    OwnCost {
        capex_usd: capex,
        amortization_usd: amortization,
        power_usd: power,
        operations_usd: i.ops_usd_month,
        total_usd: amortization + power + i.ops_usd_month,
    }
}

/// Apply price overrides to a reference tier.
pub fn priced(i: &Inputs, mut tier: ApiTier) -> ApiTier {
    tier.input_usd_per_m = i.api_input_usd_per_m.unwrap_or(tier.input_usd_per_m);
    tier.output_usd_per_m = i.api_output_usd_per_m.unwrap_or(tier.output_usd_per_m);
    tier.tpm_limit = i.api_tpm_limit.unwrap_or(tier.tpm_limit);
    tier
}

pub fn api_cost_usd(tier: &ApiTier, d: &Demand) -> f64 {
    d.input_tokens_month / 1e6 * tier.input_usd_per_m
        + d.output_tokens_month / 1e6 * tier.output_usd_per_m
}
