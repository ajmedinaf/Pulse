use crate::AppResult;
use pulse::{
    adapter::{Adapter, Fault},
    config::{Backend, Scenario},
    engine::{Provenance, Run},
};
use serde::Deserialize;
use std::time::Duration;

const MAX_LIST_BYTES: usize = 2 * 1024 * 1024;

fn backend_name(backend: Backend) -> &'static str {
    match backend {
        Backend::Ollama => "Ollama",
        Backend::Openai => "OpenAI-compatible",
    }
}

pub(crate) fn loopback(url: &reqwest::Url) -> bool {
    url.host_str().is_some_and(|host| {
        host == "localhost"
            || host
                .trim_matches(['[', ']'])
                .parse::<std::net::IpAddr>()
                .is_ok_and(|addr| addr.is_loopback())
    })
}

fn connection_hint(backend: Backend, url: &reqwest::Url) -> &'static str {
    if backend == Backend::Ollama && loopback(url) {
        "Check the port and that Ollama is running (ollama serve). To check installed models, run ollama list."
    } else {
        "Check that the server is running and that the endpoint URL, port and network access are correct."
    }
}

async fn response(
    backend: Backend,
    endpoint: Option<String>,
    key: Option<String>,
) -> AppResult<reqwest::Response> {
    let default = match backend {
        Backend::Ollama => "http://127.0.0.1:11434/api/tags",
        Backend::Openai => "http://127.0.0.1:8080/v1/models",
    };
    let plan = Scenario {
        backend,
        endpoint: endpoint.unwrap_or_else(|| default.into()),
        model: "model-list".into(),
        requests: 1,
        concurrency: 1,
        warmup: 0,
        max_tokens: 1,
        temperature: 0.0,
        seed: None,
        timeout_ms: 4000,
        include_usage: false,
    };
    let url = plan.validate()?;
    // Enforce the same endpoint and credential policy as inference requests.
    let _ = Adapter::new(&plan, key.as_deref())?;
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(4))
        .build()
        .map_err(|_| "could not initialize HTTP client")?;
    let mut request = client.get(url.clone());
    if let Some(key) = key {
        request = request.bearer_auth(key);
    }
    request.send().await.map_err(|_| {
        format!(
            "Unable to reach the {} model-list endpoint at {}. {}",
            backend_name(backend),
            url.origin().ascii_serialization(),
            connection_hint(backend, &url)
        )
        .into()
    })
}

pub async fn probe(
    backend: Backend,
    endpoint: Option<String>,
    key: Option<String>,
) -> AppResult<()> {
    let res = response(backend, endpoint, key).await?;
    println!(
        "Model-list endpoint returned HTTP {} (GET only; inference not tested)",
        res.status().as_u16()
    );
    if !res.status().is_success() {
        return Err("backend model-list probe unsuccessful".into());
    }
    Ok(())
}

#[derive(Deserialize)]
struct OllamaList {
    models: Vec<OllamaModel>,
}
#[derive(Deserialize)]
struct OllamaModel {
    name: String,
    size: Option<u64>,
}
#[derive(Deserialize)]
struct OpenAiList {
    data: Vec<OpenAiModel>,
}
#[derive(Deserialize)]
struct OpenAiModel {
    id: String,
}

pub async fn list(
    backend: Backend,
    endpoint: Option<String>,
    key: Option<String>,
) -> AppResult<()> {
    let mut res = response(backend, endpoint, key).await?;
    if !res.status().is_success() {
        return Err(format!(
            "Model listing returned HTTP {}. Check the model-list URL and credentials.",
            res.status().as_u16()
        )
        .into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = res
        .chunk()
        .await
        .map_err(|_| "could not read model listing")?
    {
        if chunk.len() > MAX_LIST_BYTES - bytes.len() {
            return Err("model listing exceeds 2 MiB".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    let mut models: Vec<(String, Option<u64>)> = match backend {
        Backend::Ollama => serde_json::from_slice::<OllamaList>(&bytes)
            .map(|list| list.models.into_iter().map(|m| (m.name, m.size)).collect()),
        Backend::Openai => serde_json::from_slice::<OpenAiList>(&bytes)
            .map(|list| list.data.into_iter().map(|m| (m.id, None)).collect()),
    }
    .map_err(|_| "Invalid model listing. Check that the URL serves the selected backend's model-list API.")?;
    if models
        .iter()
        .any(|(id, _)| id.trim().is_empty() || id.len() > 256 || id.chars().any(char::is_control))
    {
        return Err("backend returned an invalid model identifier".into());
    }
    models.sort_by(|a, b| a.0.cmp(&b.0));
    println!("Available models ({})", backend_name(backend));
    if models.is_empty() {
        println!("No models reported by the backend.");
    } else if models.iter().any(|(_, size)| size.is_some()) {
        println!("MODEL\tSIZE (bytes)");
        for (id, size) in models {
            println!(
                "{id}\t{}",
                size.map_or_else(|| "not reported".into(), |n| n.to_string())
            );
        }
    } else {
        for (id, _) in models {
            println!("{id}");
        }
    }
    Ok(())
}

pub fn explain_benchmark_failure(run: &Run) {
    if run.provenance != Provenance::MeasuredEndpoint
        || run.interrupted
        || run.succeeded > 0
        || run.failed == 0
    {
        return;
    }
    let backend = run.scenario.backend;
    let Ok(url) = run.scenario.validate() else {
        return;
    };
    let origin = url.origin().ascii_serialization();
    let same_fault = |fault: fn(&Fault) -> bool| {
        run.requests
            .iter()
            .any(|r| r.fault.as_ref().is_some_and(fault))
            && run
                .requests
                .iter()
                .filter_map(|r| r.fault.as_ref())
                .all(fault)
    };
    if same_fault(|f| matches!(f, Fault::Transport)) {
        eprintln!(
            "Could not complete requests to {} at {}. {}",
            backend_name(backend),
            origin,
            connection_hint(backend, &url)
        );
    } else if same_fault(|f| matches!(f, Fault::Timeout)) {
        eprintln!(
            "Requests to {origin} timed out. Check that the server has loaded the model, reduce the load, or increase --timeout-ms."
        );
    } else if same_fault(|f| matches!(f, Fault::Http(404))) {
        if backend == Backend::Ollama && loopback(&url) {
            eprintln!(
                "Ollama at {origin} returned HTTP 404. Check the chat endpoint and run ollama list to check whether the model is installed. If you want to install it, use ollama pull MODEL."
            );
        } else {
            eprintln!(
                "The server at {origin} returned HTTP 404. Check both the chat endpoint and the served model ID."
            );
        }
    } else if same_fault(|f| matches!(f, Fault::Http(401 | 403))) {
        eprintln!(
            "The server at {origin} rejected access. Check credentials and pass the name of the token variable with --api-key-env."
        );
    }
}
