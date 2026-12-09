use crate::providers::Provider;
use clap::{Args, ValueEnum};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const MAX_REQUESTS: usize = 100_000;
pub const MAX_CONCURRENCY: usize = 128;
pub const MAX_PROMPT_BYTES: usize = 65_536;
pub const DEFAULT_PROMPT: &str = "Explain how caching changes latency in a distributed system.";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum Backend {
    #[default]
    Openai,
    Ollama,
}

impl Backend {
    pub fn path(self) -> &'static str {
        match self {
            Self::Openai => "/v1/chat/completions",
            Self::Ollama => "/api/chat",
        }
    }
}

#[derive(Clone, Debug, Args)]
pub struct ScenarioArgs {
    #[arg(long, value_enum, default_value = "openai")]
    pub backend: Backend,
    /// Hosted Chat Completions preset. May incur API charges.
    #[arg(long, value_enum, conflicts_with = "backend")]
    pub provider: Option<Provider>,
    /// Full chat endpoint URL. Defaults to localhost, based on the backend.
    #[arg(long)]
    pub endpoint: Option<String>,
    #[arg(long)]
    pub model: Option<String>,
    #[arg(long, conflicts_with = "dataset")]
    pub prompt: Option<String>,
    /// JSONL of objects containing a string "prompt", replayed in file order.
    #[arg(long)]
    pub dataset: Option<PathBuf>,
    #[arg(short = 'n', long, default_value_t = 20)]
    pub requests: usize,
    #[arg(short = 'c', long, default_value_t = 4)]
    pub concurrency: usize,
    #[arg(long, default_value_t = 2)]
    pub warmup: usize,
    #[arg(long, default_value_t = 64)]
    pub max_tokens: u32,
    #[arg(long, default_value_t = 0.0)]
    pub temperature: f32,
    #[arg(long)]
    pub seed: Option<u64>,
    #[arg(long, default_value_t = 60_000)]
    pub timeout_ms: u64,
    /// Name of the environment variable containing a bearer token.
    #[arg(long)]
    pub api_key_env: Option<String>,
    /// Request a final usage event (off by default for hosted profiles).
    #[arg(long, action = clap::ArgAction::Set)]
    pub include_usage: Option<bool>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    pub backend: Backend,
    pub endpoint: String,
    pub model: String,
    pub requests: usize,
    pub concurrency: usize,
    pub warmup: usize,
    pub max_tokens: u32,
    pub temperature: f32,
    pub seed: Option<u64>,
    pub timeout_ms: u64,
    pub include_usage: bool,
}

impl ScenarioArgs {
    pub fn scenario(&self) -> Scenario {
        let backend = self.provider.map_or(self.backend, |_| Backend::Openai);
        let endpoint = self.endpoint.clone().unwrap_or_else(|| {
            if let Some(provider) = self.provider {
                return provider.profile().chat.into();
            }
            let port = if backend == Backend::Openai {
                8080
            } else {
                11434
            };
            format!("http://127.0.0.1:{port}{}", backend.path())
        });
        Scenario {
            backend,
            endpoint,
            model: self.model.clone().unwrap_or_default(),
            requests: self.requests,
            concurrency: self.concurrency,
            warmup: self.warmup,
            max_tokens: self.max_tokens,
            temperature: self.temperature,
            seed: self.seed,
            timeout_ms: self.timeout_ms,
            include_usage: self.include_usage.unwrap_or(self.provider.is_none()),
        }
    }
}

impl Scenario {
    pub fn validate(&self) -> Result<Url, &'static str> {
        if self.model.trim().is_empty()
            || self.model.chars().any(char::is_control)
            || self.model.len() > 256
        {
            return Err("model must contain 1–256 bytes and no control characters");
        }
        if !(1..=MAX_REQUESTS).contains(&self.requests) || self.warmup > 1000 {
            return Err("requests must be 1–100000; warmup must be 0–1000");
        }
        if !(1..=MAX_CONCURRENCY).contains(&self.concurrency) {
            return Err("concurrency must be 1–128");
        }
        if !(1..=32768).contains(&self.max_tokens) || !(0.0..=2.0).contains(&self.temperature) {
            return Err("max-tokens must be 1–32768; temperature must be 0–2");
        }
        if !(1..=300_000).contains(&self.timeout_ms) {
            return Err("timeout-ms must be 1–300000");
        }
        let url = Url::parse(&self.endpoint).map_err(|_| "invalid endpoint URL")?;
        if !matches!(url.scheme(), "http" | "https")
            || !url.has_host()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
            || url.query().is_some()
            || self.endpoint.chars().any(char::is_control)
            || self.endpoint.len() > 2048
        {
            return Err("endpoint must be HTTP(S), without userinfo, query or fragment");
        }
        Ok(url)
    }
}
