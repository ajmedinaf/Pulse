//! `pulse studio`: a loopback-only web page over the planner.
//! The browser draws nothing: numbers and charts come from the library.

use super::common::AppResult;
use axum::{
    Json, Router,
    extract::{Query, Request},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use clap::Args;
use pulse::planner::{self, Inputs, catalog, chart, export, presets};
use serde::Deserialize;
use serde_json::json;
use std::net::{Ipv4Addr, SocketAddr};
use tokio::net::TcpListener;

const PAGE: &str = include_str!("../../studio/index.html");
const STYLE: &str = include_str!("../../studio/studio.css");
const SCRIPT: &str = include_str!("../../studio/studio.js");
const FONT: &[u8] = include_bytes!("../../studio/fonts/plus-jakarta-sans-latin-wght-normal.woff2");
const CSP: &str = "default-src 'self'; img-src 'self' data:; frame-ancestors 'none'";

#[derive(Args)]
pub(super) struct StudioArgs {
    /// Port on 127.0.0.1; 0 picks a free one.
    #[arg(long, default_value_t = 4717)]
    port: u16,
    /// Do not open the browser automatically.
    #[arg(long)]
    no_open: bool,
}

impl StudioArgs {
    pub(super) fn default_launch() -> Self {
        Self {
            port: 4717,
            no_open: false,
        }
    }
}

/// Rejects other host names so a remote page cannot reach the studio by DNS rebinding.
async fn guard(request: Request, next: Next) -> Response {
    let local = request
        .headers()
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .map(|h| h.rsplit_once(':').map_or(h, |(name, _)| name))
        .is_some_and(|name| matches!(name, "127.0.0.1" | "localhost"));
    if !local {
        return (StatusCode::FORBIDDEN, "local requests only").into_response();
    }
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_SECURITY_POLICY, CSP.parse().unwrap());
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, "nosniff".parse().unwrap());
    headers.insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    response
}

fn asset(kind: &'static str, body: &'static str) -> impl IntoResponse {
    ([(header::CONTENT_TYPE, kind)], body)
}

async fn meta() -> Json<serde_json::Value> {
    Json(json!({
        "presets": presets::presets(),
        "defaults": Inputs::default(),
        "gpus": catalog::GPUS,
        "api_tiers": catalog::API_TIERS,
    }))
}

fn bad_request(message: String) -> Response {
    (StatusCode::BAD_REQUEST, Json(json!({ "error": message }))).into_response()
}

/// The two options side by side, already formatted: the page only places them.
/// Text alternative to the charts: the same points, already formatted.
fn scale_table(plan: &planner::Plan) -> Vec<[String; 6]> {
    let na = || "n/a".to_owned();
    plan.scale
        .iter()
        .map(|s| {
            [
                planner::chart::count(s.users),
                export::money(s.api_usd),
                s.own_usd.map_or_else(na, export::money),
                format!("{:.1}", s.api_concurrent),
                s.own_concurrent.map_or_else(na, |v| format!("{v:.1}")),
                s.gpus.map_or_else(na, |g| g.to_string()),
            ]
        })
        .collect()
}

fn verdict(plan: &planner::Plan) -> serde_json::Value {
    let i = &plan.inputs;
    let money = export::money;
    let months = i.horizon_months;
    let own = plan.on_prem.as_ref();
    let api_blocked = if i.data_must_stay {
        Some("Ruled out: data must stay in house")
    } else if !plan.api.meets_objectives {
        Some("Misses the speed objective")
    } else {
        None
    };
    let own_blocked = match own {
        Some(o) if o.meets_objectives => None,
        _ => Some("Cannot meet the objectives"),
    };
    let delta = match plan.horizon_own_usd {
        Some(total) if api_blocked.is_none() && own_blocked.is_none() => {
            let (name, gap) = if total < plan.horizon_api_usd {
                ("Own GPUs cost", plan.horizon_api_usd - total)
            } else {
                ("The API costs", total - plan.horizon_api_usd)
            };
            Some(format!("{name} {} less over {months} months", money(gap)))
        }
        _ => None,
    };
    let row = |label: &str, value: String| json!([label, value]);
    json!({
        "delta": delta,
        "months": months,
        "options": [
            {
                "key": "api",
                "name": "Hosted API",
                "tag": "Pay per use",
                "blocked": api_blocked,
                "total": money(plan.horizon_api_usd),
                "rows": [
                    row("Per month today", money(plan.api.monthly_usd)),
                    row("Upfront", money(0.0)),
                    row("First word (p95)", format!("{:.1}s", plan.api.ttft_p95_s)),
                    row("Runs on", plan.api.tier.label.into()),
                ],
            },
            {
                "key": "on_prem",
                "name": "Own GPUs",
                "tag": "On-premise",
                "blocked": own_blocked,
                "total": plan.horizon_own_usd.map_or_else(|| "n/a".into(), money),
                "rows": [
                    row("Per month today", own.map_or_else(|| "n/a".into(), |o| money(o.cost.total_usd))),
                    row("Upfront", own.map_or_else(|| "n/a".into(), |o| money(o.cost.capex_usd))),
                    row("First word (p95)", own.map_or_else(|| "n/a".into(), |o| format!("{:.1}s", o.ttft_p95_s))),
                    row("Runs on", own.map_or_else(|| "n/a".into(), |o| format!("{} x {}", o.gpus, o.gpu.label))),
                ],
            },
        ],
    })
}

async fn calculate(Json(inputs): Json<Inputs>) -> Response {
    match planner::plan(&inputs) {
        Ok(plan) => Json(json!({
            "verdict": verdict(&plan),
            "scale": scale_table(&plan),
            "comparison": export::comparison(&plan),
            "workings": export::workings(&plan),
            "command": export::command_line(&plan.inputs),
            "charts": chart::charts(&plan),
            "plan": plan,
        }))
        .into_response(),
        Err(error) => bad_request(error),
    }
}

#[derive(Deserialize)]
struct ExportQuery {
    format: String,
}

async fn download(Query(query): Query<ExportQuery>, Json(inputs): Json<Inputs>) -> Response {
    let plan = match planner::plan(&inputs) {
        Ok(plan) => plan,
        Err(error) => return bad_request(error),
    };
    let (kind, name, body) = match query.format.as_str() {
        "json" => (
            "application/json",
            "llm-plan.json",
            serde_json::to_string_pretty(&plan).unwrap_or_default(),
        ),
        "markdown" => ("text/markdown", "llm-plan.md", export::markdown(&plan)),
        "html" => ("text/html", "llm-plan.html", export::html(&plan)),
        _ => return bad_request("format must be json, markdown or html".into()),
    };
    (
        [
            (header::CONTENT_TYPE, kind.to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            ),
        ],
        body,
    )
        .into_response()
}

fn app() -> Router {
    Router::new()
        .route(
            "/",
            get(|| async { asset("text/html; charset=utf-8", PAGE) }),
        )
        .route(
            "/studio.css",
            get(|| async { asset("text/css; charset=utf-8", STYLE) }),
        )
        .route(
            "/font.woff2",
            get(|| async { ([(header::CONTENT_TYPE, "font/woff2")], FONT) }),
        )
        .route(
            "/studio.js",
            get(|| async { asset("text/javascript; charset=utf-8", SCRIPT) }),
        )
        .route("/api/meta", get(meta))
        .route("/api/plan", post(calculate))
        .route("/api/export", post(download))
        .layer(middleware::from_fn(guard))
}

fn open_browser(url: &str) {
    let (program, args): (&str, &[&str]) = if cfg!(target_os = "windows") {
        ("cmd", &["/C", "start", ""])
    } else if cfg!(target_os = "macos") {
        ("open", &[])
    } else {
        ("xdg-open", &[])
    };
    // Failing to launch a browser is not an error: the URL is already printed.
    let _ = std::process::Command::new(program)
        .args(args)
        .arg(url)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

async fn bind(port: u16) -> std::io::Result<TcpListener> {
    match TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await {
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await
        }
        other => other,
    }
}

pub(super) async fn execute(args: StudioArgs) -> AppResult<()> {
    let listener = bind(args.port).await?;
    let address: SocketAddr = listener.local_addr()?;
    let url = format!("http://{address}/");
    println!("Pulse Studio: {url}\nPress Ctrl+C to stop.");
    if !args.no_open {
        open_browser(&url);
    }
    axum::serve(listener, app())
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
