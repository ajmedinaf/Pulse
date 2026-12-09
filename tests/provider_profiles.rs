use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    process::{Command, Output},
    thread,
    time::{Duration, Instant},
};

fn pulse(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pulse"))
        .args(args)
        .env("PULSE_TEST_PROVIDER_KEY", "fixture-key")
        .env_remove("OPENAI_API_KEY")
        .output()
        .unwrap()
}

fn ok(output: Output) -> String {
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn fixture(expect: &'static str, response: &'static str) -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}/fixture", listener.local_addr().unwrap());
    listener.set_nonblocking(true).unwrap();
    let handle = thread::spawn(move || {
        let start = Instant::now();
        let mut socket = loop {
            match listener.accept() {
                Ok((socket, _)) => break socket,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(
                        start.elapsed() < Duration::from_secs(8),
                        "no fixture request"
                    );
                    thread::sleep(Duration::from_millis(10));
                }
                Err(e) => panic!("{e}"),
            }
        };
        socket.set_nonblocking(false).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        let mut reader = BufReader::new(&mut socket);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert_eq!(line.trim_end(), format!("{expect} /fixture HTTP/1.1"));
        let mut length = 0;
        let mut authorized = false;
        loop {
            line.clear();
            assert!(reader.read_line(&mut line).unwrap() > 0);
            let line = line.trim_end().to_ascii_lowercase();
            if line.is_empty() {
                break;
            }
            if let Some(size) = line.strip_prefix("content-length: ") {
                length = size.parse().unwrap();
            }
            if line == "authorization: bearer fixture-key" {
                authorized = true;
            }
        }
        assert!(authorized);
        if expect == "POST" {
            let mut raw = vec![0; length];
            reader.read_exact(&mut raw).unwrap();
            let body: serde_json::Value = serde_json::from_slice(&raw).unwrap();
            assert_eq!(body["model"], "fixture-model");
            assert_eq!(body["stream"], true);
            assert!(body.get("stream_options").is_none());
        }
        let mime = if expect == "POST" {
            "text/event-stream"
        } else {
            "application/json"
        };
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
            response.len()
        )
        .unwrap();
    });
    (endpoint, handle)
}

const STREAM: &str = concat!(
    "data: {\"choices\":[{\"delta\":{\"content\":\"Hello\"}}]}\n\n",
    "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
    "data: [DONE]\n\n",
);

#[test]
fn every_listed_provider_reaches_the_local_streaming_fixture() {
    let list = ok(pulse(&["providers"]));
    let providers: Vec<_> = list
        .lines()
        .skip(1)
        .map(|row| row.split('\t').next().unwrap())
        .collect();
    assert_eq!(providers.len(), 21);
    let temp = tempfile::tempdir().unwrap();
    for provider in providers {
        let (endpoint, handle) = fixture("POST", STREAM);
        let output = temp.path().join(format!("{provider}.json"));
        ok(pulse(&[
            "fixture-model",
            "--provider",
            provider,
            "--endpoint",
            &endpoint,
            "--api-key-env",
            "PULSE_TEST_PROVIDER_KEY",
            "-n",
            "1",
            "-c",
            "1",
            "--warmup",
            "0",
            "--output",
            output.to_str().unwrap(),
        ]));
        handle.join().unwrap();
        let run: serde_json::Value =
            serde_json::from_slice(&std::fs::read(output).unwrap()).unwrap();
        assert_eq!(run["succeeded"], 1, "{provider}");
        assert_eq!(run["scenario"]["endpoint"], endpoint);
        assert!(run["requests"][0]["first_content_ms"].is_number());
    }
}

#[test]
fn provider_discovery_uses_get_and_never_uses_an_implicit_key_on_override() {
    let (endpoint, handle) = fixture("GET", r#"{"data":[{"id":"fixture-model"}]}"#);
    let list = ok(pulse(&[
        "models",
        "--provider",
        "groq",
        "--endpoint",
        &endpoint,
        "--api-key-env",
        "PULSE_TEST_PROVIDER_KEY",
    ]));
    assert!(list.contains("fixture-model"));
    handle.join().unwrap();

    let blocked = pulse(&[
        "fixture-model",
        "--provider",
        "groq",
        "--endpoint",
        "https://example.invalid/v1/chat/completions",
        "--api-key-env",
        "PULSE_TEST_PROVIDER_KEY",
    ]);
    assert!(!blocked.status.success());
    assert!(String::from_utf8_lossy(&blocked.stderr).contains("loopback"));
    let no_list = pulse(&["models", "--provider", "anthropic-compat"]);
    assert!(!no_list.status.success());
    assert!(String::from_utf8_lossy(&no_list.stderr).contains("no compatible model listing"));
    let conflict = pulse(&["fixture-model", "--provider", "groq", "--backend", "ollama"]);
    assert!(!conflict.status.success());
    assert!(String::from_utf8_lossy(&conflict.stderr).contains("cannot be used with"));
    let missing = pulse(&["fixture-model", "--provider", "openai"]);
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("OPENAI_API_KEY"));
    let loopback = pulse(&[
        "fixture-model",
        "--provider",
        "groq",
        "--endpoint",
        "http://127.0.0.1:1",
    ]);
    assert!(!loopback.status.success());
    assert!(String::from_utf8_lossy(&loopback.stderr).contains("--api-key-env"));
}

#[test]
fn study_resolves_provider_and_preserves_existing_report_schema() {
    let (endpoint, handle) = fixture("POST", STREAM);
    let temp = tempfile::tempdir().unwrap();
    let config = temp.path().join("study.toml");
    let output = temp.path().join("results");
    std::fs::write(
        &config,
        format!(
            r#"schema = 1
[backend]
provider = "gemini"
endpoint = "{endpoint}"
api_key_env = "PULSE_TEST_PROVIDER_KEY"
model = "fixture-model"

[workload]
requests = 1
warmup = 0
max_tokens = 8
temperature = 0.0
timeout_ms = 4000

[study]
levels = [1]
repeat = 1
budget = 1
seconds = 8

[slo]
max_error_rate = 0.0
"#
        ),
    )
    .unwrap();
    ok(pulse(&[
        "study",
        "--config",
        config.to_str().unwrap(),
        "--dir",
        output.to_str().unwrap(),
    ]));
    handle.join().unwrap();
    let path = output.join("c1-r1.json");
    let report: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(report["succeeded"], 1);
    assert_eq!(report["scenario"]["backend"], "openai");
    assert_eq!(report["scenario"]["include_usage"], false);
    assert_eq!(report["scenario"]["endpoint"], endpoint);
}
