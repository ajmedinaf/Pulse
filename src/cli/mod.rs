//! Command-line surface. Each module owns one group of commands.

mod capacity;
mod common;
mod discovery;
mod evidence;
mod plan;
mod runs;
mod studio;
mod study;
mod terminal;

use clap::{Args, CommandFactory, FromArgMatches, Parser, Subcommand};
use common::*;
use pulse::{
    config::{Backend, ScenarioArgs},
    mock::Behavior,
    providers::Provider,
    report::Format,
};
use std::{io, path::PathBuf, process::ExitCode};
#[derive(Parser)]
#[command(
    name = "pulse",
    bin_name = "pulse",
    version,
    about = "Plan, measure and gate LLM inference: cost, latency and capacity",
    override_usage = "pulse <MODEL> [OPTIONS]\n       pulse <COMMAND> [OPTIONS]",
    after_help = "Start with Ollama: pulse gemma3:4b\nInteractive view: pulse gemma3:4b --tui\nBenchmark options: pulse MODEL --help"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Command,
}
#[derive(Subcommand)]
enum Command {
    /// Estimate cost, latency and hardware for serving an LLM to a company.
    Plan(plan::PlanArgs),
    /// Open the visual capacity planner in your browser (runs locally).
    Studio(studio::StudioArgs),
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
    Capacity(capacity::CapacityArgs),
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

const START: &str = "Pulse: plan and measure LLM inference.\n\n\
  pulse studio            Open the visual capacity planner\n\
  pulse plan              Estimate cost, latency and hardware\n\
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

pub async fn run() -> ExitCode {
    let _ = tracing_subscriber::fmt()
        .with_writer(io::stderr)
        .with_max_level(tracing::Level::WARN)
        .try_init();
    let cmd = match parse(std::env::args_os().collect()) {
        Ok(Invocation::Run(cmd)) => *cmd,
        Ok(Invocation::Start) => {
            if std::io::IsTerminal::is_terminal(&io::stdin()) {
                Command::Studio(studio::StudioArgs::default_launch())
            } else {
                println!("{START}");
                return ExitCode::SUCCESS;
            }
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
        Command::Simulate(simulation) => return runs::simulate(simulation).await,
        Command::Sweep {
            scenario,
            levels,
            dir,
        } => return runs::sweep(scenario, levels, dir).await,
        Command::ViewCapacity { input } => evidence::view_capacity(input)?,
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
            return evidence::compare(evidence::CompareArgs {
                before,
                after,
                fail_on_regression,
                same_environment,
                thresholds: pulse::regression::Thresholds {
                    relative_percent,
                    latency_ms: latency_tolerance_ms,
                    rate: rate_tolerance,
                    error_points: error_tolerance_points,
                },
                slo,
            });
        }
        Command::Validate { input, json } => return evidence::validate(input, json),
        Command::Report {
            input,
            format,
            output,
        } => evidence::report(input, format, output)?,
        Command::Plan(args) => plan::execute(args)?,
        Command::Studio(args) => studio::execute(args).await?,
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
        Command::Capacity(args) => return capacity::execute(args).await,
        Command::Study { config, dir, tui } => return study::execute(&config, dir, tui).await,
    }
    Ok(0)
}
