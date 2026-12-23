//! `simulate` and `sweep`.

use super::{Simulation, common::*};
use pulse::{
    config::{DEFAULT_PROMPT, Scenario, ScenarioArgs},
    engine::{Engine, FixtureInfo, Live},
    mock::{Fixture, Mock},
    report::{self, Format},
    workload::Workload,
};
use std::path::PathBuf;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

pub(super) async fn simulate(simulation: Simulation) -> AppResult<u8> {
    let fixture = Fixture {
        behavior: simulation.behavior,
        first_ms: simulation.first_ms,
        gap_ms: simulation.gap_ms,
        slots: simulation.slots,
    };
    let validate = Scenario {
        backend: simulation.backend,
        endpoint: format!("http://127.0.0.1{}", simulation.backend.path()),
        model: "pulse-demo".into(), // Preserve the fixture model ID in saved results.
        requests: simulation.requests,
        concurrency: simulation.concurrency,
        warmup: simulation.warmup,
        max_tokens: simulation.max_tokens,
        temperature: 0.0,
        seed: Some(42),
        timeout_ms: simulation.timeout_ms,
        include_usage: true,
    };
    validate.validate()?;
    if simulation.max_tokens > 24 {
        return Err("fixture max-tokens cannot exceed 24".into());
    }
    let server = Mock::start(fixture).await?;
    let s = Scenario {
        endpoint: format!("http://{}{}", server.addr, simulation.backend.path()),
        ..validate
    };
    let info = FixtureInfo {
        behavior: format!("{:?}", simulation.behavior).to_lowercase(),
        first_ms: simulation.first_ms,
        gap_ms: simulation.gap_ms,
        slots: simulation.slots,
    };
    let work = Workload::new(vec![DEFAULT_PROMPT.to_owned()])?;
    run_one(s, work, None, Some(info), simulation.out).await
}

pub(super) async fn sweep(
    scenario: ScenarioArgs,
    levels: Vec<usize>,
    dir: PathBuf,
) -> AppResult<u8> {
    if levels.is_empty()
        || levels.len() > 32
        || levels
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            != levels.len()
    {
        return Err("supply 1–32 distinct concurrency levels".into());
    }
    let paths: Vec<_> = levels
        .iter()
        .map(|c| dir.join(format!("c{c}.json")))
        .collect();
    let plans: Vec<_> = levels
        .into_iter()
        .map(|concurrency| Scenario {
            concurrency,
            ..scenario.scenario()
        })
        .collect();
    for plan in &plans {
        plan.validate()?;
    }
    if paths.iter().any(|p| p.exists()) {
        return Err("at least one sweep output already exists".into());
    }
    let work = workload(&scenario)?;
    let auth = scenario_key(&scenario)?;
    std::fs::create_dir_all(&dir)?;
    let stop = CancellationToken::new();
    let _signal = Signal::new(&stop);
    let mut runs = Vec::new();
    for (plan, path) in plans.into_iter().zip(&paths) {
        if stop.is_cancelled() {
            break;
        }
        let engine = Engine::new(plan, work.clone(), auth.as_deref(), None)?;
        let run = engine
            .run(stop.clone(), watch::channel(Live::default()).0)
            .await?;
        report::write_new(path, &run, Format::Json)?;
        println!("{}", report::summary(&run));
        if let Some(o) = &run.open_loop {
            println!(
                "Open-loop: {:.2}/s configured • {} offered • {} rejected • {} queued then abandoned",
                o.config.requests_per_second,
                o.offered,
                o.rejected.len(),
                o.abandoned_before_dispatch
            );
        }
        runs.push(run);
    }
    if runs.len() > 1 {
        println!("\nConcurrency  Latency p95 ms  Successful req/s  Successful output tokens/s");
        for run in &runs {
            println!(
                "{:>11}  {:>14}  {:>16.2}  {:>26}",
                run.scenario.concurrency,
                report::display(run.metrics.latency_ms.as_ref().map(|p| p.p95)),
                run.metrics.fulfilled_requests_per_second,
                report::display(run.metrics.successful_output_tokens_per_second)
            );
        }
    }
    if stop.is_cancelled() {
        return Ok(130);
    }
    Ok(if runs.iter().any(|r| r.failed > 0) {
        2
    } else {
        0
    })
}
