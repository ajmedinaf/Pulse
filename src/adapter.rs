use crate::{
    config::{Backend, Scenario},
    protocol::Framer,
};
use hdrhistogram::Histogram;
use reqwest::{
    Client, Url,
    header::{AUTHORIZATION, HeaderValue},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use thiserror::Error;
use tokio_util::sync::CancellationToken;

const RESPONSE_BYTES: usize = 8 * 1024 * 1024;
const FRAME_BYTES: usize = 256 * 1024;

#[derive(Clone, Debug, Error, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Fault {
    #[error("request timed out")]
    Timeout,
    #[error("request cancelled")]
    Cancelled,
    #[error("transport failed")]
    Transport,
    #[error("HTTP {0}")]
    Http(u16),
    #[error("malformed stream event")]
    Malformed,
    #[error("stream ended before its terminal marker")]
    Incomplete,
    #[error("stream exceeded a resource limit")]
    Limit,
    #[error("server returned a stream error")]
    Server,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Sample {
    pub id: usize,
    pub prompt_bytes: usize,
    pub elapsed_ms: f64,
    pub first_content_ms: Option<f64>,
    pub content_events: u64,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub server_decode_ns: Option<u64>,
    pub fault: Option<Fault>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timing: Option<crate::arrival::Timing>,
}
pub struct Observation {
    pub sample: Sample,
    pub gaps_us: Histogram<u64>,
}

pub struct Adapter {
    client: Client,
    url: Url,
    auth: Option<HeaderValue>,
}
impl Adapter {
    pub fn new(scenario: &Scenario, key: Option<&str>) -> Result<Self, &'static str> {
        let url = scenario.validate()?;
        let auth = key
            .map(|key| {
                let local = url.host_str().is_some_and(|h| {
                    h == "localhost"
                        || h.trim_matches(['[', ']'])
                            .parse::<std::net::IpAddr>()
                            .is_ok_and(|a| a.is_loopback())
                });
                if url.scheme() != "https" && !local {
                    return Err("bearer auth requires HTTPS or loopback");
                }
                if key.is_empty()
                    || key.len() > 4096
                    || key.bytes().any(|b| b.is_ascii_whitespace())
                {
                    return Err("invalid bearer token");
                }
                let mut value = HeaderValue::from_str(&format!("Bearer {key}"))
                    .map_err(|_| "invalid bearer token")?;
                value.set_sensitive(true);
                Ok(value)
            })
            .transpose()?;
        let client = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .pool_max_idle_per_host(scenario.concurrency)
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|_| "cannot initialize HTTP client")?;
        Ok(Self { client, url, auth })
    }

    pub async fn request(
        &self,
        scenario: &Scenario,
        id: usize,
        prompt: &str,
        stop: &CancellationToken,
    ) -> Observation {
        let started = Instant::now();
        let mut sample = Sample {
            id,
            prompt_bytes: prompt.len(),
            elapsed_ms: 0.0,
            first_content_ms: None,
            content_events: 0,
            input_tokens: None,
            output_tokens: None,
            server_decode_ns: None,
            fault: None,
            timing: None,
        };
        let mut gaps = gap_histogram();
        let result = tokio::select! {
            biased;
            () = stop.cancelled() => Err(Fault::Cancelled),
            r = tokio::time::timeout(Duration::from_millis(scenario.timeout_ms),
                self.stream(scenario, prompt, started, &mut sample, &mut gaps))
                => r.unwrap_or(Err(Fault::Timeout)),
        };
        sample.elapsed_ms = millis(started.elapsed());
        sample.fault = result.err();
        if sample.fault.is_some() {
            sample.input_tokens = None;
            sample.output_tokens = None;
            sample.server_decode_ns = None;
        }
        Observation {
            sample,
            gaps_us: gaps,
        }
    }

    async fn stream(
        &self,
        scenario: &Scenario,
        prompt: &str,
        started: Instant,
        sample: &mut Sample,
        gaps: &mut Histogram<u64>,
    ) -> Result<(), Fault> {
        let sse = scenario.backend == Backend::Openai;
        let mut data = json!({
            "model": scenario.model, "stream": true, "messages":[{"role":"user","content":prompt}]
        });
        if sse {
            data["max_tokens"] = json!(scenario.max_tokens);
            data["temperature"] = json!(scenario.temperature);
            if scenario.include_usage {
                data["stream_options"] = json!({"include_usage":true});
            }
            if let Some(seed) = scenario.seed {
                data["seed"] = json!(seed);
            }
        } else {
            data["options"] =
                json!({"num_predict":scenario.max_tokens,"temperature":scenario.temperature});
            if let Some(seed) = scenario.seed {
                data["options"]["seed"] = json!(seed);
            }
        }
        let mut req = self.client.post(self.url.clone()).json(&data);
        if let Some(auth) = &self.auth {
            req = req.header(AUTHORIZATION, auth.clone());
        }
        let mut res = req.send().await.map_err(transport)?;
        if !res.status().is_success() {
            return Err(Fault::Http(res.status().as_u16()));
        }
        let mut total = 0usize;
        let mut framer = Framer::new(sse, FRAME_BYTES);
        let mut state = EventState {
            error: None,
            done: false,
            last: None,
        };
        loop {
            let next = res.chunk().await.map_err(transport)?;
            let arrived = Instant::now();
            let handle = |event: &[u8]| state.consume(event, sse, started, arrived, sample, gaps);
            match next {
                Some(ref chunk) => {
                    total = total.saturating_add(chunk.len());
                    if total > RESPONSE_BYTES {
                        return Err(Fault::Limit);
                    }
                    framer.push(chunk, handle).map_err(|_| Fault::Limit)?;
                }
                None => framer.finish(handle).map_err(|_| Fault::Limit)?,
            }
            if let Some(error) = state.error {
                return Err(error);
            }
            if state.done {
                return Ok(());
            }
            if next.is_none() {
                return Err(Fault::Incomplete);
            }
        }
    }
}

struct EventState {
    error: Option<Fault>,
    done: bool,
    last: Option<Instant>,
}
impl EventState {
    fn consume(
        &mut self,
        event: &[u8],
        sse: bool,
        started: Instant,
        arrived: Instant,
        sample: &mut Sample,
        gaps: &mut Histogram<u64>,
    ) {
        if self.done || self.error.is_some() || event.iter().all(u8::is_ascii_whitespace) {
            return;
        }
        if sse && event == b"[DONE]" {
            self.done = true;
            return;
        }
        let Ok(value) = serde_json::from_slice::<Value>(event) else {
            self.error = Some(Fault::Malformed);
            return;
        };
        if !value.is_object() {
            self.error = Some(Fault::Malformed);
            return;
        }
        if !value["error"].is_null() {
            self.error = Some(Fault::Server);
            return;
        }
        let content = if sse {
            if !value["choices"].is_array() {
                self.error = Some(Fault::Malformed);
                return;
            }
            if let Some(usage) = value.get("usage").filter(|v| v.is_object()) {
                sample.input_tokens = usage["prompt_tokens"]
                    .as_u64()
                    .filter(|n| *n <= u32::MAX.into());
                sample.output_tokens = usage["completion_tokens"]
                    .as_u64()
                    .filter(|n| *n <= u32::MAX.into());
            }
            value["choices"][0]["delta"]["content"].as_str()
        } else {
            let Some(done) = value["done"].as_bool() else {
                self.error = Some(Fault::Malformed);
                return;
            };
            if done {
                sample.input_tokens = value["prompt_eval_count"]
                    .as_u64()
                    .filter(|n| *n <= u32::MAX.into());
                sample.output_tokens = value["eval_count"]
                    .as_u64()
                    .filter(|n| *n <= u32::MAX.into());
                sample.server_decode_ns = value["eval_duration"].as_u64().filter(|n| *n > 0);
                self.done = true;
            }
            value["message"]["content"].as_str()
        };
        if content.is_some_and(|s| !s.is_empty()) {
            sample.content_events += 1;
            if let Some(last) = self.last {
                let us = arrived.duration_since(last).as_micros().min(300_000_000) as u64;
                let _ = gaps.record(us);
            } else {
                sample.first_content_ms = Some(millis(arrived.duration_since(started)));
            }
            self.last = Some(arrived);
        }
    }
}

pub fn gap_histogram() -> Histogram<u64> {
    // Constructor bounds and precision are compile-time constants.
    Histogram::new_with_bounds(1, 300_000_000, 2).expect("fixed histogram bounds")
}
pub fn millis(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}
fn transport(error: reqwest::Error) -> Fault {
    if error.is_timeout() {
        Fault::Timeout
    } else {
        Fault::Transport
    }
}
