use super::{AppResult, Signal, scenario_key, terminal, workload};
use clap::Args;
use pulse::{
    capacity::{
        Capacity, PointStatistics, SaturationOutcome, Slo, Verdict, assess_saturation,
        report_marginal_gains,
    },
    config::ScenarioArgs,
    engine::{Engine, FixtureInfo, Live, Run},
    mock::{Fixture, Mock},
    report,
    stats::{DEFAULT_BOOTSTRAP_SEED, summarize},
};
use std::{
    io::Write,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

#[derive(Args)]
pub struct CapacityArgs {
    #[command(flatten)]
    pub(crate) scenario: ScenarioArgs,
    #[arg(long, value_delimiter = ',', default_value = "1,2,4,8")]
    pub(crate) levels: Vec<usize>,
    /// Use the loopback fixture instead of a real model.
    #[arg(long)]
    pub(crate) demo: bool,
    #[arg(long, default_value_t = 1)]
    pub(crate) repeat: usize,
    /// Allow a run-level confidence interval if repeats are genuinely independent.
    #[arg(long)]
    pub(crate) assume_independent_repeats: bool,
    /// Seed for resampling complete independent repeats (not the model seed).
    #[arg(long, default_value_t = DEFAULT_BOOTSTRAP_SEED)]
    pub(crate) bootstrap_seed: u64,
    /// Maximum throughput gain per doubling to consider a plateau (percent).
    #[arg(long, default_value_t = 5.0)]
    pub(crate) saturation_gain_percent: f64,
    /// Max scheduled measured + warm-up requests across all levels.
    #[arg(long, default_value_t = 5000)]
    pub(crate) budget: usize,
    /// Wall-clock budget including warm-up and per-run file writes.
    #[arg(long, default_value_t = 240)]
    pub(crate) seconds: u64,
    #[arg(long)]
    pub(crate) dir: PathBuf,
    #[arg(long)]
    pub(crate) tui: bool,
    #[command(flatten)]
    pub(crate) slo: Slo,
}

pub async fn execute(args: CapacityArgs) -> AppResult<u8> {
    args.slo.validate()?;
    if !(0.0..=100.0).contains(&args.saturation_gain_percent) {
        return Err("saturation gain threshold must be between 0 and 100 percent".into());
    }
    let mut levels = args.levels.clone();
    levels.sort_unstable();
    if levels.is_empty()
        || levels.len() > 32
        || levels.windows(2).any(|p| p[0] == p[1])
        || !(1..=12).contains(&args.repeat)
        || !(1..=3600).contains(&args.seconds)
        || !(1..=25_000).contains(&args.budget)
    {
        return Err("invalid study limits: use 1-32 unique levels, 1-12 repeats, a budget of at most 25000 and 1-3600 seconds".into());
    }
    let mut scenario = args.scenario.scenario();
    if levels
        .last()
        .is_some_and(|&level| scenario.requests < level)
    {
        return Err("measured requests must cover every concurrency level; increase --requests or lower --levels".into());
    }
    let fixture = if args.demo {
        if args.scenario.endpoint.is_some()
            || args.scenario.api_key_env.is_some()
            || args.scenario.provider.is_some()
        {
            return Err("demo does not accept a provider, endpoint or credentials".into());
        }
        let f = Fixture::default();
        scenario.model = "pulse-demo".into();
        scenario.max_tokens = scenario.max_tokens.min(24);
        let mock = Mock::start(f).await?;
        scenario.endpoint = format!("http://{}{}", mock.addr, scenario.backend.path());
        Some((
            mock,
            FixtureInfo {
                behavior: "normal".into(),
                first_ms: f.first_ms,
                gap_ms: f.gap_ms,
                slots: f.slots,
            },
        ))
    } else {
        None
    };
    for &level in &levels {
        scenario.concurrency = level;
        scenario.validate()?;
    }
    let planned = (scenario.requests + scenario.warmup) * levels.len() * args.repeat;
    if planned > args.budget {
        return Err(format!(
            "study needs {planned} requests but budget is {}",
            args.budget
        )
        .into());
    }
    let mut outputs = vec![
        args.dir.join("capacity.json"),
        args.dir.join("capacity.html"),
    ];
    outputs.extend(
        levels
            .iter()
            .flat_map(|c| (1..=args.repeat).map(move |r| format!("c{c}-r{r}.json")))
            .map(|name| args.dir.join(name)),
    );
    if outputs.iter().any(|p| p.exists()) {
        return Err("at least one study output already exists".into());
    }
    let w = workload(&args.scenario)?;
    let auth = scenario_key(&args.scenario)?;
    std::fs::create_dir_all(&args.dir)?;
    let stop = CancellationToken::new();
    let _signal = Signal::new(&stop);
    let timer = stop.clone();
    let duration = Duration::from_secs(args.seconds);
    let _deadline = Abort(tokio::spawn(async move {
        tokio::time::sleep(duration).await;
        timer.cancel();
    }));
    let mut runs = Vec::<Run>::new();
    // Alternate sweep direction to reduce deterministic order effects without claiming independence.
    for rep in 1..=args.repeat {
        let ordered: Box<dyn Iterator<Item = &usize>> = if rep % 2 == 1 {
            Box::new(levels.iter())
        } else {
            Box::new(levels.iter().rev())
        };
        for &c in ordered {
            if stop.is_cancelled() {
                break;
            }
            scenario.concurrency = c;
            println!("Measuring concurrency {c} (repeat {rep}/{})", args.repeat);
            let e = Engine::new(
                scenario.clone(),
                w.clone(),
                auth.as_deref(),
                fixture.as_ref().map(|f| f.1.clone()),
            )?;
            let run = e
                .run(stop.clone(), watch::channel(Live::default()).0)
                .await?;
            report::write_new(
                &args.dir.join(format!("c{c}-r{rep}.json")),
                &run,
                report::Format::Json,
            )?;
            runs.push(run);
        }
    }
    let interrupted = stop.is_cancelled();
    let Some(c) = Capacity::analyze(&runs, args.slo, interrupted) else {
        return Ok(130);
    };
    let mut c = aggregate(c, &runs, &levels, &args);
    report_marginal_gains(&mut c.points);
    c.saturation = Some(assess_saturation(
        &c.points,
        args.saturation_gain_percent / 100.0,
        c.interrupted,
    ));
    save(
        &args.dir.join("capacity.json"),
        &serde_json::to_vec_pretty(&c)?,
    )?;
    save(
        &args.dir.join("capacity.html"),
        pulse::html::capacity_html(&c).as_bytes(),
    )?;
    println!(
        "{} | {:?}/{}",
        report::label(c.provenance),
        c.backend,
        c.model
    );
    println!("  C    Req/s    P95 ms   Goodput   Status");
    if let Some(note) = &c.recommendation_note {
        println!("Evidence: {note}");
    }
    for p in &c.points {
        println!(
            "{:>3} {:>8.2} {:>9} {:>9}   {:?}",
            p.concurrency,
            p.successful_per_second,
            report::display(p.latency_p95_ms),
            report::display(p.slo.goodput),
            p.slo.verdict
        );
    }
    println!(
        "Best throughput: {:?}; best goodput: {:?}; first failure: {:?}",
        c.best_throughput, c.best_goodput, c.first_failure
    );
    println!(
        "Recommended among tested levels: {} (not a production guarantee)",
        c.recommended.map_or("none".into(), |x| x.to_string())
    );
    if let Some(saturation) = c.saturation {
        match saturation.outcome {
            SaturationOutcome::Observed { concurrency } => println!(
                "Observed throughput plateau from c={concurrency}; not a hardware attribution."
            ),
            SaturationOutcome::Indeterminate { reason } => {
                println!("Saturation indeterminate: {}.", reason.detail())
            }
        }
    }
    if args.tui {
        terminal::capacity_view(&c)?;
    }
    Ok(if interrupted { 130 } else { 0 })
}

fn aggregate(mut c: Capacity, runs: &[Run], levels: &[usize], args: &CapacityArgs) -> Capacity {
    let median = |mut samples: Vec<f64>| {
        samples.sort_by(f64::total_cmp);
        let m = samples.len() / 2;
        if samples.is_empty() {
            None
        } else if samples.len() % 2 == 1 {
            Some(samples[m])
        } else {
            Some((samples[m - 1] + samples[m]) / 2.0)
        }
    };
    let mut summary = Vec::new();
    for &level in levels {
        let points: Vec<_> = c.points.iter().filter(|p| p.concurrency == level).collect();
        let Some(base) = points.first() else { continue };
        let mut p = (*base).clone();
        p.coverage = Some(pulse::validity::Coverage::from_runs(
            runs.iter().filter(|r| r.scenario.concurrency == level),
            args.repeat,
        ));
        let completed: Vec<_> = runs
            .iter()
            .filter(|r| {
                r.scenario.concurrency == level
                    && !r.interrupted
                    && r.started == r.scenario.requests
                    && r.warmup_failed == 0
                    && r.warmup_completed == r.scenario.warmup
            })
            .collect();
        let summarize_metric = |f: fn(&Run) -> Option<f64>| {
            summarize(
                completed.iter().map(|r| f(r)),
                args.repeat,
                args.assume_independent_repeats,
                args.bootstrap_seed,
            )
        };
        let objectives: Vec<_> = completed.iter().map(|r| args.slo.evaluate(r)).collect();
        let objective_metric = |f: fn(&pulse::capacity::SloResult) -> Option<f64>| {
            summarize(
                objectives.iter().map(f),
                args.repeat,
                args.assume_independent_repeats,
                args.bootstrap_seed,
            )
        };
        p.repeat_statistics = Some(PointStatistics {
            throughput: summarize_metric(|r| Some(r.metrics.fulfilled_requests_per_second)),
            output_tokens_per_second: summarize_metric(|r| {
                r.metrics.successful_output_tokens_per_second
            }),
            latency_p95_ms: summarize_metric(|r| r.metrics.latency_ms.as_ref().map(|p| p.p95)),
            first_content_p95_ms: summarize_metric(|r| {
                r.metrics.first_content_ms.as_ref().map(|p| p.p95)
            }),
            error_rate: summarize_metric(|r| r.metrics.error_rate),
            goodput: objective_metric(|s| s.goodput),
            slo_compliance: objective_metric(|s| s.compliance),
        });
        p.successful_per_second =
            median(points.iter().map(|p| p.successful_per_second).collect()).unwrap_or_default();
        p.output_tokens_per_second = median(
            points
                .iter()
                .filter_map(|p| p.output_tokens_per_second)
                .collect(),
        );
        p.latency_p95_ms = median(points.iter().filter_map(|p| p.latency_p95_ms).collect());
        p.first_content_p95_ms = median(
            points
                .iter()
                .filter_map(|p| p.first_content_p95_ms)
                .collect(),
        );
        p.error_rate = median(points.iter().filter_map(|p| p.error_rate).collect());
        p.slo.goodput = median(points.iter().filter_map(|p| p.slo.goodput).collect());
        p.slo.compliant = points.iter().map(|p| p.slo.compliant).sum();
        p.slo.settled = points.iter().map(|p| p.slo.settled).sum();
        p.slo.first_content_missing = points.iter().map(|p| p.slo.first_content_missing).sum();
        p.slo.verdict = if completed.len() != args.repeat
            || points
                .iter()
                .any(|p| p.slo.verdict == Verdict::NotEvaluable)
        {
            Verdict::NotEvaluable
        } else if points.iter().any(|p| p.slo.verdict == Verdict::Fail) {
            Verdict::Fail
        } else {
            Verdict::Pass
        };
        p.slo.compliance = (args.slo.has_request_limits()
            && p.slo.verdict != Verdict::NotEvaluable
            && p.slo.settled > 0)
            .then_some(p.slo.compliant as f64 / p.slo.settled as f64);
        p.slo.reasons = points
            .iter()
            .flat_map(|p| p.slo.reasons.iter().cloned())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        if completed.len() != args.repeat {
            p.slo.goodput = None;
            p.slo.reasons.push(
                "Expected complete repeats with successful warm-up were not available.".into(),
            );
        }
        p.succeeded = points.iter().map(|p| p.succeeded).sum();
        p.failed = points.iter().map(|p| p.failed).sum();
        p.elapsed_ms = median(points.iter().map(|p| p.elapsed_ms).collect()).unwrap_or_default();
        summary.push(p);
    }
    let best = |filter: fn(&pulse::capacity::Point) -> bool,
                value: fn(&pulse::capacity::Point) -> f64| {
        summary
            .iter()
            .filter(|p| filter(p))
            .max_by(|a, b| {
                value(a)
                    .total_cmp(&value(b))
                    .then(b.concurrency.cmp(&a.concurrency))
            })
            .map(|p| p.concurrency)
    };
    c.best_throughput = best(
        |p| p.succeeded > 0 && p.slo.verdict != Verdict::NotEvaluable,
        |p| p.successful_per_second,
    );
    c.best_goodput = best(
        |p| p.slo.goodput.is_some() && p.slo.verdict != Verdict::NotEvaluable,
        |p| p.slo.goodput.unwrap_or_default(),
    );
    let (recommendation, note) = pulse::capacity::recommend(&summary, args.slo, c.interrupted);
    c.recommended = recommendation;
    c.recommendation_note = Some(note.into());
    c.first_failure = summary
        .iter()
        .find(|p| p.slo.verdict == Verdict::Fail)
        .map(|p| p.concurrency);
    c.points = summary;
    c.repeats = levels
        .iter()
        .map(|n| {
            runs.iter()
                .filter(|r| {
                    r.scenario.concurrency == *n
                        && !r.interrupted
                        && r.started == r.scenario.requests
                        && r.warmup_failed == 0
                        && r.warmup_completed == r.scenario.warmup
                })
                .count()
        })
        .min()
        .unwrap_or_default();
    c
}

fn save(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut out = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)?;
    if let Err(e) = out.write_all(bytes).and_then(|()| out.sync_all()) {
        drop(out);
        let _ = std::fs::remove_file(path);
        return Err(e);
    }
    Ok(())
}
struct Abort(tokio::task::JoinHandle<()>);
impl Drop for Abort {
    fn drop(&mut self) {
        self.0.abort();
    }
}
