//! `pulse plan` and `pulse studio` through the real binary.

use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
};

fn pulse(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_pulse"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn plan_exports_every_format() {
    for (format, marker) in [
        ("text", "START WITH A HOSTED API"),
        ("json", "\"choice\": \"api\""),
        ("markdown", "# LLM capacity plan"),
        ("html", "<svg"),
    ] {
        let out = pulse(&["plan", "--format", format]);
        assert!(out.status.success(), "{format}");
        assert!(
            String::from_utf8_lossy(&out.stdout).contains(marker),
            "{format}"
        );
    }
}

#[test]
fn plan_reads_files_and_never_overwrites() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("company.json");
    std::fs::write(&input, r#"{"users": 80, "data_must_stay": true}"#).unwrap();
    let report = dir.path().join("plan.md");
    let args = [
        "plan",
        "--file",
        input.to_str().unwrap(),
        "--format",
        "markdown",
        "-o",
        report.to_str().unwrap(),
    ];
    assert!(pulse(&args).status.success());
    assert!(
        std::fs::read_to_string(&report)
            .unwrap()
            .contains("your own GPUs")
    );
    assert!(!pulse(&args).status.success());
    assert!(!pulse(&["plan", "--scenario", "nope"]).status.success());
}

struct Studio(Child);
impl Drop for Studio {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[tokio::test]
async fn studio_serves_the_page_and_the_planner_on_loopback_only() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_pulse"))
        .args(["studio", "--no-open", "--port", "0"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let _studio = Studio(child);
    let base = line.trim().strip_prefix("Pulse Studio: ").unwrap();
    let http = reqwest::Client::builder().no_proxy().build().unwrap();

    let page = http.get(base).send().await.unwrap();
    assert!(page.headers().contains_key("content-security-policy"));
    assert!(page.text().await.unwrap().contains("Pulse Studio"));

    let plan: serde_json::Value = http
        .post(format!("{base}api/plan"))
        .json(&serde_json::json!({ "users": 500 }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(plan["plan"]["choice"], "api");
    assert_eq!(plan["charts"].as_array().unwrap().len(), 5);

    let bad = http
        .post(format!("{base}api/plan"))
        .json(&serde_json::json!({ "users": 0 }))
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), 400);

    let export = http
        .post(format!("{base}api/export?format=markdown"))
        .json(&serde_json::json!({}))
        .send()
        .await
        .unwrap();
    assert!(
        export.headers()["content-disposition"]
            .to_str()
            .unwrap()
            .contains("llm-plan.md")
    );

    let rebound = http
        .get(base)
        .header("host", "attacker.example")
        .send()
        .await
        .unwrap();
    assert_eq!(rebound.status(), 403);
}
