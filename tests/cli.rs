use std::{
    path::Path,
    process::{Command, Output},
};

fn pulse(args: &[&str], dir: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pulse"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

#[test]
fn cli_demonstrates_exports_comparison_and_failure_codes() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let good = |args: &[&str]| {
        let out = pulse(args, dir);
        assert!(
            out.status.success(),
            "{:?}: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    assert!(good(&["doctor"]).contains("Interactive terminal:"));
    for (backend, file) in [("openai", "a.json"), ("ollama", "b.json")] {
        assert!(
            good(&[
                "demo",
                "--backend",
                backend,
                "--requests",
                "3",
                "--concurrency",
                "2",
                "--warmup",
                "0",
                "--max-tokens",
                "2",
                "--first-ms",
                "1",
                "--gap-ms",
                "1",
                "--output",
                file
            ])
            .contains("SYNTHETIC FIXTURE")
        );
    }
    assert!(good(&["compare", "a.json", "b.json"]).contains("no statistical significance"));
    for format in ["json", "csv", "markdown", "html"] {
        let output = good(&["report", "b.json", "--format", format]);
        assert!(output.to_lowercase().contains("synthetic"), "{format}");
    }
    let failure = pulse(
        &[
            "demo",
            "--behavior",
            "http-error",
            "--requests",
            "1",
            "--warmup",
            "0",
            "--output",
            "failed.json",
        ],
        dir,
    );
    assert_eq!(failure.status.code(), Some(2));
    assert!(dir.join("failed.json").is_file());
    assert_eq!(
        pulse(&["demo", "--concurrency", "0"], dir).status.code(),
        Some(1)
    );
    assert_eq!(
        pulse(
            &[
                "bench",
                "--model",
                "remote",
                "--endpoint",
                "http://example.test/x",
                "--api-key-env",
                "PULSE_DELIBERATELY_UNSET"
            ],
            dir
        )
        .status
        .code(),
        Some(1)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn quickstart_and_explicit_entry_points_share_scenario_and_workload() {
    let mock = pulse::mock::Mock::start(pulse::mock::Fixture {
        behavior: pulse::mock::Behavior::Normal,
        first_ms: 1,
        gap_ms: 1,
        slots: 2,
    })
    .await
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let endpoint = format!("http://{}/api/chat", mock.addr);
    let common = [
        "--endpoint",
        &endpoint,
        "-n",
        "3",
        "-c",
        "2",
        "--warmup",
        "0",
        "--max-tokens",
        "2",
    ];
    let mut quick = vec!["gemma3:4b", "--output", "quick.json"];
    let mut explicit = vec![
        "bench",
        "--backend",
        "ollama",
        "--model",
        "gemma3:4b",
        "--output",
        "explicit.json",
    ];
    quick.extend(common);
    explicit.extend(common);
    for args in [quick, explicit] {
        let out = pulse(&args, dir.path());
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let read = |name| {
        serde_json::from_slice::<serde_json::Value>(&std::fs::read(dir.path().join(name)).unwrap())
            .unwrap()
    };
    assert_eq!(
        read("quick.json")["scenario"],
        read("explicit.json")["scenario"]
    );
    for field in ["succeeded", "workload"] {
        assert_eq!(read("quick.json")[field], read("explicit.json")[field]);
    }
    assert_eq!(read("quick.json")["succeeded"], 3);
}

#[test]
fn first_run_is_non_destructive_and_rejects_ambiguous_input() {
    let dir = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| pulse(args, dir.path());
    let bare = run(&[]);
    assert!(bare.status.success());
    assert!(String::from_utf8_lossy(&bare.stdout).contains("pulse gemma3:4b"));
    let help = run(&["--help"]);
    let help = String::from_utf8_lossy(&help.stdout);
    assert!(help.contains("simulate") && !help.contains("demo"));
    let duplicate = run(&["gemma3:4b", "--model", "other"]);
    assert_eq!(duplicate.status.code(), Some(2));
    let path = run(&[r"D:\Models\model.gguf"]);
    assert_eq!(path.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&path.stderr).contains("inference server"));
    for command in ["simulate", "demo"] {
        let out = run(&[
            command,
            "-n",
            "1",
            "--warmup",
            "0",
            "--first-ms",
            "1",
            "--max-tokens",
            "1",
        ]);
        assert!(out.status.success());
        assert!(String::from_utf8_lossy(&out.stdout).contains("SYNTHETIC FIXTURE"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn listing_and_connection_errors_are_actionable() {
    use axum::{
        Json, Router,
        http::StatusCode,
        routing::{get, post},
    };
    use serde_json::json;
    let server = Router::new()
        .route(
            "/api/tags",
            get(|| async { Json(json!({"models":[{"name":"gemma3:4b","size":3333}]})) }),
        )
        .route(
            "/v1/models",
            get(|| async { Json(json!({"data":[{"id":"local/example","size":999}]})) }),
        )
        .route("/api/chat", post(|| async { StatusCode::NOT_FOUND }));
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = socket.local_addr().unwrap();
    let task = tokio::spawn(async move { axum::serve(socket, server).await.unwrap() });
    let dir = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| pulse(args, dir.path());
    let ollama = run(&["models", "--endpoint", &format!("http://{addr}/api/tags")]);
    assert!(ollama.status.success());
    assert!(String::from_utf8_lossy(&ollama.stdout).contains("gemma3:4b\t3333"));
    let openai = run(&[
        "models",
        "--backend",
        "openai",
        "--endpoint",
        &format!("http://{addr}/v1/models"),
    ]);
    assert!(openai.status.success());
    let listing = String::from_utf8_lossy(&openai.stdout);
    assert!(
        listing.contains("local/example") && !listing.contains("999") && !listing.contains("SIZE")
    );
    let chat = format!("http://{addr}/api/chat");
    let missing = run(&[
        "not-installed",
        "--endpoint",
        &chat,
        "-n",
        "1",
        "--warmup",
        "0",
    ]);
    assert_eq!(missing.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&missing.stderr).contains("ollama list"));
    task.abort();
    let _ = task.await;
    let stopped = run(&["gemma3:4b", "--endpoint", &chat, "-n", "1", "--warmup", "0"]);
    assert_eq!(stopped.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&stopped.stderr).contains("ollama serve"));
}

#[tokio::test(flavor = "multi_thread")]
async fn explicit_backend_and_reserved_identifiers_remain_supported() {
    let mock = pulse::mock::Mock::start(pulse::mock::Fixture {
        first_ms: 1,
        gap_ms: 1,
        ..Default::default()
    })
    .await
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let endpoint = format!("http://{}/v1/chat/completions", mock.addr);
    for args in [
        vec!["org/model", "--backend", "openai", "--output", "short.json"],
        vec!["bench", "--model", "models", "--output", "long.json"],
    ] {
        let options = [
            "--endpoint",
            &endpoint,
            "-n",
            "1",
            "--warmup",
            "0",
            "--max-tokens",
            "1",
        ];
        let args = args.into_iter().chain(options).collect::<Vec<_>>();
        let output = pulse(&args, dir.path());
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    for file in ["short.json", "long.json"] {
        let report: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.path().join(file)).unwrap()).unwrap();
        assert_eq!(report["scenario"]["backend"], "openai");
    }
}
