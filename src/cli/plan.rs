//! `pulse plan`: the capacity planner on the command line.

use super::common::AppResult;
use clap::{Args, ValueEnum};
use pulse::planner::{self, Inputs, calibration, chart, export, presets};
use std::{
    io::{self, Read as _, Write as _},
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Default, ValueEnum)]
enum PlanFormat {
    #[default]
    Text,
    Json,
    Markdown,
    Html,
}

#[derive(Args)]
pub(super) struct PlanArgs {
    /// Start from a ready-made situation (see --list).
    #[arg(long, conflicts_with = "file")]
    scenario: Option<String>,
    /// Start from a JSON file with any subset of the parameters.
    #[arg(long)]
    file: Option<PathBuf>,
    /// Override one parameter, e.g. --set users=5000 --set quant=int4.
    #[arg(long = "set", value_name = "KEY=VALUE")]
    set: Vec<String>,
    /// Use throughput measured by `pulse capacity` or `pulse bench` (needs --set gpu=...).
    #[arg(long, value_name = "RESULT.json")]
    calibrate: Option<PathBuf>,
    #[arg(long, value_enum, default_value = "text")]
    format: PlanFormat,
    /// Write to a new file instead of standard output.
    #[arg(short, long)]
    output: Option<PathBuf>,
    /// Also write the charts as SVG files into this directory.
    #[arg(long, value_name = "DIR")]
    figures: Option<PathBuf>,
    /// List ready-made scenarios.
    #[arg(long, exclusive = true)]
    list: bool,
    /// Print every parameter with its default, as JSON.
    #[arg(long, exclusive = true)]
    params: bool,
}

fn read_limited(path: &Path, limit: u64) -> AppResult<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(format!("{} is too large", path.display()).into());
    }
    Ok(bytes)
}

fn inputs(args: &PlanArgs) -> AppResult<Inputs> {
    let base = if let Some(id) = &args.scenario {
        presets::find(id)
            .ok_or_else(|| format!("unknown scenario '{id}'; see `pulse plan --list`"))?
            .inputs
    } else if let Some(path) = &args.file {
        serde_json::from_slice(&read_limited(path, 64 * 1024)?)?
    } else {
        Inputs::default()
    };
    let mut inputs = base.with_overrides(&args.set)?;
    if let Some(path) = &args.calibrate {
        let measured = calibration::from_json(&read_limited(path, 64 * 1024 * 1024)?)?;
        eprintln!("Calibrated from {}", measured.source);
        match measured.predicted_tokens_per_s(&inputs) {
            Ok(predicted) => {
                let workload = measured.workload.map_or_else(
                    || "the plan's prompt and answer lengths".to_owned(),
                    |(p, a)| format!("{p:.0} prompt and {a:.0} answer tokens per request"),
                );
                eprintln!(
                    "Output tokens/s: predicted {predicted:.1}, measured {:.1} ({:.2}x), for {workload}",
                    measured.tokens_per_s,
                    measured.tokens_per_s / predicted
                );
            }
            Err(reason) => eprintln!("No prediction to compare with: {reason}"),
        }
        measured.apply(&mut inputs);
    }
    Ok(inputs)
}

pub(super) fn execute(args: PlanArgs) -> AppResult<()> {
    let mut out = io::stdout().lock();
    if args.list {
        for p in presets::presets() {
            writeln!(out, "{:<20} {}", p.id, p.blurb)?;
        }
        return Ok(());
    }
    if args.params {
        writeln!(out, "{}", serde_json::to_string_pretty(&Inputs::default())?)?;
        return Ok(());
    }
    let plan = planner::plan(&inputs(&args)?)?;
    let rendered = match args.format {
        PlanFormat::Text => export::text(&plan),
        PlanFormat::Json => serde_json::to_string_pretty(&plan)? + "\n",
        PlanFormat::Markdown => export::markdown(&plan),
        PlanFormat::Html => export::html(&plan),
    };
    match &args.output {
        Some(path) => {
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)?
                .write_all(rendered.as_bytes())?;
        }
        None => out.write_all(rendered.as_bytes())?,
    }
    if let Some(dir) = &args.figures {
        std::fs::create_dir_all(dir)?;
        for c in chart::charts(&plan) {
            std::fs::write(dir.join(format!("{}.svg", c.id)), c.svg + "\n")?;
        }
    }
    Ok(())
}
