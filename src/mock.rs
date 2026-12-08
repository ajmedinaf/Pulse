use axum::{
    Router,
    body::{Body, Bytes},
    extract::State,
    http::{Response, StatusCode, header},
    routing::{get, post},
};
use clap::ValueEnum;
use serde_json::{Value, json};
use std::{
    convert::Infallible,
    io,
    net::{Ipv4Addr, SocketAddr},
    time::Duration,
};
use tokio::{net::TcpListener, sync::mpsc, task::JoinHandle};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum Behavior {
    #[default]
    Normal,
    Incomplete,
    HttpError,
    Mixed,
}
#[derive(Clone, Copy, Debug)]
pub struct Fixture {
    pub behavior: Behavior,
    pub first_ms: u64,
    pub gap_ms: u64,
    pub slots: usize,
}
impl Default for Fixture {
    fn default() -> Self {
        Self {
            behavior: Behavior::Normal,
            first_ms: 75,
            gap_ms: 28,
            slots: 4,
        }
    }
}
#[derive(Clone)]
struct MockState {
    fixture: Fixture,
    gate: std::sync::Arc<tokio::sync::Semaphore>,
    seq: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

pub struct Mock {
    pub addr: SocketAddr,
    stop: CancellationToken,
    task: JoinHandle<()>,
}
impl Drop for Mock {
    fn drop(&mut self) {
        self.stop.cancel();
        self.task.abort();
    }
}
impl Mock {
    pub async fn start(fixture: Fixture) -> io::Result<Self> {
        if fixture.slots == 0
            || fixture.slots > 128
            || fixture.first_ms > 300_000
            || fixture.gap_ms > 300_000
        {
            return Err(io::Error::other("invalid fixture limits"));
        }
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let addr = listener.local_addr()?;
        let stop = CancellationToken::new();
        let state = MockState {
            fixture,
            gate: std::sync::Arc::new(tokio::sync::Semaphore::new(fixture.slots)),
            seq: std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        };
        let app = Router::new()
            .route("/health", get(|| async { "pulse synthetic fixture" }))
            .route("/v1/chat/completions", post(sse))
            .route("/api/chat", post(ndjson))
            .with_state(state);
        let token = stop.clone();
        let task = tokio::spawn(async move {
            if let Err(e) = axum::serve(listener, app)
                .with_graceful_shutdown(token.cancelled_owned())
                .await
            {
                tracing::warn!(%e, "fixture listener stopped");
            }
        });
        Ok(Self { addr, stop, task })
    }
}

async fn sse(
    State(state): State<MockState>,
    axum::Json(body): axum::Json<Value>,
) -> Response<Body> {
    stream(state, body, true)
}
async fn ndjson(
    State(state): State<MockState>,
    axum::Json(body): axum::Json<Value>,
) -> Response<Body> {
    stream(state, body, false)
}

fn stream(state: MockState, body: Value, sse: bool) -> Response<Body> {
    let n = state.seq.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let behavior = match (state.fixture.behavior, n % 7) {
        (Behavior::Mixed, 5) => Behavior::HttpError,
        (Behavior::Mixed, 6) => Behavior::Incomplete,
        (Behavior::Mixed, _) => Behavior::Normal,
        (other, _) => other,
    };
    if behavior == Behavior::HttpError {
        return (StatusCode::TOO_MANY_REQUESTS, "synthetic rate limit").into_response();
    }
    let limit = if sse {
        &body["max_tokens"]
    } else {
        &body["options"]["num_predict"]
    };
    let limit = limit.as_u64().unwrap_or(12).clamp(1, 24);
    let include_usage = body["stream_options"]["include_usage"] == true;
    let prompt = body["messages"][0]["content"].as_str().unwrap_or_default();
    let fixture_units = prompt.split_whitespace().count().max(1);
    let emitted = if behavior == Behavior::Incomplete {
        limit.min(3)
    } else {
        limit
    };
    let f = state.fixture;
    let (tx, rx) = mpsc::channel::<Bytes>(2);
    tokio::spawn(async move {
        let slot = tokio::select! {
            _ = tx.closed() => return,
            slot = state.gate.acquire() => slot,
        };
        let Ok(_slot) = slot else { return };
        for i in 0..emitted {
            let pause = if i == 0 { f.first_ms } else { f.gap_ms };
            tokio::select! {
                _ = tx.closed() => return,
                _ = tokio::time::sleep(Duration::from_millis(pause)) => {}
            }
            let content = [" cache", " hops", " bytes", " work", " queue"][i as usize % 5];
            let v = if sse {
                json!({"choices":[{"index":0,"delta":{"content":content},"finish_reason":null}]})
            } else {
                json!({"message":{"content":content},"done":false})
            };
            let line = wire(sse, &v);
            let split = line.len() / 2;
            if tx
                .send(Bytes::copy_from_slice(&line.as_bytes()[..split]))
                .await
                .is_err()
                || tx
                    .send(Bytes::copy_from_slice(&line.as_bytes()[split..]))
                    .await
                    .is_err()
            {
                return;
            }
        }
        if behavior == Behavior::Incomplete {
            return;
        }
        if sse {
            let v = json!({"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]});
            if tx.send(wire(true, &v).into()).await.is_err() {
                return;
            }
            if include_usage {
                let v = json!({"choices":[],"usage":{"prompt_tokens":fixture_units,"completion_tokens":limit}});
                if tx.send(wire(true, &v).into()).await.is_err() {
                    return;
                }
            }
            let _ = tx.send(Bytes::from_static(b"data: [DONE]\n\n")).await;
        } else {
            let v = json!({"message":{"content":""},"done":true,"prompt_eval_count":fixture_units,
                "eval_count":limit,"eval_duration":f.gap_ms * 1_000_000 * (limit - 1)});
            let _ = tx.send(wire(false, &v).into()).await;
        }
    });
    let body = Body::from_stream(tokio_stream(rx));
    (
        [(
            header::CONTENT_TYPE,
            if sse {
                "text/event-stream"
            } else {
                "application/x-ndjson"
            },
        )],
        body,
    )
        .into_response()
}
fn tokio_stream(
    rx: mpsc::Receiver<Bytes>,
) -> impl futures_core::Stream<Item = Result<Bytes, Infallible>> {
    futures_util::stream::unfold(
        rx,
        |mut rx| async move { rx.recv().await.map(|b| (Ok(b), rx)) },
    )
}
fn wire(sse: bool, v: &Value) -> String {
    if sse {
        format!("data: {v}\n\n")
    } else {
        format!("{v}\n")
    }
}
use axum::response::IntoResponse;
