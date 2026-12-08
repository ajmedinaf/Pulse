use axum::{Router, extract::State, routing::post};
use std::{
    path::Path,
    process::{Command, Output},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

fn pulse(dir: &Path, args: &[&str], expected: i32) -> Output {
    let output = Command::new(env!("CARGO_BIN_EXE_pulse"))
        .current_dir(dir)
        .env_remove("HTTP_PROXY")
        .env_remove("HTTPS_PROXY")
        .env_remove("ALL_PROXY")
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(expected),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn real_cli_gate_distinguishes_pass_regression_incompatible() {
    // All candidates share one loopback endpoint. Only the server delay changes for regression.
    let delay = Arc::new(AtomicU64::new(15));
    let app = Router::new().route("/v1/chat/completions", post(
        |State(delay): State<Arc<AtomicU64>>| async move {
            tokio::time::sleep(Duration::from_millis(delay.load(Ordering::Relaxed))).await;
            ([("content-type", "text/event-stream")], concat!(
                "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"fixture\"},\"finish_reason\":null}]}\n\n",
                "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
                "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":1,\"completion_tokens\":1}}\n\n",
                "data: [DONE]\n\n"))
        })).with_state(delay.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!(
        "http://{}/v1/chat/completions",
        listener.local_addr().unwrap()
    );
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let tmp = tempfile::tempdir().unwrap();
    tokio::task::spawn_blocking(move || {
        let custom = std::env::var_os("PULSE_GATE_EVIDENCE").map(std::path::PathBuf::from);
        let dir = custom.as_deref().unwrap_or(tmp.path());
        std::fs::create_dir_all(dir).unwrap();
        for (name, count, wait) in [
            ("baseline", "8", 15),
            ("equivalent", "8", 15),
            ("degraded", "8", 350),
            ("incompatible", "10", 15),
        ] {
            delay.store(wait, Ordering::Relaxed);
            pulse(
                dir,
                &[
                    "bench",
                    "--endpoint",
                    &endpoint,
                    "--model",
                    "regression-fixture",
                    "-c",
                    "2",
                    "-n",
                    count,
                    "--warmup",
                    "1",
                    "--max-tokens",
                    "1",
                    "--timeout-ms",
                    "5000",
                    "--output",
                    &format!("{name}.json"),
                ],
                0,
            );
        }
        for (name, status, marker) in [
            ("equivalent", 0, "PASS"),
            ("degraded", 3, "REGRESSION"),
            ("incompatible", 4, "INCONCLUSIVE"),
        ] {
            let result = pulse(
                dir,
                &[
                    "compare",
                    "baseline.json",
                    &format!("{name}.json"),
                    "--fail-on-regression",
                    "--same-environment",
                    "--relative-percent",
                    "80",
                    "--latency-tolerance-ms",
                    "150",
                    "--rate-tolerance",
                    "2000",
                    "--max-end-to-end-ms",
                    "250",
                ],
                status,
            );
            assert!(String::from_utf8_lossy(&result.stdout).contains(marker));
            if custom.is_some() {
                std::fs::write(dir.join(format!("{name}-gate.txt")), &result.stdout).unwrap();
            }
        }
        pulse(
            dir,
            &[
                "report",
                "degraded.json",
                "--format",
                "html",
                "--output",
                "degraded.html",
            ],
            0,
        );
    })
    .await
    .unwrap();
    server.abort();
}
