use crate::adapter::Sample;
use hdrhistogram::Histogram;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Percentiles {
    pub count: u64,
    pub p50: f64,
    pub p90: f64,
    pub p95: f64,
    pub p99: f64,
}

pub fn nearest_rank(mut values: Vec<f64>) -> Option<Percentiles> {
    if values.is_empty() {
        return None;
    }
    values.sort_unstable_by(f64::total_cmp);
    let at = |q: usize| values[(q * values.len()).div_ceil(100) - 1];
    Some(Percentiles {
        count: values.len() as u64,
        p50: at(50),
        p90: at(90),
        p95: at(95),
        p99: at(99),
    })
}

pub fn histogram_ms(h: &Histogram<u64>) -> Option<Percentiles> {
    (!h.is_empty()).then(|| {
        let q = |p| h.value_at_quantile(p) as f64 / 1000.0;
        Percentiles {
            count: h.len(),
            p50: q(0.50),
            p90: q(0.90),
            p95: q(0.95),
            p99: q(0.99),
        }
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Metrics {
    pub latency_ms: Option<Percentiles>,
    pub first_content_ms: Option<Percentiles>,
    pub content_event_gap_ms: Option<Percentiles>,
    pub ttft_ms: Option<Percentiles>,
    pub inter_token_ms: Option<Percentiles>,
    pub client_tpot_ms: Option<Percentiles>,
    pub server_decode_tokens_per_second: Option<f64>,
    pub server_decode_ms_per_token: Option<f64>,
    pub fulfilled_requests_per_second: f64,
    pub settled_requests_per_second: f64,
    pub successful_output_tokens_per_second: Option<f64>,
    pub error_rate: Option<f64>,
    pub input_tokens_reported: Option<u64>,
    pub output_tokens_reported: Option<u64>,
    pub successful_with_input_usage: usize,
    pub successful_with_output_usage: usize,
    pub successful_with_decode_usage: usize,
    pub estimated_tokens: Option<u64>,
}

pub fn calculate(samples: &[Sample], gaps: &Histogram<u64>, wall_seconds: f64) -> Metrics {
    let ok: Vec<_> = samples.iter().filter(|s| s.fault.is_none()).collect();
    let errors = samples
        .iter()
        .filter(|s| {
            s.fault
                .as_ref()
                .is_some_and(|f| f != &crate::adapter::Fault::Cancelled)
        })
        .count();
    let with_input = ok.iter().filter(|s| s.input_tokens.is_some()).count();
    let with_output = ok.iter().filter(|s| s.output_tokens.is_some()).count();
    let denominator = ok.len() + errors;
    let input = (with_input > 0)
        .then(|| {
            ok.iter()
                .filter_map(|s| s.input_tokens)
                .try_fold(0u64, u64::checked_add)
        })
        .flatten();
    let output: Option<u64> = (with_output > 0)
        .then(|| {
            ok.iter()
                .filter_map(|s| s.output_tokens)
                .try_fold(0u64, u64::checked_add)
        })
        .flatten();
    let settled = denominator as f64;
    let rate = |count: f64| {
        if wall_seconds > 0.0 {
            count / wall_seconds
        } else {
            0.0
        }
    };
    let (decode_count, decode_tokens, decode_ns) = ok
        .iter()
        .filter_map(|s| {
            let tokens = s.output_tokens.filter(|n| *n > 0)?;
            Some((tokens, s.server_decode_ns?))
        })
        .fold((0, 0u128, 0u128), |(count, tokens, ns), (t, n)| {
            (count + 1, tokens + u128::from(t), ns + u128::from(n))
        });
    Metrics {
        latency_ms: nearest_rank(ok.iter().map(|s| s.elapsed_ms).collect()),
        first_content_ms: nearest_rank(ok.iter().filter_map(|s| s.first_content_ms).collect()),
        content_event_gap_ms: histogram_ms(gaps),
        ttft_ms: None,
        inter_token_ms: None,
        client_tpot_ms: None,
        estimated_tokens: None,
        server_decode_tokens_per_second: (decode_ns > 0)
            .then_some(decode_tokens as f64 * 1e9 / decode_ns as f64),
        server_decode_ms_per_token: (decode_tokens > 0)
            .then_some(decode_ns as f64 / 1e6 / decode_tokens as f64),
        successful_with_decode_usage: decode_count,
        fulfilled_requests_per_second: rate(ok.len() as f64),
        settled_requests_per_second: rate(settled),
        successful_output_tokens_per_second: output
            .filter(|_| with_output == ok.len() && wall_seconds > 0.0)
            .map(|t| rate(t as f64)),
        error_rate: (denominator > 0).then_some(errors as f64 / settled),
        input_tokens_reported: input,
        output_tokens_reported: output,
        successful_with_input_usage: with_input,
        successful_with_output_usage: with_output,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_nearest_rank_on_unsorted_input() {
        let q = nearest_rank((1..=100).rev().map(f64::from).collect()).unwrap();
        assert_eq!((q.p50, q.p90, q.p95, q.p99), (50.0, 90.0, 95.0, 99.0));
        assert_eq!(nearest_rank(vec![100.0, 2.0]).unwrap().p50, 2.0);
        assert!(nearest_rank(vec![]).is_none());
    }
}
