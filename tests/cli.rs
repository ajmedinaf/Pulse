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
