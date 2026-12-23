//! Replace assumed throughput with what Pulse measured on real hardware.

use super::Inputs;
use crate::{capacity::Capacity, engine::Provenance, engine::Run};
use serde_json::Value;

#[derive(Clone, Debug)]
pub struct Measurement {
    pub tokens_per_s: f64,
    pub concurrency: u32,
    pub ttft_s: Option<f64>,
    pub source: String,
}

impl Measurement {
    pub fn apply(&self, inputs: &mut Inputs) {
        inputs.measured_tokens_per_s = Some(self.tokens_per_s);
        inputs.measured_concurrency = Some(self.concurrency);
        inputs.measured_ttft_s = self.ttft_s;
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
        build(tokens, level, first, study.provenance, &study.model)
    } else {
        let run: Run = serde_json::from_value(value).map_err(|e| e.to_string())?;
        if run.succeeded == 0 {
            return Err("the run has no successful requests".into());
        }
        build(
            run.metrics.successful_output_tokens_per_second,
            run.scenario.concurrency,
            run.metrics.first_content_ms.as_ref().map(|p| p.p95),
            run.provenance,
            &run.scenario.model,
        )
    }
}

fn build(
    tokens: Option<f64>,
    concurrency: usize,
    first_ms: Option<f64>,
    provenance: Provenance,
    model: &str,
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
    })
}
