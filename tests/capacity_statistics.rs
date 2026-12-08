use std::process::Command;

#[test]
fn repeated_capacity_reports_run_level_uncertainty_without_claiming_independence() {
    let dir = tempfile::tempdir().unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_pulse"))
        .current_dir(dir.path())
        .args([
            "capacity",
            "--demo",
            "--levels",
            "1",
            "--repeat",
            "2",
            "--requests",
            "1",
            "--max-tokens",
            "1",
            "--warmup",
            "0",
            "--max-end-to-end-ms",
            "5000",
            "--dir",
            "study",
        ])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bytes = std::fs::read(dir.path().join("study/capacity.json")).unwrap();
    let data: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let stats = &data["points"][0]["repeat_statistics"]["throughput"];
    assert_eq!(stats["n"], 2);
    assert_eq!(stats["evidence"], "insufficient_repeats");
    assert!(stats["median"].is_number());
    assert!(stats["confidence95"].is_null());
    let html = std::fs::read_to_string(dir.path().join("study/capacity.html")).unwrap();
    assert!(html.contains("Insufficient evidence"));

    let mut legacy = data;
    legacy.as_object_mut().unwrap().remove("saturation");
    legacy["points"][0]
        .as_object_mut()
        .unwrap()
        .remove("repeat_statistics");
    let legacy: pulse::capacity::Capacity = serde_json::from_value(legacy).unwrap();
    assert!(legacy.points[0].repeat_statistics.is_none());
    assert!(legacy.saturation.is_none());
}
