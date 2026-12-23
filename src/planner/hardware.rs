//! VRAM and throughput of one model replica (a group of GPUs serving one copy).

use super::{Inputs, catalog::Gpu};
use serde::Serialize;

/// Fraction of VRAM usable by the engine.
pub const USABLE_VRAM: f64 = 0.9;
/// Activation buffers and runtime overhead per GPU.
pub const OVERHEAD_GB: f64 = 1.0;
pub const BANDWIDTH_EFFICIENCY: f64 = 0.7;
pub const COMPUTE_EFFICIENCY: f64 = 0.5;
/// Scaling of each extra GPU in a tensor-parallel group.
pub const PARALLEL_EFFICIENCY: f64 = 0.85;
const MIN_SEQUENCES: f64 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BatchLimit {
    /// The KV cache fills the remaining VRAM.
    Vram,
    /// A larger batch would stream slower than the minimum tokens per second.
    StreamSpeed,
    /// The serving engine's configured maximum.
    EngineMax,
    /// Taken from a measurement.
    Measured,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Replica {
    pub gpus: u32,
    pub weights_gb: f64,
    pub kv_gb_per_sequence: f64,
    pub kv_slots: u32,
    pub batch: u32,
    pub batch_limit: BatchLimit,
    /// Seconds per decoded token for one stream at this batch size.
    pub step_s: f64,
    pub decode_tokens_per_s: f64,
    pub prefill_tokens_per_s: f64,
    pub requests_per_s: f64,
}

impl Replica {
    pub fn stream_tokens_per_s(&self) -> f64 {
        1.0 / self.step_s
    }
    /// Share of busy GPU time spent reading prompts.
    pub fn prefill_share(&self, i: &Inputs) -> f64 {
        (i.input_tokens / self.prefill_tokens_per_s) * self.requests_per_s
    }
}

pub fn weights_gb(i: &Inputs) -> f64 {
    i.model.spec().params_billion * i.quant.bytes_per_param()
}

/// KV cache: keys and values (2) x layers x KV heads x head size x 2 bytes.
pub fn kv_bytes_per_token(i: &Inputs) -> f64 {
    let m = i.model.spec();
    2.0 * f64::from(m.layers) * f64::from(m.kv_heads) * f64::from(m.head_dim) * 2.0
}

pub fn replica(i: &Inputs, gpu: &Gpu) -> Result<Replica, String> {
    let weights = weights_gb(i);
    let kv_token = kv_bytes_per_token(i);
    let sequence = kv_token * (i.input_tokens + i.output_tokens) / 1e9;
    let free = |n: u32| f64::from(n) * (gpu.vram_gb * USABLE_VRAM - OVERHEAD_GB) - weights;
    let gpus = [1, 2, 4, 8, 16]
        .into_iter()
        .find(|&n| free(n) >= sequence * MIN_SEQUENCES)
        .ok_or_else(|| format!("model and context do not fit in 16 x {}", gpu.label))?;
    let kv_slots = (free(gpus) / sequence).floor().min(100_000.0) as u32;

    let scale = if gpus == 1 {
        1.0
    } else {
        f64::from(gpus) * PARALLEL_EFFICIENCY
    };
    let bandwidth = gpu.bandwidth_gb_s * 1e9 * BANDWIDTH_EFFICIENCY * scale;
    let flops = gpu.dense_tflops * 1e12 * COMPUTE_EFFICIENCY * scale;
    let params = i.model.spec().params_billion * 1e9;
    // Average context held while generating: the prompt plus half the answer.
    let context = i.input_tokens + i.output_tokens / 2.0;
    let step = |batch: u32| {
        let b = f64::from(batch);
        (weights * 1e9 + b * kv_token * context) / bandwidth + b * 2.0 * params / flops
    };
    let prefill = flops / (2.0 * params);

    let (batch, batch_limit, step_s, decode, requests) =
        match (i.measured_tokens_per_s, i.measured_concurrency) {
            (Some(tps), Some(c)) => (
                c,
                BatchLimit::Measured,
                f64::from(c) / tps,
                tps,
                tps / i.output_tokens,
            ),
            _ => {
                let ceiling = kv_slots.min(i.max_batch);
                // step() grows with batch, so the last batch that is fast enough is the best.
                let fast = (1..=ceiling)
                    .take_while(|&b| 1.0 / step(b) >= i.min_tokens_per_s)
                    .last()
                    .ok_or_else(|| {
                        format!(
                            "{} streams {:.0} tokens/s for a single user, below the {} required",
                            gpu.label,
                            1.0 / step(1),
                            i.min_tokens_per_s
                        )
                    })?;
                let limit = if fast < ceiling {
                    BatchLimit::StreamSpeed
                } else if kv_slots < i.max_batch {
                    BatchLimit::Vram
                } else {
                    BatchLimit::EngineMax
                };
                let decode = f64::from(fast) / step(fast);
                let seconds = i.output_tokens / decode + i.input_tokens / prefill;
                (fast, limit, step(fast), decode, 1.0 / seconds)
            }
        };
    Ok(Replica {
        gpus,
        weights_gb: weights,
        kv_gb_per_sequence: sequence,
        kv_slots,
        batch,
        batch_limit,
        step_s,
        decode_tokens_per_s: decode,
        prefill_tokens_per_s: prefill,
        requests_per_s: requests,
    })
}
