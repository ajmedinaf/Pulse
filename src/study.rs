use crate::{
    AppResult,
    capacity_cli::{self, CapacityArgs},
};
use pulse::{
    capacity::Slo,
    config::{Backend, ScenarioArgs},
    providers::Provider,
    stats::DEFAULT_BOOTSTRAP_SEED,
};
use serde::Deserialize;
use std::{
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    schema: u32,
    backend: BackendConfig,
    workload: WorkloadConfig,
    study: Study,
    slo: Slo,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BackendConfig {
    kind: Option<Backend>,
    provider: Option<Provider>,
    model: String,
    endpoint: Option<String>,
    api_key_env: Option<String>,
    include_usage: Option<bool>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkloadConfig {
    requests: usize,
    warmup: usize,
    max_tokens: u32,
    temperature: f32,
    timeout_ms: u64,
    seed: Option<u64>,
    prompt: Option<String>,
    dataset: Option<PathBuf>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Study {
    levels: Vec<usize>,
    repeat: usize,
    budget: usize,
    seconds: u64,
    #[serde(default)]
    demo: bool,
    #[serde(default)]
    assume_independent_repeats: bool,
    bootstrap_seed: Option<u64>,
    saturation_gain_percent: Option<f64>,
}
fn parse(input: &str, path: &Path, dir: PathBuf, tui: bool) -> AppResult<CapacityArgs> {
    let f: File = toml::from_str(input)?;
    if f.schema != 1 {
        return Err("unsupported study schema".into());
    }
    if f.workload.prompt.is_some() && f.workload.dataset.is_some() {
        return Err("select prompt or dataset, not both".into());
    }
    if f.backend.kind.is_some() == f.backend.provider.is_some() {
        return Err("study backend must specify exactly one of kind or provider".into());
    }
    let dataset = f
        .workload
        .dataset
        .map(|d| path.parent().unwrap_or_else(|| Path::new(".")).join(d));
    Ok(CapacityArgs {
        scenario: ScenarioArgs {
            backend: f.backend.kind.unwrap_or_default(),
            provider: f.backend.provider,
            endpoint: f.backend.endpoint,
            model: Some(f.backend.model),
            prompt: f.workload.prompt,
            dataset,
            requests: f.workload.requests,
            concurrency: 1,
            warmup: f.workload.warmup,
            max_tokens: f.workload.max_tokens,
            temperature: f.workload.temperature,
            seed: f.workload.seed,
            timeout_ms: f.workload.timeout_ms,
            api_key_env: f.backend.api_key_env,
            include_usage: f.backend.include_usage,
        },
        levels: f.study.levels,
        demo: f.study.demo,
        repeat: f.study.repeat,
        assume_independent_repeats: f.study.assume_independent_repeats,
        bootstrap_seed: f.study.bootstrap_seed.unwrap_or(DEFAULT_BOOTSTRAP_SEED),
        saturation_gain_percent: f.study.saturation_gain_percent.unwrap_or(5.0),
        budget: f.study.budget,
        seconds: f.study.seconds,
        dir,
        tui,
        slo: f.slo,
    })
}
pub async fn execute(path: &Path, dir: PathBuf, tui: bool) -> AppResult<u8> {
    let mut input = String::new();
    const MAX: u64 = 128 * 1024;
    std::fs::File::open(path)?
        .take(MAX + 1)
        .read_to_string(&mut input)?;
    if input.len() as u64 > MAX {
        return Err("study file exceeds 128 KiB".into());
    }
    capacity_cli::execute(parse(&input, path, dir, tui)?).await
}
#[cfg(test)]
mod tests {
    #[test]
    fn rejects_schema_mismatches_and_unknown_keys() {
        use super::*;
        let input = include_str!("../examples/capacity-demo.toml");
        let p = Path::new("examples/capacity-demo.toml");
        assert!(parse(input, p, PathBuf::from("output"), false).is_ok());
        assert!(
            parse(
                &input.replace("schema = 1", "schema = 2"),
                p,
                PathBuf::from("output"),
                false
            )
            .is_err()
        );
        assert!(
            parse(
                &input.replace("[backend]", "secret = \"nope\"\n[backend]"),
                p,
                PathBuf::from("output"),
                false
            )
            .is_err()
        );
    }
}
