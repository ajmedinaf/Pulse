//! Credentials, workloads, cancellation and the single-run path.

use super::{Output, discovery, terminal};
use pulse::{
    config::{Backend, DEFAULT_PROMPT, Scenario, ScenarioArgs},
    engine::{Engine, FixtureInfo, Live},
    providers::Provider,
    report::{self, Format},
    workload::Workload,
};
use std::io;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

pub(super) type AppResult<T> = Result<T, Box<dyn std::error::Error>>;

pub(super) fn scenario_key(args: &ScenarioArgs) -> AppResult<Option<String>> {
    connection_key(
        args.provider,
        args.endpoint.as_deref(),
        args.api_key_env.as_deref(),
    )
}

pub(super) fn discovery_target(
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

pub(super) fn connection_key(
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

pub(super) fn key(name: Option<&str>) -> AppResult<Option<String>> {
    name.map(|n| {
        if n.is_empty() || !n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            return Err("invalid environment variable name".into());
        }
        std::env::var(n).map_err(|_| "requested API key is missing or not UTF-8".into())
    })
    .transpose()
}

pub(super) fn workload(args: &ScenarioArgs) -> AppResult<Workload> {
    match &args.dataset {
        Some(file) => Ok(Workload::jsonl(file)?),
        None => Ok(Workload::new(vec![
            args.prompt.clone().unwrap_or_else(|| DEFAULT_PROMPT.into()),
        ])?),
    }
}

pub(super) async fn run_one(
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

pub(super) struct Signal(tokio::task::JoinHandle<()>);
impl Signal {
    pub(super) fn new(stop: &CancellationToken) -> Self {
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

pub(super) async fn doctor(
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
