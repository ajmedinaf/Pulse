//! Queueing and response time.

use super::{Inputs, hardware::Replica};

pub const NETWORK_S: f64 = 0.05;
/// p95 of an exponential wait is ln(20), about three times its mean.
const P95_OVER_MEAN: f64 = 3.0;

/// Sakasegawa's approximation of the M/M/c mean queue wait.
/// Returns infinity when the servers cannot keep up.
pub fn queue_wait_s(arrivals_per_s: f64, service_s: f64, servers: u32) -> f64 {
    let c = f64::from(servers);
    let rho = arrivals_per_s * service_s / c;
    if servers == 0 || rho >= 1.0 {
        return f64::INFINITY;
    }
    rho.powf((2.0 * (c + 1.0)).sqrt() - 1.0) / (c * (1.0 - rho)) * service_s
}

/// p95 time to first token with `replicas` serving `peak_rps`.
pub fn ttft_p95_s(i: &Inputs, r: &Replica, peak_rps: f64, replicas: u32) -> f64 {
    let own = i
        .measured_ttft_s
        .unwrap_or(NETWORK_S + i.input_tokens / r.prefill_tokens_per_s + r.step_s);
    own + P95_OVER_MEAN * queue_wait_s(peak_rps, 1.0 / r.requests_per_s, replicas)
}
