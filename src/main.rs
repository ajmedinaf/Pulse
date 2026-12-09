mod capacity_cli;
mod discovery;
mod study;
mod terminal;
use clap::{Args, CommandFactory, FromArgMatches, Parser, Subcommand};
use pulse::{
    config::{Backend, DEFAULT_PROMPT, Scenario, ScenarioArgs},
    engine::{Engine, FixtureInfo, Live},
    mock::{Behavior, Fixture, Mock},
    providers::Provider,
    report::{self, Format},
    workload::Workload,
};
use std::{
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

#[derive(Parser)]
#[command(
    name = "pulse",
    bin_name = "pulse",
    version,
    about = "Measure inference performance, discover capacity, and gate regressions",
    override_usage = "pulse <MODEL> [OPTIONS]\n       pulse <COMMAND> [OPTIONS]",
    after_help = "Start with Ollama: pulse gemma3:4b\nInteractive view: pulse gemma3:4b --tui\nBenchmark options: pulse MODEL --help"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Command,
}
#[derive(Subcommand)]
enum Command {
    /// List hosted provider profiles without contacting an API.
    Providers,
    /// List models reported by a running backend (GET only).
    Models {
        #[arg(long, value_enum, default_value = "ollama")]
        backend: Backend,
        /// Select a named hosted provider.
        #[arg(long, value_enum, conflicts_with = "backend")]
        provider: Option<Provider>,
        /// Full model-list URL (not the chat endpoint).
        #[arg(long)]
        endpoint: Option<String>,
        #[arg(long)]
        api_key_env: Option<String>,
    },
    /// Check the local runtime and optionally probe a backend's model listing.
    Doctor {
        #[arg(long, value_enum)]
        backend: Option<Backend>,
        #[arg(long, value_enum, conflicts_with = "backend")]
        provider: Option<Provider>,
        #[arg(long)]
        endpoint: Option<String>,
        #[arg(long)]
        api_key_env: Option<String>,
    },
    /// A controlled synthetic inference environment for testing workloads and exploring Pulse without a running model.
    #[command(alias = "demo")]
    Simulate(Simulation),
    /// Run one benchmark, with or without the terminal dashboard.
    Bench {
        #[command(flatten)]
        scenario: ScenarioArgs,
        #[command(flatten)]
        out: Output,
    },
    /// Run sequential scenarios at several concurrency levels, saving one JSON file per level.
    Sweep {
        #[command(flatten)]
        scenario: ScenarioArgs,
        #[arg(long, value_delimiter = ',', num_args = 1)]
        levels: Vec<usize>,
        #[arg(long)]
        dir: PathBuf,
    },
    /// Find a compliant operating point among tested concurrency levels.
    Capacity(capacity_cli::CapacityArgs),
    /// Inspect a saved capacity study in the terminal without rerunning it.
    ViewCapacity { input: PathBuf },
    /// Run a versioned TOML capacity scenario.
    Study {
        #[arg(long)]
        config: PathBuf,
        #[arg(long)]
        dir: PathBuf,
        #[arg(long)]
        tui: bool,
    },
    /// Compare two saved JSON benchmark results.
    Compare {
        before: PathBuf,
        after: PathBuf,
        #[arg(long)]
        fail_on_regression: bool,
        /// Attest measured runs used equivalent backend versions, hardware and configuration.
        #[arg(long)]
        same_environment: bool,
        #[arg(long, default_value_t = 10.0)]
        relative_percent: f64,
        #[arg(long, default_value_t = 5.0)]
        latency_tolerance_ms: f64,
        #[arg(long, default_value_t = 0.1)]
        rate_tolerance: f64,
        #[arg(long, default_value_t = 1.0)]
        error_tolerance_points: f64,
        #[command(flatten)]
        slo: pulse::capacity::Slo,
    },
    /// Inspect evidence integrity without rerunning a run or capacity report.
    Validate {
        input: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Convert a saved JSON result to a portable report.
    Report {
        input: PathBuf,
        #[arg(long, value_enum, default_value = "html")]
        format: Format,
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
}
#[derive(Args, Default)]
struct Output {
    /// Schedule arrivals independently at this rate; omit for closed-loop.
    #[arg(long)]
    arrival_rate: Option<f64>,
    #[arg(long, requires = "arrival_rate")]
    queue: Option<usize>,
    /// Use reproducible Poisson arrivals instead of constant spacing.
    #[arg(long, requires = "arrival_rate")]
    poisson_seed: Option<u64>,
    /// Also save the completed or cancelled run as JSON (does not overwrite).
    #[arg(short, long)]
    output: Option<PathBuf>,
    /// Use the keyboard-driven dashboard.
    #[arg(long)]
    tui: bool,
    /// Optional JSON run to show alongside results in the TUI.
    #[arg(long, requires = "tui")]
    baseline: Option<PathBuf>,
}
#[derive(Args)]
struct Simulation {
    #[command(flatten)]
    out: Output,
    #[arg(long, value_enum, default_value = "openai")]
    backend: Backend,
    #[arg(short = 'n', long, default_value_t = 36)]
    requests: usize,
    #[arg(short = 'c', long, default_value_t = 4)]
    concurrency: usize,
    #[arg(long, default_value_t = 1)]
    warmup: usize,
    #[arg(long, default_value_t = 12)]
    max_tokens: u32,
    #[arg(long, default_value_t = 5000)]
    timeout_ms: u64,
    #[arg(long, default_value_t = 75)]
    first_ms: u64,
    #[arg(long, default_value_t = 28)]
    gap_ms: u64,
    #[arg(long, default_value_t = 4)]
    slots: usize,
    #[arg(long, value_enum, default_value = "normal")]
    behavior: Behavior,
}

#[derive(Parser)]
#[command(
    name = "pulse",
    bin_name = "pulse",
    about = "Run a benchmark (Ollama by default)."
)]
struct QuickBench {
    /// Model identifier reported by your inference server.
    #[arg(value_name = "MODEL", conflicts_with = "model")]
    target: String,
    #[command(flatten)]
    scenario: ScenarioArgs,
    #[command(flatten)]
    out: Output,
}

const START: &str = "Pulse: benchmark streaming LLM inference.\n\n\
  pulse gemma3:4b          Benchmark a model on local Ollama\n\
  pulse gemma3:4b --tui    Open the interactive dashboard\n\
  pulse models            List installed models\n\
  pulse --help            See capacity, comparison, reporting and more";

enum Invocation {
    Start,
    Run(Box<Command>),
    InvalidTarget(&'static str),
}

fn parse(args: Vec<std::ffi::OsString>) -> Result<Invocation, clap::Error> {
    let Some(first) = args.get(1) else {
        return Ok(Invocation::Start);
    };
    let root = Cli::command();
    // Existing subcommands and their aliases always win. Use 'bench --model'
    // for a model whose identifier matches a reserved command.
    let shortcut = first.to_str().is_some_and(|first| {
        !first.starts_with('-') && first != "help" && root.find_subcommand(first).is_none()
    });
    if !shortcut {
        return Cli::try_parse_from(args).map(|cli| Invocation::Run(Box::new(cli.cmd)));
    }
    let matches = QuickBench::command()
        .mut_arg("backend", |arg| arg.default_value("ollama"))
        .mut_arg("model", |arg| arg.hide(true))
        .try_get_matches_from(args)?;
    let quick = QuickBench::from_arg_matches(&matches)?;
    let mut scenario = quick.scenario;
    let model = quick.target;
    let lower = model.to_ascii_lowercase();
    let drive_path = model.as_bytes().get(1) == Some(&b':')
        && model
            .as_bytes()
            .get(2)
            .is_some_and(|b| matches!(b, b'/' | b'\\'));
    let invalid_target = if lower.starts_with("http://") || lower.starts_with("https://") {
        Some("Pass the server URL with --endpoint and use the model ID as the first argument.")
    } else if drive_path
        || model.starts_with('/')
        || model.starts_with("./")
        || model.starts_with("../")
        || model.contains('\\')
        || lower.ends_with(".gguf")
    {
        Some(
            "Pulse does not load model files. Start an inference server with those weights, then pass the model ID it exposes.",
        )
    } else {
        None
    };
    if let Some(message) = invalid_target {
        return Ok(Invocation::InvalidTarget(message));
    }
    scenario.model = Some(model);
    Ok(Invocation::Run(Box::new(Command::Bench {
        scenario,
        out: quick.out,
    })))
}

type AppResult<T> = Result<T, Box<dyn std::error::Error>>;

#[tokio::main]
async fn main() -> ExitCode {
    let _ = tracing_subscriber::fmt()
        .with_writer(io::stderr)
        .with_max_level(tracing::Level::WARN)
        .try_init();
    let cmd = match parse(std::env::args_os().collect()) {
        Ok(Invocation::Run(cmd)) => *cmd,
        Ok(Invocation::Start) => {
            println!("{START}");
            return ExitCode::SUCCESS;
        }
        Ok(Invocation::InvalidTarget(message)) => {
            eprintln!("pulse: {message}");
            return ExitCode::FAILURE;
        }
        Err(error) => error.exit(),
    };
    match execute(cmd).await {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("pulse: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn execute(cmd: Command) -> AppResult<u8> {
    match cmd {
        Command::Providers => {
            use clap::ValueEnum as _;
            println!("PROVIDER\tKEY VARIABLE\tCHAT ENDPOINT");
            for provider in Provider::value_variants() {
                let profile = provider.profile();
                println!("{}\t{}\t{}", provider.id(), profile.key_env, profile.chat);
            }
        }
        Command::Models {
            backend,
            provider,
            endpoint,
            api_key_env,
        } => {
            let (endpoint, auth) = discovery_target(provider, endpoint, api_key_env.as_deref())?;
            let transport = provider.map_or(backend, |_| Backend::Openai);
            discovery::list(transport, endpoint, auth).await?;
        }
        Command::Doctor {
            backend,
            provider,
            endpoint,
            api_key_env,
        } => {
            if backend.is_none()
                && provider.is_none()
                && (endpoint.is_some() || api_key_env.is_some())
            {
                return Err("select --backend or --provider to probe a model-list endpoint".into());
            }
            let (endpoint, auth) = discovery_target(provider, endpoint, api_key_env.as_deref())?;
            doctor(
                provider.map_or(backend, |_| Some(Backend::Openai)),
                endpoint,
                auth,
            )
            .await?;
        }
        Command::Simulate(simulation) => {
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
            return run_one(s, work, None, Some(info), simulation.out).await;
        }
        Command::Bench { scenario, out } => {
            return run_one(
                scenario.scenario(),
                workload(&scenario)?,
                scenario_key(&scenario)?,
                None,
                out,
            )
            .await;
        }
        Command::Sweep {
            scenario,
            levels,
            dir,
        } => {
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
                println!(
                    "\nConcurrency  Latency p95 ms  Successful req/s  Successful output tokens/s"
                );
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
            return Ok(if runs.iter().any(|r| r.failed > 0) {
                2
            } else {
                0
            });
        }
        Command::Capacity(args) => return capacity_cli::execute(args).await,
        Command::ViewCapacity { input } => {
            use std::io::Read as _;
            let mut bytes = Vec::new();
            std::fs::File::open(input)?
                .take(4 * 1024 * 1024 + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() > 4 * 1024 * 1024 {
                return Err("capacity file exceeds 4 MiB".into());
            }
            let mut study: pulse::capacity::Capacity = serde_json::from_slice(&bytes)?;
            if study.schema != 1
                || study.points.len() > 32
                || study.model.chars().any(char::is_control)
                || study.model.len() > 256
            {
                return Err("unsupported or invalid capacity report".into());
            }
            if study.points.iter().any(|p| p.coverage.is_none()) {
                study.recommended = None;
                study.recommendation_note =
                    Some("Legacy summary: validate raw runs to verify load coverage.".into());
            }
            study.recommended =
                pulse::capacity::recommend(&study.points, study.objectives, study.interrupted).0;
            terminal::capacity_view(&study)?;
        }
        Command::Study { config, dir, tui } => return study::execute(&config, dir, tui).await,
        Command::Compare {
            before,
            after,
            fail_on_regression,
            same_environment,
            relative_percent,
            latency_tolerance_ms,
            rate_tolerance,
            error_tolerance_points,
            slo,
        } => {
            let (a, b) = (report::load(&before)?, report::load(&after)?);
            let c = report::compare(&a, &b)?;
            println!(
                "{}  |  A: {:?}/{} c{}  →  B: {:?}/{} c{}",
                report::label(a.provenance),
                a.scenario.backend,
                a.scenario.model,
                a.scenario.concurrency,
                b.scenario.backend,
                b.scenario.model,
                b.scenario.concurrency
            );
            println!("{:<28} {:>12} {:>12} {:>11}", "Metric", "A", "B", "Δ %");
            for (name, a, b) in c.lines {
                println!(
                    "{name:<28} {:>12} {:>12} {:>11}",
                    report::display(a),
                    report::display(b),
                    report::display(report::delta(a, b))
                );
            }
            for note in c.caveats {
                println!("Note: {note}");
            }
            for (name, run) in [("A", &a), ("B", &b)] {
                let v = pulse::validity::validate_run(run);
                println!(
                    "Evidence {name}: measurement {}, adequacy {}.",
                    v.measurement.label(),
                    v.evidence.label()
                );
                if let Some(peak) = pulse::validity::observed_peak(run) {
                    println!(
                        "Load {name}: configured {}, observed client peak {peak}.",
                        run.scenario.concurrency
                    );
                }
                for f in v.findings.iter().filter(|f| {
                    f.status == pulse::validity::Status::Fail
                        || f.id == "closed_loop_target_not_reached"
                }) {
                    println!("Evidence {name} [{}]: {}", f.id, f.evidence);
                }
            }
            let differences = pulse::regression::methodological_differences(&a, &b);
            for note in &differences {
                println!("Method: {note}");
            }
            match (&a.fingerprint, &b.fingerprint) {
                (Some(x), Some(y)) => {
                    println!(
                        "Configuration fingerprints: {} vs {}",
                        x.config_fnv1a64, y.config_fnv1a64
                    );
                    if x.build_commit != y.build_commit {
                        println!("Context: build commits differ.");
                    }
                    if x.execution_mode != y.execution_mode {
                        println!("Context: execution modes differ.");
                    }
                    if x.operator_declared != y.operator_declared {
                        println!(
                            "Context: operator-declared hardware, backend, model or runtime metadata differs."
                        );
                    }
                    println!("Matching fingerprints do not attest equivalent conditions.");
                }
                _ => println!("Context: at least one result has no configuration fingerprint."),
            }
            if fail_on_regression {
                let t = pulse::regression::Thresholds {
                    relative_percent,
                    latency_ms: latency_tolerance_ms,
                    rate: rate_tolerance,
                    error_points: error_tolerance_points,
                };
                if !t.valid() {
                    return Err("tolerances must be finite and nonnegative".into());
                }
                let objectives = if slo == pulse::capacity::Slo::default() {
                    None
                } else {
                    slo.validate()?;
                    Some(slo)
                };
                if !differences.is_empty()
                    || (a.provenance == pulse::engine::Provenance::MeasuredEndpoint
                        && !same_environment)
                {
                    println!(
                        "INCONCLUSIVE: incompatible methodology or measured environment not attested."
                    );
                    return Ok(4);
                }
                let gate = pulse::regression::gate(&a, &b, t, objectives);
                if !gate.breaches.is_empty() {
                    println!("REGRESSION: {}", gate.breaches.join(", "));
                    return Ok(3);
                }
                if !gate.unavailable.is_empty() {
                    println!("INCONCLUSIVE: {}", gate.unavailable.join(", "));
                    return Ok(4);
                }
                println!("PASS: no threshold exceeded.");
            }
        }
        Command::Validate { input, json } => {
            use std::io::Read as _;
            let mut bytes = Vec::new();
            std::fs::File::open(input)?
                .take(64 * 1024 * 1024 + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() > 64 * 1024 * 1024 {
                return Err("result file exceeds 64 MiB".into());
            }
            let value: serde_json::Value = serde_json::from_slice(&bytes)?;
            let validation = if value.get("points").is_some() {
                let report: pulse::capacity::Capacity = serde_json::from_value(value)?;
                if report.schema != 1 || report.points.len() > 32 {
                    return Err("unsupported capacity report".into());
                }
                pulse::validity::validate_capacity(&report)
            } else {
                let run: pulse::engine::Run = serde_json::from_value(value)?;
                pulse::validity::validate_run(&run)
            };
            if json {
                println!("{}", serde_json::to_string_pretty(&validation)?);
            } else {
                println!(
                    "Measurement: {} | Evidence: {} | Recommendation: {}",
                    validation.measurement.label(),
                    validation.evidence.label(),
                    validation.recommendation.label()
                );
                for f in &validation.findings {
                    println!(
                        "{} [{}]: {}. {} {} Next: {}",
                        f.status.label(),
                        f.id,
                        f.evidence,
                        f.explanation,
                        f.consequence,
                        f.corrective_action
                    );
                }
            }
            return Ok(if validation.measurement == pulse::validity::Status::Fail {
                2
            } else {
                0
            });
        }
        Command::Report {
            input,
            format,
            output,
        } => {
            let run = report::load(&input)?;
            if let Some(path) = output {
                report::write_new(&path, &run, format)?;
            } else {
                io::stdout()
                    .lock()
                    .write_all(&report::render(&run, format)?)?;
            }
        }
    }
    Ok(0)
}

fn scenario_key(args: &ScenarioArgs) -> AppResult<Option<String>> {
    connection_key(
        args.provider,
        args.endpoint.as_deref(),
        args.api_key_env.as_deref(),
    )
}

fn discovery_target(
    provider: Option<Provider>,
    endpoint: Option<String>,
    key_env: Option<&str>,
) -> AppResult<(Option<String>, Option<String>)> {
    let fallback = if let (Some(provider), None) = (provider, &endpoint) {
        Some(provider.profile().models.ok_or(
            "this provider has no compatible model listing in Pulse; use its documented model IDs",
        )?)
    } else {
        None
    };
    let auth = connection_key(provider, endpoint.as_deref(), key_env)?;
    Ok((endpoint.or_else(|| fallback.map(str::to_owned)), auth))
}

fn connection_key(
    provider: Option<Provider>,
    endpoint_override: Option<&str>,
    key_env: Option<&str>,
) -> AppResult<Option<String>> {
    let Some(provider) = provider else {
        return key(key_env);
    };
    if let Some(endpoint) = endpoint_override {
        if !reqwest::Url::parse(endpoint).is_ok_and(|url| discovery::loopback(&url)) {
            return Err("a provider profile allows an endpoint override only on loopback; use --backend openai for a remote custom endpoint".into());
        }
        let name =
            key_env.ok_or("a loopback provider override requires an explicit --api-key-env")?;
        if name == provider.profile().key_env {
            return Err(
                "use a dedicated test key variable for a loopback provider override".into(),
            );
        }
        return key(Some(name));
    }
    let name = key_env.unwrap_or(provider.profile().key_env);
    key(Some(name)).map_err(|error| format!("{error} ({name})").into())
}

fn key(name: Option<&str>) -> AppResult<Option<String>> {
    name.map(|n| {
        if n.is_empty() || !n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            return Err("invalid environment variable name".into());
        }
        std::env::var(n).map_err(|_| "requested API key is missing or not UTF-8".into())
    })
    .transpose()
}

fn workload(args: &ScenarioArgs) -> AppResult<Workload> {
    match &args.dataset {
        Some(file) => Ok(Workload::jsonl(file)?),
        None => Ok(Workload::new(vec![
            args.prompt.clone().unwrap_or_else(|| DEFAULT_PROMPT.into()),
        ])?),
    }
}

async fn run_one(
    s: Scenario,
    w: Workload,
    key: Option<String>,
    fixture: Option<FixtureInfo>,
    out: Output,
) -> AppResult<u8> {
    if out.output.as_ref().is_some_and(|p| p.exists()) {
        return Err("output already exists".into());
    }
    let arrivals = out.arrival_rate.map(|r| pulse::arrival::ArrivalConfig {
        requests_per_second: r,
        queue: out.queue.unwrap_or(32),
        poisson_seed: out.poisson_seed,
    });
    let run = if out.tui {
        let baseline = out.baseline.as_deref().map(report::load).transpose()?;
        terminal::run(s, w, key, fixture, baseline, arrivals).await?
    } else {
        let engine = Engine::new(s, w, key.as_deref(), fixture)?.with_arrivals(arrivals)?;
        let stop = CancellationToken::new();
        let _signal = Signal::new(&stop);
        engine.run(stop, watch::channel(Live::default()).0).await?
    };
    println!("{}", report::summary(&run));
    discovery::explain_benchmark_failure(&run);
    if let Some(o) = &run.open_loop {
        println!(
            "Open-loop: {:.2}/s configured • {} offered • {} rejected • {} queued then abandoned",
            o.config.requests_per_second,
            o.offered,
            o.rejected.len(),
            o.abandoned_before_dispatch
        );
    }
    if let Some(path) = out.output {
        report::write_new(&path, &run, Format::Json)?;
        println!("Saved {}", path.display());
    }
    Ok(if run.interrupted {
        130
    } else if run.failed > 0
        || run
            .open_loop
            .as_ref()
            .is_some_and(|p| !p.rejected.is_empty())
    {
        2
    } else {
        0
    })
}

struct Signal(tokio::task::JoinHandle<()>);
impl Signal {
    fn new(stop: &CancellationToken) -> Self {
        let stop = stop.clone();
        Self(tokio::spawn(async move {
            if tokio::signal::ctrl_c().await.is_ok() {
                stop.cancel();
            }
        }))
    }
}
impl Drop for Signal {
    fn drop(&mut self) {
        self.0.abort();
    }
}

async fn doctor(
    backend: Option<Backend>,
    endpoint: Option<String>,
    key: Option<String>,
) -> AppResult<()> {
    use std::io::IsTerminal as _;
    println!(
        "Pulse {} • {} / {}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    println!(
        "Interactive terminal: {}",
        io::stdin().is_terminal() && io::stdout().is_terminal()
    );
    println!("Built-in transports: SSE (OpenAI-compatible), NDJSON (Ollama native)");
    let Some(b) = backend else {
        println!("No backend probed. Try: pulse models");
        return Ok(());
    };
    discovery::probe(b, endpoint, key).await
}
