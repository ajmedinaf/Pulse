use crate::{
    engine::{Provenance, Run},
    metrics::Percentiles,
};
use clap::ValueEnum;
use serde_json::Value;
use std::{
    fmt::Write as _,
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    path::Path,
};
use thiserror::Error;

const READ_LIMIT: u64 = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum Format {
    #[default]
    Json,
    Csv,
    Markdown,
    Html,
}

#[derive(Debug, Error)]
pub enum ReportError {
    #[error("report I/O: {0}")]
    Io(#[from] io::Error),
    #[error("report JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("report CSV: {0}")]
    Csv(#[from] csv::Error),
    #[error("report has invalid or unsupported metadata")]
    Invalid,
    #[error("cannot compare synthetic fixtures to measured endpoints")]
    Incompatible,
}

pub fn load(path: &Path) -> Result<Run, ReportError> {
    let mut buffer = Vec::new();
    File::open(path)?
        .take(READ_LIMIT + 1)
        .read_to_end(&mut buffer)?;
    if buffer.len() as u64 > READ_LIMIT {
        return Err(ReportError::Invalid);
    }
    let run: Run = serde_json::from_slice(&buffer)?;
    if run.schema != 1
        || run.scenario.validate().is_err()
        || !run.valid_accounting()
        || !run.elapsed_ms.is_finite()
        || run.elapsed_ms < 0.0
    {
        return Err(ReportError::Invalid);
    }
    Ok(run)
}

pub fn write_new(path: &Path, run: &Run, format: Format) -> Result<(), ReportError> {
    let data = render(run, format)?;
    let mut file = OpenOptions::new().create_new(true).write(true).open(path)?;
    if let Err(e) = file.write_all(&data).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(e.into());
    }
    Ok(())
}

pub fn render(run: &Run, format: Format) -> Result<Vec<u8>, ReportError> {
    if format == Format::Json {
        return Ok(serde_json::to_vec_pretty(run)?);
    }
    // Serialize the summary once. The request table streams into CSV one row
    // group at a time; HTML and Markdown keep large runs readable.
    let mut summary = serde_json::to_value(run)?;
    if let Some(fields) = summary.as_object_mut() {
        fields.remove("requests");
    }
    let table = rows(&summary);
    Ok(match format {
        Format::Json => unreachable!("JSON is rendered directly"),
        Format::Csv => {
            let mut out = Vec::new();
            {
                let mut writer = csv::Writer::from_writer(&mut out);
                writer.write_record(["section", "field", "value"])?;
                for (group, key, value) in &table {
                    writer.write_record([group, key, &spreadsheet_safe(value)])?;
                }
                for sample in &run.requests {
                    let one = serde_json::to_value(sample)?;
                    let prefix = format!("[{}]", sample.id);
                    for (_, key, value) in rows(&one) {
                        writer.write_record([
                            "requests",
                            &format!("{prefix}.{key}"),
                            &spreadsheet_safe(&value),
                        ])?;
                    }
                }
                writer.flush()?;
            }
            out
        }
        Format::Markdown => {
            let mut out = format!(
                "# Pulse report • {}\n\n| Section | Field | Value |\n|---|---|---|\n",
                label(run.provenance)
            );
            for (g, k, v) in &table {
                let _ = writeln!(
                    out,
                    "| {} | {} | {} |",
                    markdown(g),
                    markdown(k),
                    markdown(v)
                );
            }
            out.into_bytes()
        }
        Format::Html => crate::html::run_html(run).into_bytes(),
    })
}

fn rows(value: &Value) -> Vec<(String, String, String)> {
    fn visit(value: &Value, group: &str, key: &str, out: &mut Vec<(String, String, String)>) {
        match value {
            Value::Object(map) => {
                for (k, v) in map {
                    let field = if key.is_empty() {
                        k.clone()
                    } else {
                        format!("{key}.{k}")
                    };
                    visit(v, group, &field, out);
                }
            }
            Value::Array(values) => {
                for (i, v) in values.iter().enumerate() {
                    visit(v, group, &format!("{key}[{i}]"), out);
                }
            }
            x => out.push((
                group.into(),
                key.into(),
                match x {
                    Value::Null => "n/a".into(),
                    Value::String(s) => s.clone(),
                    x => x.to_string(),
                },
            )),
        }
    }
    let mut out = Vec::new();
    if let Some(map) = value.as_object() {
        for (k, v) in map {
            let (g, f) = if v.is_object() || v.is_array() {
                (k.as_str(), "")
            } else {
                ("run", k.as_str())
            };
            visit(v, g, f, &mut out);
        }
    }
    out
}
pub fn label(p: Provenance) -> &'static str {
    match p {
        Provenance::SyntheticFixture => "SYNTHETIC FIXTURE",
        Provenance::MeasuredEndpoint => "MEASURED ENDPOINT",
    }
}
fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
fn markdown(s: &str) -> String {
    escape(s)
        .replace('\\', "\\\\")
        .replace('|', "\\|")
        .replace(['\r', '\n'], " ")
}
fn spreadsheet_safe(s: &str) -> String {
    if s.trim_start_matches(|c: char| c.is_whitespace() || c.is_control())
        .starts_with(['=', '+', '-', '@'])
        && s.parse::<f64>().is_err()
    {
        format!("'{s}")
    } else {
        s.to_owned()
    }
}

pub struct Comparison {
    pub lines: Vec<(&'static str, Option<f64>, Option<f64>)>,
    pub caveats: Vec<&'static str>,
}

pub fn compare(a: &Run, b: &Run) -> Result<Comparison, ReportError> {
    if a.provenance != b.provenance {
        return Err(ReportError::Incompatible);
    }
    let mut caveats = vec!["Descriptive comparison only; no statistical significance claimed."];
    if a.interrupted || b.interrupted {
        caveats.push("At least one run was interrupted.");
    }
    if a.workload.fingerprint_fnv1a64 != b.workload.fingerprint_fnv1a64 {
        caveats.push("The workloads differ.");
    }
    if (
        a.scenario.max_tokens,
        a.scenario.temperature,
        a.scenario.seed,
        a.scenario.timeout_ms,
        a.scenario.warmup,
    ) != (
        b.scenario.max_tokens,
        b.scenario.temperature,
        b.scenario.seed,
        b.scenario.timeout_ms,
        b.scenario.warmup,
    ) {
        caveats.push("Request parameters or warm-up differ.");
    }
    if a.scenario.requests != b.scenario.requests {
        caveats.push("Sample sizes requested differ.");
    }
    let p95 = |p: &Option<Percentiles>| p.as_ref().map(|p| p.p95);
    let am = &a.metrics;
    let bm = &b.metrics;
    Ok(Comparison {
        caveats,
        lines: vec![
            ("Latency p95 (ms)", p95(&am.latency_ms), p95(&bm.latency_ms)),
            (
                "First content p95 (ms)",
                p95(&am.first_content_ms),
                p95(&bm.first_content_ms),
            ),
            (
                "Content event gap p95 (ms)",
                p95(&am.content_event_gap_ms),
                p95(&bm.content_event_gap_ms),
            ),
            (
                "Successful req/s",
                Some(am.fulfilled_requests_per_second),
                Some(bm.fulfilled_requests_per_second),
            ),
            (
                "Successful output tokens/s",
                am.successful_output_tokens_per_second,
                bm.successful_output_tokens_per_second,
            ),
            (
                "Error rate (%)",
                am.error_rate.map(|r| r * 100.0),
                bm.error_rate.map(|r| r * 100.0),
            ),
        ],
    })
}
pub fn delta(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    a.zip(b)
        .and_then(|(a, b)| (a != 0.0).then_some((b - a) * 100.0 / a))
}
pub fn display(m: Option<f64>) -> String {
    m.map_or_else(|| "n/a".into(), |x| format!("{x:.2}"))
}

pub fn summary(run: &Run) -> String {
    let q = run.metrics.latency_ms.as_ref();
    let value = |percentile: fn(&Percentiles) -> f64| display(q.map(percentile));
    format!(
        concat!(
            "Pulse {} • {}  |  {:?} / {}  |  concurrency {} (peak {})\n",
            "{} succeeded • {} failed • {} cancelled • {} not started   [{:.0} ms]\n",
            "Latency ms    p50 {}   p90 {}   p95 {}   p99 {}\n",
            "First content p95 {} ms   |   Content gap p95 {} ms\n",
            "Throughput   {:.2} success req/s   |   {} output tokens/s\n",
            "TTFT / true token gaps / client TPOT: n/a (stream events are not tokens)"
        ),
        run.pulse_version,
        label(run.provenance),
        run.scenario.backend,
        run.scenario.model,
        run.scenario.concurrency,
        run.peak_in_flight,
        run.succeeded,
        run.failed,
        run.cancelled,
        run.not_started,
        run.elapsed_ms,
        value(|q| q.p50),
        value(|q| q.p90),
        value(|q| q.p95),
        value(|q| q.p99),
        display(run.metrics.first_content_ms.as_ref().map(|p| p.p95)),
        display(run.metrics.content_event_gap_ms.as_ref().map(|p| p.p95)),
        run.metrics.fulfilled_requests_per_second,
        display(run.metrics.successful_output_tokens_per_second)
    )
}
