//! Text, Markdown, JSON and standalone HTML renderings of a plan.

use super::{Inputs, Plan, chart, presets};
use std::fmt::Write as _;

pub fn money(v: f64) -> String {
    if v >= 1e6 {
        format!("${:.1}M", v / 1e6)
    } else if v >= 10_000.0 {
        format!("${:.0}k", v / 1e3)
    } else if v >= 1_000.0 {
        format!("${:.1}k", v / 1e3)
    } else {
        format!("${v:.0}")
    }
}

/// The CLI command that reproduces a plan, starting from the closest scenario.
pub fn command_line(i: &Inputs) -> String {
    let fields = |i: &Inputs| match serde_json::to_value(i) {
        Ok(serde_json::Value::Object(map)) => map,
        _ => serde_json::Map::new(),
    };
    let mine = fields(i);
    let changes = |base: &Inputs| {
        let base = fields(base);
        mine.iter()
            .filter(|(key, value)| base.get(*key) != Some(value))
            .map(|(key, value)| {
                let raw = value
                    .as_str()
                    .map_or_else(|| value.to_string(), str::to_owned);
                format!(" --set {key}={}", raw.trim_end_matches(".0"))
            })
            .collect::<Vec<_>>()
    };
    let mut best = ("pulse plan".to_owned(), changes(&Inputs::default()));
    for preset in presets::presets() {
        let diff = changes(&preset.inputs);
        if diff.len() < best.1.len() {
            best = (format!("pulse plan --scenario {}", preset.id), diff);
        }
    }
    best.0 + &best.1.concat()
}

/// Side-by-side rows: metric, hosted API, own GPUs.
pub fn comparison(p: &Plan) -> Vec<[String; 3]> {
    let own = p.on_prem.as_ref();
    let na = || "n/a".to_owned();
    let of = |f: &dyn Fn(&super::OwnPlan) -> String| own.map_or_else(na, f);
    let months = p.inputs.horizon_months;
    vec![
        [
            "Monthly cost today".into(),
            money(p.api.monthly_usd),
            of(&|o| money(o.cost.total_usd)),
        ],
        [
            format!("Total over {months} months"),
            money(p.horizon_api_usd),
            p.horizon_own_usd.map_or_else(na, money),
        ],
        [
            "Upfront hardware".into(),
            money(0.0),
            of(&|o| money(o.cost.capex_usd)),
        ],
        [
            "First word, p95".into(),
            format!("{:.2}s", p.api.ttft_p95_s),
            of(&|o| format!("{:.2}s", o.ttft_p95_s)),
        ],
        [
            "Full answer".into(),
            format!("{:.1}s", p.api.end_to_end_s),
            of(&|o| format!("{:.1}s", o.end_to_end_s)),
        ],
        [
            "Requests in flight at peak".into(),
            format!("{:.0}", p.api.concurrent_requests.ceil()),
            of(&|o| format!("{:.0}", o.concurrent_requests.ceil())),
        ],
        [
            "Hardware".into(),
            p.api.tier.label.into(),
            of(&|o| format!("{} x {}", o.gpus, o.gpu.label)),
        ],
        [
            "Users supported as sized".into(),
            "provider quota".into(),
            of(&|o| chart::count(o.users_supported)),
        ],
    ]
}

/// The arithmetic behind the numbers, with the actual values substituted.
pub fn workings(p: &Plan) -> Vec<String> {
    let i = &p.inputs;
    let d = &p.demand;
    let t = &p.api.tier;
    let mut out = vec![
        format!(
            "Peak requests/s = {} users x {} active x {} requests / ({} h x 3600) x {} peak = {:.3}",
            i.users,
            i.active_share,
            i.requests_per_user_day,
            i.active_hours,
            i.peak_factor,
            d.peak_rps
        ),
        format!(
            "API per month = {:.1}M input x ${} + {:.1}M output x ${} = {}",
            d.input_tokens_month / 1e6,
            t.input_usd_per_m,
            d.output_tokens_month / 1e6,
            t.output_usd_per_m,
            money(p.api.monthly_usd)
        ),
    ];
    if let Some(o) = &p.on_prem {
        let r = &o.replica;
        out.extend([
            format!(
                "Weights = {}B parameters x {} bytes = {:.1} GB",
                i.model.spec().params_billion,
                i.quant.bytes_per_param(),
                r.weights_gb
            ),
            format!(
                "KV cache per request = {:.0} KB/token x {} tokens = {:.3} GB",
                super::hardware::kv_bytes_per_token(i) / 1e3,
                i.input_tokens + i.output_tokens,
                r.kv_gb_per_sequence
            ),
            format!(
                "Batch {} streams {:.0} tokens/s each = {:.0} tokens/s per copy; prompts read at {:.0} tokens/s",
                r.batch,
                r.stream_tokens_per_s(),
                r.decode_tokens_per_s,
                r.prefill_tokens_per_s
            ),
            format!(
                "Copies = {:.3} peak req/s / {:.3} req/s per copy at {:.0}% target load = {} serving, {} deployed",
                d.peak_rps,
                r.requests_per_s,
                i.target_utilization * 100.0,
                o.serving_replicas,
                o.replicas
            ),
            format!(
                "Own per month = {} hardware/{} months + {} power + {} operations = {}",
                money(o.cost.capex_usd),
                i.amortization_months,
                money(o.cost.power_usd),
                money(o.cost.operations_usd),
                money(o.cost.total_usd)
            ),
        ]);
    }
    out
}

pub fn text(p: &Plan) -> String {
    let mut s = format!("{}\n\n", p.headline.to_uppercase());
    for r in &p.reasons {
        let _ = writeln!(s, "  {r}");
    }
    let _ = writeln!(s, "\n{:<28} {:>24} {:>24}", "", "Hosted API", "Own GPUs");
    for [a, b, c] in comparison(p) {
        let _ = writeln!(s, "{a:<28} {b:>24} {c:>24}");
    }
    if let Some(c) = p.caveat {
        let _ = writeln!(s, "\n{c}");
    }
    if let Some(u) = p.break_even_users {
        let _ = writeln!(
            s,
            "\nOwning breaks even at about {} users.",
            chart::count(u)
        );
    }
    if !p.bottlenecks.is_empty() {
        s.push_str("\nBottlenecks\n");
        for b in &p.bottlenecks {
            let _ = writeln!(s, "  - {b}");
        }
    }
    s.push_str("\nCalculations\n");
    for w in workings(p) {
        let _ = writeln!(s, "  {w}");
    }
    s.push_str("\nPlanning estimates from editable assumptions, not quotes or benchmarks.\n");
    s
}

pub fn markdown(p: &Plan) -> String {
    let mut s = format!("# LLM capacity plan: {}\n\n", p.headline);
    for r in &p.reasons {
        let _ = writeln!(s, "- {r}");
    }
    s.push_str("\n| | Hosted API | Own GPUs |\n|---|---:|---:|\n");
    for [a, b, c] in comparison(p) {
        let _ = writeln!(s, "| {a} | {b} | {c} |");
    }
    if let Some(c) = p.caveat {
        let _ = writeln!(s, "\n> {c}");
    }
    if let Some(u) = p.break_even_users {
        let _ = writeln!(
            s,
            "\nOwning breaks even at about **{} users**.",
            chart::count(u)
        );
    }
    s.push_str("\n## Bottlenecks\n\n");
    for b in &p.bottlenecks {
        let _ = writeln!(s, "- {b}");
    }
    s.push_str("\n## Calculations\n\n");
    for w in workings(p) {
        let _ = writeln!(s, "- {w}");
    }
    s.push_str("\n## Growth\n\n| Month | Users | Peak req/s | API | Own GPUs | GPUs |\n|---:|---:|---:|---:|---:|---:|\n");
    for m in &p.growth {
        if m.month == 1 || m.month % 6 == 0 || m.month == p.inputs.horizon_months {
            let _ = writeln!(
                s,
                "| {} | {:.0} | {:.2} | {} | {} | {} |",
                m.month,
                m.users,
                m.peak_rps,
                money(m.api_usd),
                m.own_usd.map_or("n/a".into(), money),
                m.gpus.map_or("n/a".into(), |g| g.to_string())
            );
        }
    }
    let _ = write!(
        s,
        "\n## Inputs\n\n```json\n{}\n```\n\nReproduce: `{}`\n\nPlanning estimates from editable assumptions, not quotes or benchmarks.\n",
        serde_json::to_string_pretty(&p.inputs).unwrap_or_default(),
        command_line(&p.inputs)
    );
    s
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// A self-contained report: no scripts, no external assets.
pub fn html(p: &Plan) -> String {
    let mut s = String::from(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"color-scheme\" content=\"dark\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'\"><title>LLM capacity plan / Pulse</title><style>body{font:15px/1.65 'Plus Jakarta Sans',Inter,system-ui,sans-serif;color:#f4f4f6;background:#0b0b0f;max-width:680px;margin:56px auto;padding:0 24px}h1,h2{font-weight:700;letter-spacing:-.02em}h1{font-size:34px;line-height:1.15;letter-spacing:-.01em}h2{font-size:21px;margin-top:40px}table{width:100%;border-collapse:collapse;font-variant-numeric:tabular-nums}td,th{padding:6px;border-bottom:1px solid #26262e;text-align:right}td:first-child{text-align:left}svg{display:block;width:100%;height:auto;margin:32px 0}small{color:#a1a1ab}</style></head><body>",
    );
    let _ = write!(s, "<h1>{}</h1><ul>", escape(&p.headline));
    for r in &p.reasons {
        let _ = write!(s, "<li>{}</li>", escape(r));
    }
    s.push_str("</ul><table><tr><th></th><th>Hosted API</th><th>Own GPUs</th></tr>");
    for [a, b, c] in comparison(p) {
        let _ = write!(
            s,
            "<tr><td>{}</td><td>{}</td><td>{}</td></tr>",
            escape(&a),
            escape(&b),
            escape(&c)
        );
    }
    s.push_str("</table>");
    if let Some(c) = p.caveat {
        let _ = write!(s, "<p><small>{}</small></p>", escape(c));
    }
    for c in chart::charts(p) {
        s.push_str(&c.svg);
    }
    for (title, lines) in [
        ("Bottlenecks", p.bottlenecks.clone()),
        ("Calculations", workings(p)),
    ] {
        let _ = write!(s, "<h2>{title}</h2><ul>");
        for l in lines {
            let _ = write!(s, "<li>{}</li>", escape(&l));
        }
        s.push_str("</ul>");
    }
    let _ = writeln!(
        s,
        "<h2>Reproduce</h2><p><code>{}</code></p><p><small>Planning estimates from editable assumptions, not quotes or benchmarks.</small></p></body></html>",
        escape(&command_line(&p.inputs))
    );
    s
}
