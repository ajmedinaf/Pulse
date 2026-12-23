//! Dependency-free SVG charts, shared by the studio, HTML reports and README.

use super::{Plan, export::money, hardware};
use std::fmt::Write as _;

pub const API_COLOR: &str = "#257de0";
pub const OWN_COLOR: &str = "#f47230";
const INK: &str = "#191919";
const MUTE: &str = "#666666";
const GRID: &str = "#e8e8e8";
const FONT: &str = "system-ui,-apple-system,'Segoe UI',sans-serif";

const W: f64 = 500.0;
const H: f64 = 330.0;
const LEFT: f64 = 64.0;
const RIGHT: f64 = 24.0;
const TOP: f64 = 74.0;
const BOTTOM: f64 = 46.0;

struct Series<'a> {
    name: &'a str,
    color: &'a str,
    points: Vec<(f64, Option<f64>)>,
    dashed: bool,
}

struct Line<'a> {
    title: &'a str,
    x_label: &'a str,
    log_x: bool,
    series: Vec<Series<'a>>,
    marker: Option<(f64, &'a str)>,
    threshold: Option<(f64, String)>,
    format_x: fn(f64) -> String,
    format_y: fn(f64) -> String,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct Chart {
    pub id: &'static str,
    pub svg: String,
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub fn count(v: f64) -> String {
    let short = |v: f64| {
        let s = format!("{v:.1}");
        s.trim_end_matches(".0").to_owned()
    };
    if v >= 1e6 {
        format!("{}M", short(v / 1e6))
    } else if v >= 1e3 {
        format!("{}k", short(v / 1e3))
    } else {
        format!("{v:.0}")
    }
}

fn seconds(v: f64) -> String {
    format!("{v:.1}s")
}

fn nice_ceiling(v: f64) -> f64 {
    if v <= 0.0 {
        return 1.0;
    }
    let magnitude = 10f64.powf(v.log10().floor());
    [1.0, 2.0, 4.0, 5.0, 8.0, 10.0]
        .into_iter()
        .map(|m| m * magnitude)
        .find(|&c| c >= v * 0.999)
        .unwrap_or(10.0 * magnitude)
}

fn header(svg: &mut String, height: f64, title: &str) {
    let _ = write!(
        svg,
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {height}" width="{W}" height="{height}" role="img" aria-label="{t}" font-family="{FONT}" font-size="13"><rect width="{W}" height="{height}" fill="#ffffff"/><text x="16" y="26" font-size="15" font-weight="600" fill="{INK}">{t}</text>"##,
        t = escape(title)
    );
}

fn legend(svg: &mut String, items: &[(&str, &str, bool)]) {
    let mut x = 16.0;
    for &(name, color, dashed) in items {
        let dash = if dashed {
            r#" stroke-dasharray="5 4""#
        } else {
            ""
        };
        let _ = write!(
            svg,
            r#"<line x1="{x}" x2="{}" y1="47" y2="47" stroke="{color}" stroke-width="3"{dash}/><text x="{}" y="51" fill="{MUTE}">{}</text>"#,
            x + 18.0,
            x + 24.0,
            escape(name)
        );
        x += 24.0 + name.len() as f64 * 7.0 + 18.0;
    }
}

fn line_chart(c: &Line) -> String {
    let xs: Vec<f64> = c
        .series
        .iter()
        .flat_map(|s| s.points.iter().map(|p| p.0))
        .collect();
    let x_min = xs.iter().copied().fold(f64::INFINITY, f64::min);
    let x_max = xs
        .iter()
        .copied()
        .fold(f64::NEG_INFINITY, f64::max)
        .max(x_min + 1.0);
    let data_max = c
        .series
        .iter()
        .flat_map(|s| s.points.iter().filter_map(|p| p.1))
        .fold(0.0, f64::max);
    // A threshold sets the scale so that a saturating curve leaves the plot
    // instead of flattening everything else.
    let y_max = match &c.threshold {
        Some((t, _)) => nice_ceiling(data_max.min(t * 3.0).max(t * 1.25)),
        None => nice_ceiling(data_max),
    };
    let px = |v: f64| {
        let f = if c.log_x {
            (v.ln() - x_min.ln()) / (x_max.ln() - x_min.ln())
        } else {
            (v - x_min) / (x_max - x_min)
        };
        LEFT + f * (W - LEFT - RIGHT)
    };
    let py = |v: f64| H - BOTTOM - (v / y_max).min(1.0) * (H - TOP - BOTTOM);

    let mut svg = String::new();
    header(&mut svg, H, c.title);
    let items: Vec<_> = c
        .series
        .iter()
        .map(|s| (s.name, s.color, s.dashed))
        .collect();
    legend(&mut svg, &items);
    for k in 0..=4 {
        let v = y_max * f64::from(k) / 4.0;
        let y = py(v);
        let _ = write!(
            svg,
            r#"<line x1="{LEFT}" x2="{}" y1="{y:.1}" y2="{y:.1}" stroke="{GRID}"/><text x="{}" y="{:.1}" text-anchor="end" fill="{MUTE}">{}</text>"#,
            W - RIGHT,
            LEFT - 8.0,
            y + 4.0,
            (c.format_y)(v)
        );
    }
    let ticks: Vec<f64> = if c.log_x {
        (0..8)
            .flat_map(|e| [1.0, 3.0].map(|m| m * 10f64.powi(e)))
            .filter(|&v| v >= x_min && v <= x_max)
            .collect()
    } else {
        (0..=6)
            .map(|k| (x_min + (x_max - x_min) * f64::from(k) / 6.0).round())
            .collect()
    };
    for v in ticks {
        let _ = write!(
            svg,
            r#"<text x="{:.1}" y="{}" text-anchor="middle" fill="{MUTE}">{}</text>"#,
            px(v),
            H - BOTTOM + 18.0,
            (c.format_x)(v)
        );
    }
    let _ = write!(
        svg,
        r#"<text x="{}" y="{}" text-anchor="middle" fill="{MUTE}">{}</text>"#,
        (LEFT + W - RIGHT) / 2.0,
        H - 8.0,
        escape(c.x_label)
    );
    if let Some((value, label)) = &c.threshold {
        let y = py(*value);
        let _ = write!(
            svg,
            r#"<line x1="{LEFT}" x2="{x2}" y1="{y:.1}" y2="{y:.1}" stroke="{MUTE}" stroke-dasharray="2 3"/><text x="{x2}" y="{:.1}" text-anchor="end" fill="{MUTE}">{}</text>"#,
            y - 5.0,
            escape(label),
            x2 = W - RIGHT
        );
    }
    if let Some((value, label)) = c.marker
        && value >= x_min
        && value <= x_max
    {
        let x = px(value);
        let anchor = if x > W - 120.0 { "end" } else { "start" };
        let dx = if anchor == "end" { -5.0 } else { 5.0 };
        let _ = write!(
            svg,
            r#"<line x1="{x:.1}" x2="{x:.1}" y1="{TOP}" y2="{}" stroke="{INK}" stroke-opacity=".35"/><text x="{:.1}" y="{}" text-anchor="{anchor}" fill="{INK}">{}</text>"#,
            H - BOTTOM,
            x + dx,
            TOP - 5.0,
            escape(label)
        );
    }
    for s in &c.series {
        let mut path = String::new();
        let mut drawing = false;
        for &(x, y) in &s.points {
            // Points far above the plot are dropped rather than clamped flat.
            match y.filter(|y| *y <= y_max * 1.0001) {
                Some(y) => {
                    let _ = write!(
                        path,
                        "{}{:.1} {:.1}",
                        if drawing { "L" } else { "M" },
                        px(x),
                        py(y)
                    );
                    drawing = true;
                }
                None => drawing = false,
            }
        }
        let dash = if s.dashed {
            r#" stroke-dasharray="5 4""#
        } else {
            ""
        };
        let _ = write!(
            svg,
            r#"<path d="{path}" fill="none" stroke="{}" stroke-width="2" stroke-linejoin="round"{dash}/>"#,
            s.color
        );
        for &(x, y) in &s.points {
            if let Some(y) = y.filter(|y| *y <= y_max * 1.0001) {
                let tip = escape(&format!(
                    "{}: {} at {} {}",
                    s.name,
                    (c.format_y)(y),
                    (c.format_x)(x),
                    c.x_label.to_lowercase()
                ));
                let _ = write!(
                    svg,
                    r#"<circle cx="{:.1}" cy="{:.1}" r="7" fill="transparent" data-tip="{tip}"><title>{tip}</title></circle>"#,
                    px(x),
                    py(y)
                );
            }
        }
    }
    svg.push_str("</svg>");
    svg
}

fn vram_chart(plan: &Plan) -> Option<String> {
    let p = plan.on_prem.as_ref()?;
    let r = &p.replica;
    let total = f64::from(r.gpus) * p.gpu.vram_gb;
    let kv = f64::from(r.batch.min(r.kv_slots)) * r.kv_gb_per_sequence;
    let overhead = f64::from(r.gpus) * hardware::OVERHEAD_GB;
    let free = (total - r.weights_gb - kv - overhead).max(0.0);
    let parts = [
        ("Model weights", r.weights_gb, "#257de0"),
        ("KV cache at batch size", kv, "#00b894"),
        ("Runtime", overhead, "#6a4ce2"),
        ("Free headroom", free, "#dcdcdc"),
    ];
    let title = format!("GPU memory per model copy: {} x {}", r.gpus, p.gpu.label);
    let mut svg = String::new();
    header(&mut svg, 152.0, &title);
    let mut x = 16.0;
    for (name, gb, color) in parts {
        let width = gb / total * (W - 32.0);
        if width >= 2.0 {
            let tip = escape(&format!("{name}: {gb:.1} GB of {total:.0} GB"));
            let _ = write!(
                svg,
                r#"<rect x="{x:.1}" y="46" width="{:.1}" height="26" rx="3" fill="{color}" data-tip="{tip}"><title>{tip}</title></rect>"#,
                width - 2.0
            );
        }
        x += width;
    }
    // Two columns, so long labels never run off the edge.
    for (k, (name, gb, color)) in parts.into_iter().enumerate() {
        let x = if k % 2 == 0 { 16.0 } else { W / 2.0 + 8.0 };
        let y = if k < 2 { 100.0 } else { 122.0 };
        let _ = write!(
            svg,
            r#"<rect x="{x}" y="{y}" width="10" height="10" rx="2" fill="{color}"/><text x="{}" y="{}" fill="{MUTE}">{name} {gb:.1} GB</text>"#,
            x + 16.0,
            y + 9.0
        );
    }
    svg.push_str("</svg>");
    Some(svg)
}

pub fn charts(plan: &Plan) -> Vec<Chart> {
    let users = plan.inputs.users;
    let api = |name, points| Series {
        name,
        color: API_COLOR,
        points,
        dashed: false,
    };
    let own = |name, points| Series {
        name,
        color: OWN_COLOR,
        points,
        dashed: false,
    };
    let scale = &plan.scale;
    let cost = line_chart(&Line {
        title: "Monthly cost as adoption grows",
        x_label: "Users",
        log_x: true,
        series: vec![
            api(
                "Hosted API",
                scale.iter().map(|s| (s.users, Some(s.api_usd))).collect(),
            ),
            own(
                "Own GPUs",
                scale.iter().map(|s| (s.users, s.own_usd)).collect(),
            ),
        ],
        marker: Some((users, "Today")),
        threshold: None,
        format_x: count,
        format_y: money,
    });
    let mut latency_series = vec![api(
        "Hosted API (assumed)",
        scale
            .iter()
            .map(|s| (s.users, Some(plan.api.ttft_p95_s)))
            .collect(),
    )];
    if plan.on_prem.is_some() {
        latency_series.push(own(
            "Own GPUs bought for today",
            scale
                .iter()
                .map(|s| (s.users, s.todays_fleet_ttft_s))
                .collect(),
        ));
    }
    let latency = line_chart(&Line {
        title: "First word (p95) if demand outgrows the hardware",
        x_label: "Users",
        log_x: true,
        series: latency_series,
        marker: Some((users, "Today")),
        threshold: Some((
            plan.inputs.max_ttft_s,
            format!("Objective {}", seconds(plan.inputs.max_ttft_s)),
        )),
        format_x: count,
        format_y: seconds,
    });
    let growth = line_chart(&Line {
        title: "Monthly cost over the planning horizon",
        x_label: "Month",
        log_x: false,
        series: vec![
            api(
                "Hosted API",
                plan.growth
                    .iter()
                    .map(|m| (f64::from(m.month), Some(m.api_usd)))
                    .collect(),
            ),
            own(
                "Own GPUs",
                plan.growth
                    .iter()
                    .map(|m| (f64::from(m.month), m.own_usd))
                    .collect(),
            ),
        ],
        marker: None,
        threshold: None,
        format_x: count,
        format_y: money,
    });
    let gpus = line_chart(&Line {
        title: "GPUs required to meet the objectives",
        x_label: "Users",
        log_x: true,
        series: vec![own(
            "Own GPUs",
            scale
                .iter()
                .map(|s| (s.users, s.gpus.map(f64::from)))
                .collect(),
        )],
        marker: Some((users, "Today")),
        threshold: None,
        format_x: count,
        format_y: count,
    });
    let mut out = vec![
        Chart {
            id: "cost",
            svg: cost,
        },
        Chart {
            id: "latency",
            svg: latency,
        },
        Chart {
            id: "growth",
            svg: growth,
        },
        Chart {
            id: "gpus",
            svg: gpus,
        },
    ];
    if let Some(svg) = vram_chart(plan) {
        out.push(Chart { id: "vram", svg });
    }
    out
}
