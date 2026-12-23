//! Dependency-free SVG charts, shared by the studio, HTML reports and README.

use super::{Plan, export::money, hardware};
use std::fmt::Write as _;

pub const API_COLOR: &str = "#8b6cf6";
pub const OWN_COLOR: &str = "#c9761f";
const INK: &str = "#f4f4f6";
const MUTE: &str = "#a1a1ab";
const GRID: &str = "#1e1e25";
const AXIS: &str = "#3a3a45";
const SURFACE: &str = "#0b0b0f";
const FONT: &str = "'Plus Jakarta Sans',Inter,system-ui,-apple-system,'Segoe UI',sans-serif";

const W: f64 = 360.0;
const LEFT: f64 = 48.0;
/// Room for the direct labels at the end of each line.
const RIGHT: f64 = 82.0;

struct Series<'a> {
    name: &'a str,
    color: &'a str,
    /// Dashed lines keep series apart without relying on colour.
    dash: bool,
    points: Vec<(f64, Option<f64>)>,
}

/// One plot area. Charts with two measures stack two panels; never two y-axes.
struct Panel<'a> {
    top: f64,
    bottom: f64,
    series: Vec<Series<'a>>,
    marker: Option<f64>,
    /// Print each series value where it crosses the marker.
    marker_values: bool,
    threshold: Option<(f64, String)>,
    /// An annotated point, such as the break-even.
    callout: Option<(f64, f64, String)>,
    log_x: bool,
    x_label: Option<&'a str>,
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

/// Opens the document. The title states the finding, the subtitle the measure.
fn header(svg: &mut String, height: f64, title: &str, subtitle: &str) {
    let _ = write!(
        svg,
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {height}" width="{W}" height="{height}" role="img" aria-label="{t}" font-family="{FONT}" font-size="13"><rect width="{W}" height="{height}" fill="{SURFACE}"/><text x="4" y="18" font-size="14.5" font-weight="600" fill="{INK}">{t}</text><text x="4" y="36" fill="{MUTE}">{}</text>"##,
        escape(subtitle),
        t = escape(title)
    );
}

fn text(svg: &mut String, x: f64, y: f64, anchor: &str, fill: &str, content: &str) {
    // A white halo keeps annotations legible where they cross a line.
    let _ = write!(
        svg,
        r##"<text x="{x:.1}" y="{y:.1}" text-anchor="{anchor}" fill="{fill}" stroke="{SURFACE}" stroke-width="3" paint-order="stroke">{}</text>"##,
        escape(content)
    );
}

/// Push labels apart vertically so none overlap.
fn spread(labels: &mut [(f64, usize)], gap: f64) {
    labels.sort_by(|a, b| a.0.total_cmp(&b.0));
    for k in 1..labels.len() {
        labels[k].0 = labels[k].0.max(labels[k - 1].0 + gap);
    }
}

fn panel(svg: &mut String, c: &Panel) {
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
    let right = W - RIGHT;
    let px = |v: f64| {
        let f = if c.log_x {
            (v.ln() - x_min.ln()) / (x_max.ln() - x_min.ln())
        } else {
            (v - x_min) / (x_max - x_min)
        };
        LEFT + f * (right - LEFT)
    };
    let py = |v: f64| c.bottom - (v / y_max).min(1.0) * (c.bottom - c.top);
    let visible = |y: Option<f64>| y.filter(|y| *y <= y_max * 1.0001);

    for k in 0..=2 {
        let v = y_max * f64::from(k) / 2.0;
        let y = py(v);
        let stroke = if k == 0 { AXIS } else { GRID };
        let _ = write!(
            svg,
            r#"<line x1="{LEFT}" x2="{right}" y1="{y:.1}" y2="{y:.1}" stroke="{stroke}"/>"#
        );
        text(svg, LEFT - 8.0, y + 4.0, "end", MUTE, &(c.format_y)(v));
    }
    if let Some(label) = c.x_label {
        let ticks: Vec<f64> = if c.log_x {
            (0..8)
                .flat_map(|e| [1.0, 3.0].map(|m| m * 10f64.powi(e)))
                .filter(|&v| v >= x_min && v <= x_max)
                .collect()
        } else {
            (0..=4)
                .map(|k| (x_min + (x_max - x_min) * f64::from(k) / 4.0).round())
                .collect()
        };
        for v in ticks {
            text(
                svg,
                px(v),
                c.bottom + 17.0,
                "middle",
                MUTE,
                &(c.format_x)(v),
            );
        }
        text(svg, right, c.bottom + 34.0, "end", MUTE, label);
    }
    if let Some((value, label)) = &c.threshold {
        let y = py(*value);
        let _ = write!(
            svg,
            r#"<line x1="{LEFT}" x2="{right}" y1="{y:.1}" y2="{y:.1}" stroke="{INK}" stroke-opacity=".45" stroke-dasharray="3 3"/>"#
        );
        text(svg, LEFT + 6.0, y - 6.0, "start", MUTE, label);
    }
    let marker = c.marker.filter(|v| *v >= x_min && *v <= x_max);
    if let Some(value) = marker {
        let x = px(value);
        let _ = write!(
            svg,
            r#"<line x1="{x:.1}" x2="{x:.1}" y1="{:.1}" y2="{:.1}" stroke="{AXIS}"/>"#,
            c.top - 4.0,
            c.bottom
        );
        text(svg, x, c.top - 8.0, "middle", MUTE, "Today");
    }

    let mut ends = Vec::new();
    let mut crossings = Vec::new();
    for (index, s) in c.series.iter().enumerate() {
        let mut path = String::new();
        let mut drawing = false;
        let mut last = None;
        for &(x, y) in &s.points {
            // Points above the plot are dropped rather than clamped flat.
            match visible(y) {
                Some(y) => {
                    let _ = write!(
                        path,
                        "{}{:.1} {:.1}",
                        if drawing { "L" } else { "M" },
                        px(x),
                        py(y)
                    );
                    drawing = true;
                    last = Some((px(x), py(y)));
                }
                None => drawing = false,
            }
        }
        let _ = write!(
            svg,
            r#"<path d="{path}" fill="none" stroke="{}" stroke-width="2.25" stroke-linejoin="round" stroke-linecap="round"{}/>"#,
            s.color,
            if s.dash {
                r#" stroke-dasharray="7 5""#
            } else {
                ""
            }
        );
        if let Some((x, y)) = last {
            let _ = write!(
                svg,
                r#"<circle cx="{x:.1}" cy="{y:.1}" r="3" fill="{}"/>"#,
                s.color
            );
            ends.push((y, index));
        }
        // The plotted point closest to today carries the printed value.
        let near = marker.and_then(|m| {
            s.points
                .iter()
                .filter_map(|&(x, y)| Some((x, visible(y)?)))
                .min_by(|a, b| (a.0 / m).ln().abs().total_cmp(&(b.0 / m).ln().abs()))
                .filter(|&(x, _)| (x / m).ln().abs() < 0.2)
        });
        if let (true, Some(m), Some((_, y))) = (c.marker_values, marker, near) {
            let _ = write!(
                svg,
                r##"<circle cx="{:.1}" cy="{:.1}" r="3.5" fill="{}" stroke="{SURFACE}" stroke-width="1.5"/>"##,
                px(m),
                py(y),
                s.color
            );
            crossings.push((py(y) - 6.0, index, px(m), y));
        }
    }

    // Values at today, left of the marker line.
    let mut order: Vec<_> = crossings
        .iter()
        .enumerate()
        .map(|(k, v)| (v.0, k))
        .collect();
    spread(&mut order, 14.0);
    // Keep the lowest label above the axis.
    let overflow = order
        .last()
        .map_or(0.0, |l| (l.0 - (c.bottom - 5.0)).max(0.0));
    for (y, k) in order {
        let (_, index, x, value) = crossings[k];
        text(
            svg,
            x + 7.0,
            y - overflow - 6.0,
            "start",
            c.series[index].color,
            &(c.format_y)(value),
        );
    }

    spread(&mut ends, 15.0);
    let overflow = ends.last().map_or(0.0, |l| (l.0 - c.bottom).max(0.0));
    for (y, index) in ends {
        let s = &c.series[index];
        // A line that leaves the plot early is labelled where it stops.
        let end_x = s
            .points
            .iter()
            .rev()
            .find_map(|&(x, v)| visible(v).map(|_| px(x)))
            .unwrap_or(right);
        text(svg, end_x + 8.0, y - overflow + 4.0, "start", INK, s.name);
    }

    if let Some((x, y, label)) = &c.callout
        && *x >= x_min
        && *x <= x_max
    {
        let (cx, cy) = (px(*x), py(*y));
        let _ = write!(
            svg,
            r##"<circle cx="{cx:.1}" cy="{cy:.1}" r="5" fill="{SURFACE}" stroke="{INK}" stroke-width="1.5"/><line x1="{cx:.1}" x2="{cx:.1}" y1="{:.1}" y2="{:.1}" stroke="{INK}" stroke-width="1"/>"##,
            cy - 6.0,
            cy - 58.0
        );
        // Anchored leftwards so it stays clear of the values at today.
        text(svg, cx + 4.0, cy - 64.0, "end", INK, label);
    }

    // Invisible hover targets go last so they sit above everything.
    for s in &c.series {
        for &(x, y) in &s.points {
            if let Some(y) = visible(y) {
                let tip = escape(&format!(
                    "{}: {} at {} {}",
                    s.name,
                    (c.format_y)(y),
                    (c.format_x)(x),
                    c.x_label.unwrap_or("users").to_lowercase()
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
}

fn vram_chart(plan: &Plan) -> Option<String> {
    let p = plan.on_prem.as_ref()?;
    let r = &p.replica;
    let total = f64::from(r.gpus) * p.gpu.vram_gb;
    let kv = f64::from(r.batch.min(r.kv_slots)) * r.kv_gb_per_sequence;
    let overhead = f64::from(r.gpus) * hardware::OVERHEAD_GB;
    let free = (total - r.weights_gb - kv - overhead).max(0.0);
    // One hue from dark to light: parts of one whole.
    let parts = [
        ("Model weights", r.weights_gb, "#e2e2e8"),
        ("KV cache at batch", kv, "#8f8fa0"),
        ("Runtime", overhead, "#5a5a69"),
        ("Free headroom", free, "#23232b"),
    ];
    let mut svg = String::new();
    header(
        &mut svg,
        132.0,
        &format!("{:.0} of {total:.0} GB in use per model copy", total - free),
        &format!("GPU memory, {} x {}", r.gpus, p.gpu.label),
    );
    let mut x = 4.0;
    for (name, gb, color) in parts {
        let width = gb / total * (W - 8.0);
        if width >= 2.0 {
            let tip = escape(&format!("{name}: {gb:.1} GB of {total:.0} GB"));
            let _ = write!(
                svg,
                r#"<rect x="{x:.1}" y="50" width="{:.1}" height="28" rx="2" fill="{color}" data-tip="{tip}"><title>{tip}</title></rect>"#,
                width - 2.0
            );
        }
        x += width;
    }
    // Two columns, so long labels never run off the edge.
    for (k, (name, gb, color)) in parts.into_iter().enumerate() {
        let x = if k % 2 == 0 { 4.0 } else { W / 2.0 };
        let y = if k < 2 { 94.0 } else { 114.0 };
        let _ = write!(
            svg,
            r#"<rect x="{x}" y="{y}" width="10" height="10" rx="2" fill="{color}"/><text x="{}" y="{}" fill="{MUTE}">{name} <tspan fill="{INK}" font-weight="600">{gb:.1} GB</tspan></text>"#,
            x + 16.0,
            y + 9.0
        );
    }
    svg.push_str("</svg>");
    Some(svg)
}

fn document(height: f64, title: &str, subtitle: &str, panels: &[Panel]) -> String {
    let mut svg = String::new();
    header(&mut svg, height, title, subtitle);
    let ends: Vec<String> = panels
        .iter()
        .flat_map(|p| p.series.iter().map(move |s| (p, s)))
        .filter_map(|(p, s)| {
            let first = s.points.iter().find_map(|&(x, y)| Some((x, y?)))?;
            let last = s.points.iter().rev().find_map(|&(x, y)| Some((x, y?)))?;
            Some(format!(
                "{}: {} at {} to {} at {}.",
                s.name,
                (p.format_y)(first.1),
                (p.format_x)(first.0),
                (p.format_y)(last.1),
                (p.format_x)(last.0)
            ))
        })
        .collect();
    let _ = write!(svg, "<desc>{}</desc>", escape(&ends.join(" ")));
    for p in panels {
        panel(&mut svg, p);
    }
    svg.push_str("</svg>");
    svg
}

fn cost_chart(plan: &Plan) -> String {
    let scale = &plan.scale;
    let cheaper = |s: &&super::ScalePoint| s.own_usd.is_some_and(|own| own <= s.api_usd);
    let wins = scale.iter().filter(cheaper).count();
    let crossing = (wins > 0 && wins < scale.len())
        .then(|| scale.iter().find(cheaper))
        .flatten()
        .map(|s| (s.users, s.api_usd));
    let title = match (crossing, wins) {
        (Some((users, _)), _) => {
            format!("Owning gets cheaper from about {} users", count(users))
        }
        (None, 0) => "The API stays cheaper across this range".into(),
        _ => "Owning is cheaper across this range".into(),
    };
    document(
        312.0,
        &title,
        "Monthly cost by number of users (log scale)",
        &[Panel {
            top: 76.0,
            bottom: 268.0,
            series: vec![
                Series {
                    name: "API",
                    color: API_COLOR,
                    dash: true,
                    points: scale.iter().map(|s| (s.users, Some(s.api_usd))).collect(),
                },
                Series {
                    name: "Own GPUs",
                    color: OWN_COLOR,
                    dash: false,
                    points: scale.iter().map(|s| (s.users, s.own_usd)).collect(),
                },
            ],
            marker: Some(plan.inputs.users),
            marker_values: true,
            threshold: None,
            callout: crossing.map(|(x, y)| (x, y, "Break-even".into())),
            log_x: true,
            x_label: Some("Users"),
            format_x: count,
            format_y: money,
        }],
    )
}

fn latency_chart(plan: &Plan) -> String {
    let scale = &plan.scale;
    let limit = plan.inputs.max_ttft_s;
    let holds = scale
        .iter()
        .take_while(|s| s.todays_fleet_ttft_s.is_some_and(|t| t <= limit))
        .last();
    let title = match (&plan.on_prem, holds) {
        (Some(_), Some(last)) if last.users >= scale[scale.len() - 1].users => {
            format!("Today's GPUs stay under {limit}s across this range")
        }
        (Some(_), Some(last)) => format!(
            "Today's GPUs stay under {limit}s up to {} users",
            count(last.users)
        ),
        _ => "Time to first word through the API".into(),
    };
    let mut series = vec![Series {
        name: "API",
        color: API_COLOR,
        dash: true,
        points: scale
            .iter()
            .map(|s| (s.users, Some(plan.api.ttft_p95_s)))
            .collect(),
    }];
    if plan.on_prem.is_some() {
        series.push(Series {
            name: "Own GPUs",
            color: OWN_COLOR,
            dash: false,
            points: scale
                .iter()
                .map(|s| (s.users, s.todays_fleet_ttft_s))
                .collect(),
        });
    }
    document(
        312.0,
        &title,
        "p95 seconds to first word, today's hardware (log x)",
        &[Panel {
            top: 76.0,
            bottom: 268.0,
            series,
            marker: Some(plan.inputs.users),
            marker_values: false,
            threshold: Some((limit, format!("Objective {limit}s"))),
            callout: None,
            log_x: true,
            x_label: Some("Users"),
            format_x: count,
            format_y: seconds,
        }],
    )
}

fn growth_chart(plan: &Plan) -> String {
    let months = plan.inputs.horizon_months;
    let title = match plan.horizon_own_usd {
        Some(own) if plan.inputs.data_must_stay && own > plan.horizon_api_usd => format!(
            "Keeping data in house costs {} more",
            money(own - plan.horizon_api_usd)
        ),
        Some(own) if own < plan.horizon_api_usd => format!(
            "Owning saves {} over {months} months",
            money(plan.horizon_api_usd - own)
        ),
        Some(own) => format!(
            "The API saves {} over {months} months",
            money(own - plan.horizon_api_usd)
        ),
        None => format!("API cost over {months} months"),
    };
    let points = |f: &dyn Fn(&super::Month) -> Option<f64>| {
        plan.growth
            .iter()
            .map(|m| (f64::from(m.month), f(m)))
            .collect()
    };
    document(
        312.0,
        &title,
        &format!(
            "Monthly cost with users growing {:.0}% a month",
            plan.inputs.monthly_growth * 100.0
        ),
        &[Panel {
            top: 62.0,
            bottom: 268.0,
            series: vec![
                Series {
                    name: "API",
                    color: API_COLOR,
                    dash: true,
                    points: points(&|m| Some(m.api_usd)),
                },
                Series {
                    name: "Own GPUs",
                    color: OWN_COLOR,
                    dash: false,
                    points: points(&|m| m.own_usd),
                },
            ],
            marker: None,
            marker_values: false,
            threshold: None,
            callout: None,
            log_x: false,
            x_label: Some("Month"),
            format_x: count,
            format_y: money,
        }],
    )
}

/// Concurrency and the hardware behind it: two measures, two stacked panels.
fn concurrency_chart(plan: &Plan) -> String {
    let scale = &plan.scale;
    let title = match &plan.on_prem {
        Some(p) => format!(
            "{} GPUs answer {:.0} requests at once today",
            p.gpus,
            p.concurrent_requests.ceil()
        ),
        None => format!(
            "{:.0} requests in flight at today's peak",
            plan.api.concurrent_requests.ceil()
        ),
    };
    let panel = |top, bottom, series, x_label| Panel {
        top,
        bottom,
        series,
        marker: Some(plan.inputs.users),
        marker_values: false,
        threshold: None,
        callout: None,
        log_x: true,
        x_label,
        format_x: count,
        format_y: count,
    };
    let in_flight = vec![
        Series {
            name: "API",
            color: API_COLOR,
            dash: true,
            points: scale
                .iter()
                .map(|s| (s.users, Some(s.api_concurrent)))
                .collect(),
        },
        Series {
            name: "Own GPUs",
            color: OWN_COLOR,
            dash: false,
            points: scale.iter().map(|s| (s.users, s.own_concurrent)).collect(),
        },
    ];
    let gpus = vec![Series {
        name: "GPUs",
        color: OWN_COLOR,
        dash: false,
        points: scale
            .iter()
            .map(|s| (s.users, s.gpus.map(f64::from)))
            .collect(),
    }];
    document(
        388.0,
        &title,
        "Requests in flight and GPUs at peak (log x)",
        &[
            panel(76.0, 206.0, in_flight, None),
            panel(250.0, 340.0, gpus, Some("Users")),
        ],
    )
}

pub fn charts(plan: &Plan) -> Vec<Chart> {
    let mut out = vec![
        Chart {
            id: "cost",
            svg: cost_chart(plan),
        },
        Chart {
            id: "latency",
            svg: latency_chart(plan),
        },
        Chart {
            id: "growth",
            svg: growth_chart(plan),
        },
        Chart {
            id: "concurrency",
            svg: concurrency_chart(plan),
        },
    ];
    if let Some(svg) = vram_chart(plan) {
        out.push(Chart { id: "vram", svg });
    }
    out
}
