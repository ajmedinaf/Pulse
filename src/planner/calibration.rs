//! Replace assumed throughput with what Pulse measured on real hardware.

use super::{Inputs, catalog::GPUS, hardware};
use crate::{capacity::Capacity, engine::Provenance, engine::Run};
use serde_json::Value;

#[derive(Clone, Debug)]
pub struct Measurement {
    pub tokens_per_s: f64,
    pub concurrency: u32,
    pub ttft_s: Option<f64>,
    pub source: String,
    /// Mean prompt and answer tokens of the measured requests, when the file has them.
    pub workload: Option<(f64, f64)>,
}

impl Measurement {
    pub fn apply(&self, inputs: &mut Inputs) {
        inputs.measured_tokens_per_s = Some(self.tokens_per_s);
        inputs.measured_concurrency = Some(self.concurrency);
        inputs.measured_ttft_s = self.ttft_s;
    }

    /// Output tokens per second the hardware model expects for this test, to set
    /// against the measured figure. `inputs` must name the GPU, model and precision.
    pub fn predicted_tokens_per_s(&self, inputs: &Inputs) -> Result<f64, String> {
        let gpu = GPUS
            .iter()
            .find(|g| g.id == inputs.gpu)
            .ok_or("set gpu to the hardware you measured")?;
        let mut test = inputs.clone();
        test.measured_tokens_per_s = None;
        test.measured_concurrency = None;
        test.measured_ttft_s = None;
        test.max_batch = self.concurrency;
        if let Some((prompt, answer)) = self.workload {
            test.input_tokens = prompt;
            test.output_tokens = answer;
        }
        let replica = hardware::replica(&test, gpu)?;
        Ok(replica.requests_per_s * test.output_tokens)
    }
}

/// Read a saved `pulse capacity` study or a single benchmark run.
pub fn from_json(bytes: &[u8]) -> Result<Measurement, String> {
    let value: Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    if value.get("points").is_some() {
        let study: Capacity = serde_json::from_value(value).map_err(|e| e.to_string())?;
        let level = study.recommended.or(study.best_goodput).ok_or(
            "the study has no level that met its objectives; measure again before calibrating",
        )?;
        let point = study
            .points
            .iter()
            .find(|p| p.concurrency == level)
            .ok_or("the recommended level is missing from the study")?;
        let stats = point.repeat_statistics.as_ref();
        let tokens = stats
            .and_then(|s| s.output_tokens_per_second.median)
            .or(point.output_tokens_per_second);
        let first = stats
            .and_then(|s| s.first_content_p95_ms.median)
            .or(point.first_content_p95_ms);
        build(tokens, level, first, study.provenance, &study.model, None)
    } else {
        let run: Run = serde_json::from_value(value).map_err(|e| e.to_string())?;
        if run.succeeded == 0 {
            return Err("the run has no successful requests".into());
        }
        let mean = |total: Option<u64>, count: usize| {
            total.filter(|_| count > 0).map(|t| t as f64 / count as f64)
        };
        let workload = mean(
            run.metrics.input_tokens_reported,
            run.metrics.successful_with_input_usage,
        )
        .zip(mean(
            run.metrics.output_tokens_reported,
            run.metrics.successful_with_output_usage,
        ));
        build(
            run.metrics.successful_output_tokens_per_second,
            run.scenario.concurrency,
            run.metrics.first_content_ms.as_ref().map(|p| p.p95),
            run.provenance,
            &run.scenario.model,
            workload,
        )
    }
}

fn build(
    tokens: Option<f64>,
    concurrency: usize,
    first_ms: Option<f64>,
    provenance: Provenance,
    model: &str,
    workload: Option<(f64, f64)>,
) -> Result<Measurement, String> {
    let kind = match provenance {
        Provenance::MeasuredEndpoint => "measured",
        Provenance::SyntheticFixture => "SYNTHETIC fixture, not a real model:",
    };
    let model: String = model.chars().filter(|c| !c.is_control()).take(80).collect();
    Ok(Measurement {
        tokens_per_s: tokens
            .filter(|t| t.is_finite() && *t > 0.0)
            .ok_or("the file has no output token throughput (provider usage was not reported)")?,
        concurrency: u32::try_from(concurrency).map_err(|e| e.to_string())?,
        ttft_s: first_ms.map(|ms| ms / 1000.0),
        source: format!("{kind} {model} at concurrency {concurrency}"),
        workload,
    })
}
