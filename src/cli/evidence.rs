//! Commands that read saved results: compare, validate, report, view.

use super::{common::AppResult, terminal};
use pulse::report::{self, Format};
use std::{
    io::{self, Write},
    path::PathBuf,
};

pub(super) struct CompareArgs {
    pub before: PathBuf,
    pub after: PathBuf,
    pub fail_on_regression: bool,
    pub same_environment: bool,
    pub thresholds: pulse::regression::Thresholds,
    pub slo: pulse::capacity::Slo,
}

pub(super) fn view_capacity(input: PathBuf) -> AppResult<()> {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    std::fs::File::open(input)?
        .take(4 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > 4 * 1024 * 1024 {
        return Err("capacity file exceeds 4 MiB".into());
    }
    let mut study: pulse::capacity::Capacity = serde_json::from_slice(&bytes)?;
    if study.schema != 1
        || study.points.len() > 32
        || study.model.chars().any(char::is_control)
        || study.model.len() > 256
    {
        return Err("unsupported or invalid capacity report".into());
    }
    if study.points.iter().any(|p| p.coverage.is_none()) {
        study.recommended = None;
        study.recommendation_note =
            Some("Legacy summary: validate raw runs to verify load coverage.".into());
    }
    study.recommended =
        pulse::capacity::recommend(&study.points, study.objectives, study.interrupted).0;
    terminal::capacity_view(&study)?;
    Ok(())
}

pub(super) fn compare(args: CompareArgs) -> AppResult<u8> {
    let CompareArgs {
        before,
        after,
        fail_on_regression,
        same_environment,
        thresholds,
        slo,
    } = args;
    let (a, b) = (report::load(&before)?, report::load(&after)?);
    let c = report::compare(&a, &b)?;
    println!(
        "{}  |  A: {:?}/{} c{}  →  B: {:?}/{} c{}",
        report::label(a.provenance),
        a.scenario.backend,
        a.scenario.model,
        a.scenario.concurrency,
        b.scenario.backend,
        b.scenario.model,
        b.scenario.concurrency
    );
    println!("{:<28} {:>12} {:>12} {:>11}", "Metric", "A", "B", "Δ %");
    for (name, a, b) in c.lines {
        println!(
            "{name:<28} {:>12} {:>12} {:>11}",
            report::display(a),
            report::display(b),
            report::display(report::delta(a, b))
        );
    }
    for note in c.caveats {
        println!("Note: {note}");
    }
    for (name, run) in [("A", &a), ("B", &b)] {
        let v = pulse::validity::validate_run(run);
        println!(
            "Evidence {name}: measurement {}, adequacy {}.",
            v.measurement.label(),
            v.evidence.label()
        );
        if let Some(peak) = pulse::validity::observed_peak(run) {
            println!(
                "Load {name}: configured {}, observed client peak {peak}.",
                run.scenario.concurrency
            );
        }
        for f in v.findings.iter().filter(|f| {
            f.status == pulse::validity::Status::Fail || f.id == "closed_loop_target_not_reached"
        }) {
            println!("Evidence {name} [{}]: {}", f.id, f.evidence);
        }
    }
    let differences = pulse::regression::methodological_differences(&a, &b);
    for note in &differences {
        println!("Method: {note}");
    }
    match (&a.fingerprint, &b.fingerprint) {
        (Some(x), Some(y)) => {
            println!(
                "Configuration fingerprints: {} vs {}",
                x.config_fnv1a64, y.config_fnv1a64
            );
            if x.build_commit != y.build_commit {
                println!("Context: build commits differ.");
            }
            if x.execution_mode != y.execution_mode {
                println!("Context: execution modes differ.");
            }
            if x.operator_declared != y.operator_declared {
                println!(
                    "Context: operator-declared hardware, backend, model or runtime metadata differs."
                );
            }
            println!("Matching fingerprints do not attest equivalent conditions.");
        }
        _ => println!("Context: at least one result has no configuration fingerprint."),
    }
    if fail_on_regression {
        let t = thresholds;
        if !t.valid() {
            return Err("tolerances must be finite and nonnegative".into());
        }
        let objectives = if slo == pulse::capacity::Slo::default() {
            None
        } else {
            slo.validate()?;
            Some(slo)
        };
        if !differences.is_empty()
            || (a.provenance == pulse::engine::Provenance::MeasuredEndpoint && !same_environment)
        {
            println!(
                "INCONCLUSIVE: incompatible methodology or measured environment not attested."
            );
            return Ok(4);
        }
        let gate = pulse::regression::gate(&a, &b, t, objectives);
        if !gate.breaches.is_empty() {
            println!("REGRESSION: {}", gate.breaches.join(", "));
            return Ok(3);
        }
        if !gate.unavailable.is_empty() {
            println!("INCONCLUSIVE: {}", gate.unavailable.join(", "));
            return Ok(4);
        }
        println!("PASS: no threshold exceeded.");
    }
    Ok(0)
}

pub(super) fn validate(input: PathBuf, json: bool) -> AppResult<u8> {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    std::fs::File::open(input)?
        .take(64 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > 64 * 1024 * 1024 {
        return Err("result file exceeds 64 MiB".into());
    }
    let value: serde_json::Value = serde_json::from_slice(&bytes)?;
    let validation = if value.get("points").is_some() {
        let report: pulse::capacity::Capacity = serde_json::from_value(value)?;
        if report.schema != 1 || report.points.len() > 32 {
            return Err("unsupported capacity report".into());
        }
        pulse::validity::validate_capacity(&report)
    } else {
        let run: pulse::engine::Run = serde_json::from_value(value)?;
        pulse::validity::validate_run(&run)
    };
    if json {
        println!("{}", serde_json::to_string_pretty(&validation)?);
    } else {
        println!(
            "Measurement: {} | Evidence: {} | Recommendation: {}",
            validation.measurement.label(),
            validation.evidence.label(),
            validation.recommendation.label()
        );
        for f in &validation.findings {
            println!(
                "{} [{}]: {}. {} {} Next: {}",
                f.status.label(),
                f.id,
                f.evidence,
                f.explanation,
                f.consequence,
                f.corrective_action
            );
        }
    }
    Ok(if validation.measurement == pulse::validity::Status::Fail {
        2
    } else {
        0
    })
}

pub(super) fn report(input: PathBuf, format: Format, output: Option<PathBuf>) -> AppResult<()> {
    let run = report::load(&input)?;
    if let Some(path) = output {
        report::write_new(&path, &run, format)?;
    } else {
        io::stdout()
            .lock()
            .write_all(&report::render(&run, format)?)?;
    }
    Ok(())
}
