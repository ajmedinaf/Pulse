use std::{
    path::Path,
    process::{Command, Output},
};
fn pulse(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pulse"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn rejects_capacity_settings_that_cannot_exercise_concurrency() {
    let dir = tempfile::tempdir().unwrap();
    let result = pulse(
        dir.path(),
        &[
            "capacity",
            "--demo",
            "--levels",
            "1,4,8",
            "-n",
            "3",
            "--max-end-to-end-ms",
            "5000",
            "--dir",
            "invalid",
        ],
    );
    assert!(!result.status.success());
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("requests must cover every concurrency")
    );
    assert!(!dir.path().join("invalid").exists());
}

#[test]
fn historical_run_is_descriptive_when_load_was_not_reached() {
    let dir = tempfile::tempdir().unwrap();
    let r = pulse(
        dir.path(),
        &[
            "demo",
            "-n",
            "3",
            "-c",
            "8",
            "--warmup",
            "0",
            "--first-ms",
            "5",
            "--max-tokens",
            "1",
            "--output",
            "run.json",
        ],
    );
    assert!(r.status.success());
    let report = pulse(dir.path(), &["validate", "run.json", "--json"]);
    assert!(
        report.status.success(),
        "{}",
        String::from_utf8_lossy(&report.stderr)
    );
    let j: serde_json::Value = serde_json::from_slice(&report.stdout).unwrap();
    assert_eq!(j["measurement"], "pass");
    assert_eq!(j["evidence"], "warning");
    assert_eq!(j["recommendation"], "fail");
    assert!(
        j["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["id"] == "closed_loop_target_not_reached")
    );
}

#[test]
fn valid_capacity_does_not_rank_unreplicated_candidates_as_a_recommendation() {
    let dir = tempfile::tempdir().unwrap();
    let r = pulse(
        dir.path(),
        &[
            "capacity",
            "--demo",
            "--levels",
            "1,2",
            "-n",
            "6",
            "--warmup",
            "0",
            "--max-tokens",
            "1",
            "--max-end-to-end-ms",
            "5000",
            "--dir",
            "study",
        ],
    );
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let bytes = std::fs::read(dir.path().join("study/capacity.json")).unwrap();
    let mut study: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(study["points"][1]["coverage"]["peak_max"], 2);
    assert!(study["recommended"].is_null());
    assert!(
        study["recommendation_note"]
            .as_str()
            .unwrap()
            .contains("do not separate")
    );
    study["recommended"] = serde_json::json!(9);
    std::fs::write(
        dir.path().join("wrong.json"),
        serde_json::to_vec(&study).unwrap(),
    )
    .unwrap();
    let report = pulse(dir.path(), &["validate", "wrong.json", "--json"]);
    assert_eq!(report.status.code(), Some(2));
    let j: serde_json::Value = serde_json::from_slice(&report.stdout).unwrap();
    assert_eq!(j["measurement"], "fail");
}
