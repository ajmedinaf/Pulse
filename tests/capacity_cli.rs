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
fn success(result: Output) -> String {
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout).unwrap()
}
#[test]
fn capacity_exports_measured_points_and_keeps_fixture_provenance() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    success(pulse(
        dir,
        &[
            "capacity",
            "--demo",
            "--levels",
            "1,4",
            "--requests",
            "8",
            "--max-tokens",
            "3",
            "--warmup",
            "0",
            "--max-end-to-end-ms",
            "2000",
            "--max-error-rate",
            "0",
            "--dir",
            "study",
        ],
    ));
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("study/capacity.json")).unwrap()).unwrap();
    assert_eq!(report["provenance"], "synthetic_fixture");
    assert_eq!(report["points"][0]["concurrency"], 1);
    assert_eq!(report["points"][1]["slo"]["compliant"], 8);
    assert_eq!(report["points"][1]["slo"]["verdict"], "pass");
    assert_eq!(report["points"][1]["slo"]["compliance"], 1.0);
    assert!(dir.join("study/capacity.html").is_file());
    assert!(dir.join("study/c4-r1.json").is_file());
    assert!(
        !pulse(
            dir,
            &["capacity", "--demo", "--levels", "1,2", "--dir", "bad"]
        )
        .status
        .success()
    );
}
#[test]
fn strict_regression_rejects_mismatched_methods_and_cannot_pass_missing_samples() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    for (n, path) in [("3", "a.json"), ("4", "b.json")] {
        success(pulse(
            dir,
            &[
                "demo",
                "-n",
                n,
                "--warmup",
                "0",
                "--max-tokens",
                "1",
                "--first-ms",
                "5",
                "--output",
                path,
            ],
        ));
    }
    let self_check = pulse(
        dir,
        &["compare", "a.json", "a.json", "--fail-on-regression"],
    );
    assert_eq!(self_check.status.code(), Some(0));
    let result = pulse(
        dir,
        &["compare", "a.json", "b.json", "--fail-on-regression"],
    );
    assert_eq!(result.status.code(), Some(4));
}

#[test]
fn open_loop_tracks_rejections_and_round_trips_observations() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let r = pulse(
        dir,
        &[
            "demo",
            "-n",
            "8",
            "-c",
            "1",
            "--warmup",
            "0",
            "--max-tokens",
            "1",
            "--first-ms",
            "500",
            "--arrival-rate",
            "500",
            "--queue",
            "1",
            "--output",
            "load.json",
        ],
    );
    assert_eq!(r.status.code(), Some(2), "{:?}", r);
    let load = pulse::report::load(&dir.join("load.json")).unwrap();
    let offered = load.open_loop.as_ref().unwrap();
    assert_eq!(offered.offered, 8);
    assert!(!offered.rejected.is_empty());
    assert_eq!(
        offered.offered,
        load.started + offered.rejected.len() + offered.abandoned_before_dispatch
    );
    assert!(
        load.requests
            .iter()
            .all(|p| p.timing.as_ref().is_some_and(|t| t
                .arrival_to_completion_ms
                .is_some_and(|v| v >= p.elapsed_ms)))
    );
    success(pulse(dir, &["report", "load.json", "--format", "html"]));
}

#[test]
fn integrity_gate_distinguishes_corrupted_and_missing_data_from_a_valid_result() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    success(pulse(
        path,
        &[
            "demo",
            "-n",
            "3",
            "--warmup",
            "0",
            "--max-tokens",
            "1",
            "--first-ms",
            "5",
            "--output",
            "baseline.json",
        ],
    ));
    let mut bad = pulse::report::load(&path.join("baseline.json")).unwrap();
    bad.metrics.latency_ms.as_mut().unwrap().p95 += 999.;
    pulse::report::write_new(
        &path.join("candidate.json"),
        &bad,
        pulse::report::Format::Json,
    )
    .unwrap();
    assert_eq!(
        pulse(
            path,
            &[
                "compare",
                "baseline.json",
                "candidate.json",
                "--fail-on-regression"
            ]
        )
        .status
        .code(),
        Some(4)
    );
    bad.metrics.latency_ms = None;
    pulse::report::write_new(
        &path.join("missing.json"),
        &bad,
        pulse::report::Format::Json,
    )
    .unwrap();
    assert_eq!(
        pulse(
            path,
            &[
                "compare",
                "baseline.json",
                "missing.json",
                "--fail-on-regression"
            ]
        )
        .status
        .code(),
        Some(4)
    );
    bad.requests
        .iter_mut()
        .for_each(|r| r.first_content_ms = None);
    let result = pulse::capacity::Slo {
        max_first_content_ms: Some(999.),
        ..Default::default()
    }
    .evaluate(&bad);
    assert_eq!(result.verdict, pulse::capacity::Verdict::NotEvaluable);
    assert!(result.goodput.is_none());
}

#[test]
fn rejects_duplicate_or_misclassified_request_ids() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    success(pulse(
        path,
        &[
            "demo",
            "-n",
            "4",
            "--warmup",
            "0",
            "--first-ms",
            "1",
            "--max-tokens",
            "1",
            "--output",
            "valid.json",
        ],
    ));
    let bytes = std::fs::read(path.join("valid.json")).unwrap();
    let original: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    for (name, mutate) in [("duplicate", 0), ("wrong-status", 1), ("out-of-range", 2)] {
        let mut tampered = original.clone();
        match mutate {
            0 => tampered["requests"][1]["id"] = tampered["requests"][0]["id"].clone(),
            1 => tampered["requests"][1]["fault"] = serde_json::json!("cancelled"),
            _ => tampered["requests"][1]["id"] = serde_json::json!(4),
        }
        let output = path.join(name);
        std::fs::write(&output, serde_json::to_vec(&tampered).unwrap()).unwrap();
        assert!(pulse::report::load(&output).is_err(), "{name}");
    }
}

#[test]
fn fingerprint_ignores_outcomes_and_ephemeral_fixture_address_but_tracks_method() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    for file in ["fingerprint-a.json", "fingerprint-b.json"] {
        success(pulse(
            path,
            &[
                "demo",
                "-n",
                "2",
                "--warmup",
                "0",
                "--max-tokens",
                "1",
                "--first-ms",
                "1",
                "--output",
                file,
            ],
        ));
    }
    let a = pulse::report::load(&path.join("fingerprint-a.json")).unwrap();
    let b = pulse::report::load(&path.join("fingerprint-b.json")).unwrap();
    let f = a.fingerprint.as_ref().unwrap();
    assert_eq!(
        &f.config_fnv1a64,
        &b.fingerprint.as_ref().unwrap().config_fnv1a64
    );
    assert_eq!(f.config_fnv1a64, f.compute(&a));
    let mut changed = a.clone();
    changed.scenario.seed = Some(999);
    assert_ne!(f.config_fnv1a64, f.compute(&changed));
    changed.fingerprint = None; // schema 1.1 didn't include this field.
    pulse::report::write_new(
        &path.join("legacy.json"),
        &changed,
        pulse::report::Format::Json,
    )
    .unwrap();
    assert!(
        pulse::report::load(&path.join("legacy.json"))
            .unwrap()
            .fingerprint
            .is_none()
    );
}
