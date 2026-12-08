use crate::{engine::Run, metrics::nearest_rank};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperatorContext {
    pub cpu: Option<String>,
    pub gpu: Option<String>,
    pub ram: Option<String>,
    pub backend_version: Option<String>,
    pub model_revision: Option<String>,
    pub quantization: Option<String>,
    pub runtime: Option<String>,
}

impl OperatorContext {
    fn from_env() -> Self {
        let field = |key| {
            std::env::var(key).ok().filter(|s| {
                !s.trim().is_empty() && s.len() <= 160 && !s.chars().any(char::is_control)
            })
        };
        Self {
            cpu: field("PULSE_CPU"),
            gpu: field("PULSE_GPU"),
            ram: field("PULSE_RAM"),
            backend_version: field("PULSE_BACKEND_VERSION"),
            model_revision: field("PULSE_MODEL_REVISION"),
            quantization: field("PULSE_QUANTIZATION"),
            runtime: field("PULSE_RUNTIME"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fingerprint {
    pub config_fnv1a64: String,
    pub method_version: u32,
    pub build_commit: Option<String>,
    pub os: String,
    pub arch: String,
    pub execution_mode: String,
    pub operator_declared: OperatorContext,
}

impl Fingerprint {
    pub fn capture(run: &Run, execution_mode: &str) -> Self {
        let mut out = Self {
            config_fnv1a64: String::new(),
            method_version: 1,
            build_commit: option_env!("PULSE_BUILD_COMMIT").map(str::to_owned),
            os: std::env::consts::OS.into(),
            arch: std::env::consts::ARCH.into(),
            execution_mode: execution_mode.into(),
            operator_declared: OperatorContext::from_env(),
        };
        out.config_fnv1a64 = out.compute(run);
        out
    }

    pub fn compute(&self, run: &Run) -> String {
        let s = &run.scenario;
        // serde_json maps use sorted keys; do not include endpoint addresses, prompts, headers or timestamps.
        let canonical = json!({
            "schema": run.schema, "method": self.method_version,
            "pulse": run.pulse_version, "commit": self.build_commit,
            "os": self.os, "arch": self.arch, "execution_mode": self.execution_mode,
            "operator_declared": self.operator_declared,
            "backend": s.backend, "model": s.model, "provenance": run.provenance,
            "requests": s.requests, "concurrency": s.concurrency, "warmup": s.warmup,
            "temperature": s.temperature, "seed": s.seed, "max_tokens": s.max_tokens,
            "timeout_ms": s.timeout_ms, "include_usage": s.include_usage,
            "workload": run.workload, "fixture": run.fixture,
            "arrival": run.open_loop.as_ref().map(|o| o.config)
        });
        let hash = canonical
            .to_string()
            .bytes()
            .fold(0xcbf29ce484222325_u64, |h, b| {
                (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
            });
        format!("{hash:016x}")
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ArrivalObservation {
    pub successful_arrival_to_completion_ms: Option<crate::metrics::Percentiles>,
    pub scheduling_lag_ms: Option<crate::metrics::Percentiles>,
    pub admitted_queue_ms: Option<crate::metrics::Percentiles>,
    pub never_offered: usize,
}

impl ArrivalObservation {
    pub fn from_run(run: &Run) -> Option<Self> {
        let open = run.open_loop.as_ref()?;
        let timing = || run.requests.iter().filter_map(|s| s.timing.as_ref());
        Some(Self {
            successful_arrival_to_completion_ms: nearest_rank(
                run.requests
                    .iter()
                    .filter(|s| s.fault.is_none())
                    .filter_map(|s| s.timing.as_ref()?.arrival_to_completion_ms)
                    .collect(),
            ),
            scheduling_lag_ms: nearest_rank(
                timing()
                    .filter_map(|t| t.scheduler_lag_ms)
                    .chain(open.rejected.iter().map(|r| r.scheduler_lag_ms))
                    .collect(),
            ),
            admitted_queue_ms: nearest_rank(timing().filter_map(|t| t.client_queue_ms).collect()),
            never_offered: run.scenario.requests - open.offered,
        })
    }
}
