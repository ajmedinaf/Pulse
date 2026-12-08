use crate::{
    capacity::{Capacity, Verdict},
    engine::Run,
    report::{display, label},
};
use std::fmt::Write as _;

const STYLE: &str = r#"
:root{color-scheme:dark;--bg:#0e151d;--panel:#17222e;--ink:#edf5fb;--mute:#a9bfd2;--line:#364c60;--cyan:#83d7f0;--good:#8bd5ac;--amber:#f6cb86;--bad:#ff9c98}
*{box-sizing:border-box}body{margin:0;background:var(--bg);color:var(--ink);font:1rem/1.6 system-ui,sans-serif}
header,main,footer{max-width:76rem;margin:auto;padding:clamp(1rem,5vw,3rem)}header{padding-bottom:1rem;border-bottom:1px solid var(--line)}
.brand{display:flex;align-items:center;gap:.65rem;letter-spacing:.14em;font:700 1rem ui-monospace,monospace;color:var(--cyan)}
h1{font-size:clamp(2rem,4vw,3rem);line-height:1.15;letter-spacing:-.035em;margin:.7rem 0}h2{font-size:1.2rem;margin:0 0 .65rem}
p{margin:.5rem 0;color:var(--mute)}.origin{color:var(--amber);font:600 .85rem ui-monospace,monospace}
main{padding-top:1.5rem}.grid{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(100%,14rem),1fr));gap:.75rem}
.kpi,section{background:var(--panel);border:1px solid var(--line);border-radius:.5rem;padding:1rem}
.kpi strong{display:block;color:var(--cyan);font:600 1.8rem ui-monospace,monospace}.kpi span,small{color:var(--mute)}
section{margin-top:1rem}.scroll{overflow-x:auto}table{width:100%;border-collapse:collapse;font-variant-numeric:tabular-nums}
th,td{text-align:left;padding:.45rem .6rem;border-bottom:1px solid var(--line);vertical-align:top}
th{color:var(--cyan)}td{overflow-wrap:anywhere}dl{display:grid;grid-template-columns:minmax(7rem,1fr) 3fr;gap:.35rem 1rem}
dt{color:var(--mute)}dd{margin:0;overflow-wrap:anywhere}figure{margin:.5rem 0}figcaption{color:var(--mute);margin-top:.55rem}
.bars{display:grid;grid-template-columns:repeat(var(--n),minmax(2rem,1fr));gap:.3rem;align-items:end;overflow-x:auto}
.bar{text-align:center;font:.76rem ui-monospace,monospace;display:grid;gap:.2rem;align-content:end}.bar i{display:block;background:var(--cyan);border-radius:.15rem .15rem 0 0;min-height:1px}.pass{color:var(--good)}.fail{color:var(--bad)}.na{color:var(--amber)}
summary{cursor:pointer;color:var(--cyan)}a{color:var(--cyan)}:focus-visible{outline:2px solid var(--cyan);outline-offset:.25rem}footer{color:var(--mute)}
"#;
fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
fn start(title: &str, provenance: &str, summary: &str) -> String {
    format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'"><title>{title} / Pulse</title><style>{STYLE}</style></head><body><header><div class="brand"><svg aria-hidden="true" width="30" height="22" viewBox="0 0 30 22"><path d="M1 12h6l4-9 5 16 4-7h9" fill="none" stroke="currentColor" stroke-width="2"/></svg>PULSE / PERFORMANCE ENGINE</div><h1>{title}</h1><p>{summary}</p><p class="origin">{provenance}</p></header><main>"#
    )
}
fn finish(mut s: String) -> String {
    s.push_str("</main><footer>Pulse • Offline report • Client event timing is not token timing.</footer></body></html>\n");
    s
}
fn kpi(out: &mut String, label: &str, value: &str) {
    let _ = write!(
        out,
        r#"<div class="kpi"><span>{label}</span><strong>{value}</strong></div>"#
    );
}
fn bars(out: &mut String, points: &[(String, f64)], caption: &str, unit: &str) {
    if points.is_empty() {
        let _ = write!(out, "<p>{caption}: not available.</p>");
        return;
    }
    let max = points
        .iter()
        .map(|(_, v)| *v)
        .fold(0.0, f64::max)
        .max(f64::MIN_POSITIVE);
    let _ = write!(
        out,
        r#"<figure><div class="bars" style="--n:{}">"#,
        points.len()
    );
    for (x, y) in points {
        let h = (y / max * 100.0).clamp(0.0, 100.0);
        let x = escape(x);
        let _ = write!(
            out,
            r#"<span class="bar" title="{x}: {y:.2} {unit}"><span>{y:.1}</span><i aria-hidden="true" style="height:{h:.0}px"></i><span>{x}</span></span>"#
        );
    }
    let _ = write!(
        out,
        "</div><figcaption>{caption} ({unit}).</figcaption></figure>"
    );
}

pub fn run_html(run: &Run) -> String {
    let s = &run.scenario;
    let m = &run.metrics;
    let arrival = run.arrival_observation.as_ref();
    let service_label = if run.open_loop.is_some() {
        "Dispatched service"
    } else {
        "End-to-end"
    };
    let mut out = start(
        "Inference run",
        label(run.provenance),
        &format!(
            "{:?} / {} • Concurrency {}",
            s.backend,
            escape(&s.model),
            s.concurrency
        ),
    );
    out.push_str(r#"<div class="grid" aria-label="Executive summary">"#);
    kpi(
        &mut out,
        "Successful requests / s",
        &format!("{:.2}", m.fulfilled_requests_per_second),
    );
    kpi(
        &mut out,
        if arrival.is_some() {
            "Arrival to completion p95 (ms)"
        } else if run.open_loop.is_some() {
            "Dispatched service p95 (ms)"
        } else {
            "End-to-end p95 (ms)"
        },
        &display(if let Some(a) = arrival {
            a.successful_arrival_to_completion_ms
                .as_ref()
                .map(|p| p.p95)
        } else {
            m.latency_ms.as_ref().map(|p| p.p95)
        }),
    );
    kpi(
        &mut out,
        "First content p95 (ms)",
        &display(m.first_content_ms.as_ref().map(|p| p.p95)),
    );
    kpi(
        &mut out,
        "Errors (%)",
        &display(m.error_rate.map(|r| r * 100.0)),
    );
    out.push_str("</div><section><h2>Latency distribution</h2>");
    let ok: Vec<_> = run
        .requests
        .iter()
        .filter(|s| s.fault.is_none() && s.elapsed_ms >= 0.0)
        .map(|s| s.elapsed_ms)
        .collect();
    if let Some(max) = ok.iter().copied().max_by(f64::total_cmp) {
        let step = (max / 10.0).max(0.01);
        let mut count = [0u32; 10];
        for v in ok {
            count[((v / step).floor() as usize).min(9)] += 1;
        }
        let data: Vec<_> = count
            .iter()
            .enumerate()
            .map(|(i, x)| (format!("<{:.1}ms", step * (i + 1) as f64), f64::from(*x)))
            .collect();
        bars(&mut out, &data, service_label, "requests");
    } else {
        out.push_str("<p>No successful requests to plot.</p>");
    }
    out.push_str(r#"<div class="scroll"><table><caption>Percentiles in milliseconds</caption><thead><tr><th>Observation</th><th>N</th><th>P50</th><th>P90</th><th>P95</th><th>P99</th></tr></thead><tbody>"#);
    for (name, p) in [
        (service_label, m.latency_ms.as_ref()),
        (
            "Arrival to completion (successful)",
            arrival.and_then(|a| a.successful_arrival_to_completion_ms.as_ref()),
        ),
        (
            "Scheduler lag (observed)",
            arrival.and_then(|a| a.scheduling_lag_ms.as_ref()),
        ),
        (
            "Client queue (dispatched)",
            arrival.and_then(|a| a.admitted_queue_ms.as_ref()),
        ),
        ("First content after dispatch", m.first_content_ms.as_ref()),
        ("Content event gap", m.content_event_gap_ms.as_ref()),
    ] {
        if let Some(p) = p {
            let _ = write!(
                out,
                "<tr><th scope=\"row\">{name}</th><td>{}</td><td>{:.2}</td><td>{:.2}</td><td>{:.2}</td><td>{:.2}</td></tr>",
                p.count, p.p50, p.p90, p.p95, p.p99
            );
        }
    }
    let _ = write!(
        out,
        "</tbody></table></div></section><section><h2>Experiment</h2><dl><dt>Started</dt><dd>{}</dd><dt>Model</dt><dd>{}</dd><dt>Endpoint</dt><dd>{}</dd><dt>Timing</dt><dd>{:.2} s measured; {} warm-up success / {} failed</dd><dt>Requests</dt><dd>{} planned / {} successful / {} failed / {} cancelled / {} not started</dd><dt>Workload</dt><dd>{} prompts, {}-{} bytes, fingerprint {}</dd><dt>Generation</dt><dd>{} output token limit; temperature {}; seed {:?}; timeout {} ms</dd><dt>Token usage</dt><dd>{} output tokens/s; {} successful requests reported output tokens</dd></dl></section>",
        escape(&run.started_utc),
        escape(&s.model),
        escape(&s.endpoint),
        run.elapsed_ms / 1000.,
        run.warmup_completed,
        run.warmup_failed,
        s.requests,
        run.succeeded,
        run.failed,
        run.cancelled,
        run.not_started,
        run.workload.prompts,
        run.workload.min_utf8_bytes,
        run.workload.max_utf8_bytes,
        escape(&run.workload.fingerprint_fnv1a64),
        s.max_tokens,
        s.temperature,
        s.seed,
        s.timeout_ms,
        display(m.successful_output_tokens_per_second),
        m.successful_with_output_usage
    );
    out.push_str("<section><h2>Reproducibility fingerprint</h2>");
    if let Some(f) = &run.fingerprint {
        let _ = write!(
            out,
            "<dl><dt>Configuration</dt><dd><code>{}</code></dd><dt>Client</dt><dd>{} / {} / {}</dd><dt>Build</dt><dd>Pulse {} / {}</dd><dt>Measurement method</dt><dd>{}</dd></dl>",
            escape(&f.config_fnv1a64),
            escape(&f.os),
            escape(&f.arch),
            escape(&f.execution_mode),
            escape(&run.pulse_version),
            escape(f.build_commit.as_deref().unwrap_or("Unknown")),
            f.method_version
        );
        out.push_str("<h3>Operator-declared context</h3><dl>");
        let d = &f.operator_declared;
        for (key, value) in [
            ("CPU", &d.cpu),
            ("GPU", &d.gpu),
            ("RAM", &d.ram),
            ("Backend version", &d.backend_version),
            ("Model revision", &d.model_revision),
            ("Quantization", &d.quantization),
            ("Runtime", &d.runtime),
        ] {
            let _ = write!(
                out,
                "<dt>{key}</dt><dd>{}</dd>",
                escape(value.as_deref().unwrap_or("Unknown"))
            );
        }
        out.push_str("</dl><p>A matching fingerprint does not attest identical conditions.</p>");
    } else {
        out.push_str("<p>Unavailable in this saved result.</p>");
    }
    out.push_str("</section>");
    let validity = crate::validity::validate_run(run);
    render_validity(&mut out, &validity);
    let mut errors = std::collections::BTreeMap::new();
    for sample in &run.requests {
        if let Some(fault) = &sample.fault {
            *errors.entry(fault.to_string()).or_insert(0usize) += 1;
        }
    }
    if let Some(o) = &run.open_loop {
        let _ = write!(
            out,
            "<section><h2>Offered load</h2><dl><dt>Configured rate</dt><dd>{:.2} arrivals/s</dd><dt>Offered</dt><dd>{}</dd><dt>Dispatched</dt><dd>{}</dd><dt>Queue rejected</dt><dd>{}</dd><dt>Abandoned</dt><dd>{}</dd><dt>Queue capacity</dt><dd>{}</dd></dl></section>",
            o.config.requests_per_second,
            o.offered,
            run.started,
            o.rejected.len(),
            o.abandoned_before_dispatch,
            o.config.queue
        );
    }
    out.push_str("<section><h2>Outcomes &amp; methodology</h2>");
    if !errors.is_empty() {
        out.push_str("<ul>");
        for (fault, n) in errors {
            let _ = write!(out, "<li>{}: {n}</li>", escape(&fault));
        }
        out.push_str("</ul>");
    } else {
        out.push_str("<p>No errors observed.</p>");
    }
    out.push_str("<details><summary>Measurement limits</summary><ul>");
    for note in &run.limitations {
        let _ = write!(out, "<li>{}</li>", escape(note));
    }
    out.push_str("</ul></details></section>");
    finish(out)
}

fn render_validity(out: &mut String, v: &crate::validity::Validation) {
    let _ = write!(
        out,
        "<section><h2>Experimental validity</h2><p>Measurement: <strong>{}</strong> · Evidence: <strong>{}</strong> · Recommendation: <strong>{}</strong></p><ul>",
        v.measurement.label(),
        v.evidence.label(),
        v.recommendation.label()
    );
    for f in &v.findings {
        let _ = write!(
            out,
            "<li><strong>{}</strong> <code>{}</code>: {}. {} <em>{}</em> {}</li>",
            f.status.label(),
            escape(f.id),
            escape(&f.evidence),
            escape(f.explanation),
            escape(f.consequence),
            escape(f.corrective_action)
        );
    }
    out.push_str("</ul></section>");
}

pub fn capacity_html(c: &Capacity) -> String {
    let mut out = start(
        "Capacity study",
        label(c.provenance),
        &format!(
            "{:?} / {} • closed-loop concurrency sweep",
            c.backend,
            escape(&c.model)
        ),
    );
    let level = |n: Option<usize>| n.map_or_else(|| "None".into(), |n| format!("c={n}"));
    out.push_str(r#"<div class="grid" aria-label="Executive summary">"#);
    kpi(
        &mut out,
        "Recommended among tested levels",
        &level(crate::capacity::recommend(&c.points, c.objectives, c.interrupted).0),
    );
    kpi(
        &mut out,
        "Peak observed throughput",
        &level(c.best_throughput),
    );
    kpi(&mut out, "Peak observed goodput", &level(c.best_goodput));
    kpi(&mut out, "First SLO failure", &level(c.first_failure));
    out.push_str("</div>");
    render_validity(&mut out, &crate::validity::validate_capacity(c));
    out.push_str("<section><h2>Observed client load</h2><div class=\"scroll\"><table><thead><tr><th>Configured</th><th>Observed peak</th><th>Dispatched / planned</th><th>Full load repeats</th></tr></thead><tbody>");
    for p in &c.points {
        if let Some(q) = p.coverage {
            let _ = write!(
                out,
                "<tr><th scope=\"row\">{}</th><td>{}–{}</td><td>{}/{}</td><td>{}/{}</td></tr>",
                p.concurrency,
                q.peak_min,
                q.peak_max,
                q.dispatched,
                q.scheduled,
                q.full_load_repeats,
                q.expected
            );
        } else {
            let _ = write!(
                out,
                "<tr><th scope=\"row\">{}</th><td colspan=\"3\">Unknown (legacy summary)</td></tr>",
                p.concurrency
            );
        }
    }
    out.push_str("</tbody></table></div></section><section><h2>Throughput and latency</h2>");
    let rates: Vec<_> = c
        .points
        .iter()
        .map(|p| (format!("c={}", p.concurrency), p.successful_per_second))
        .collect();
    let latencies: Vec<_> = c
        .points
        .iter()
        .filter_map(|p| Some((format!("c={}", p.concurrency), p.latency_p95_ms?)))
        .collect();
    bars(
        &mut out,
        &rates,
        "Successful throughput across tested concurrency",
        "requests/s",
    );
    let goodput: Vec<_> = c
        .points
        .iter()
        .filter_map(|p| Some((format!("c={}", p.concurrency), p.slo.goodput?)))
        .collect();
    bars(
        &mut out,
        &goodput,
        "Goodput across tested concurrency",
        "requests/s meeting latency objectives",
    );
    bars(
        &mut out,
        &latencies,
        "Successful end-to-end p95 across tested concurrency",
        "ms",
    );
    capacity_saturation(&mut out, c);
    out.push_str(r#"</section><section><h2>Service objectives</h2><div class="scroll"><table><caption>Observed load points</caption><thead><tr><th>C</th><th>Req/s</th><th>Gain / doubling (%)</th><th>P95 ms</th><th>Goodput</th><th>Compliant</th><th>Error %</th><th>Verdict</th></tr></thead><tbody>"#);
    for p in &c.points {
        let (tag, name) = match p.slo.verdict {
            Verdict::Pass => ("pass", "Pass"),
            Verdict::Fail => ("fail", "Fail"),
            Verdict::NotEvaluable => ("na", "Not evaluable"),
        };
        let _ = write!(
            out,
            r#"<tr><th scope="row">{}</th><td>{:.2}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td class="{tag}">{name}</td></tr>"#,
            p.concurrency,
            p.successful_per_second,
            display(p.marginal_throughput_gain_per_doubling.map(|x| x * 100.0)),
            display(p.latency_p95_ms),
            display(p.slo.goodput),
            p.slo.compliance.map_or_else(
                || "n/a".into(),
                |r| format!("{}/{} ({:.0}%)", p.slo.compliant, p.slo.settled, r * 100.)
            ),
            display(p.error_rate.map(|r| r * 100.))
        );
        for reason in &p.slo.reasons {
            let _ = write!(
                out,
                "<tr><td colspan=\"8\"><small>c={}: {}</small></td></tr>",
                p.concurrency,
                escape(reason)
            );
        }
    }
    let _ = write!(
        out,
        "</tbody></table></div><p>End-to-end ceiling: {} ms; first-content ceiling: {} ms; error ceiling: {}%; throughput floor: {} req/s.</p></section><section><h2>Method and limits</h2><p>{} full repeat(s). For repeated points, the displayed rates and p95 are medians of run-level results; all repeats must pass to recommend a level. Compliant counts are summed.</p><p>Warm-up is excluded. A closed-loop sweep cannot characterize an independent offered arrival rate. Goodput excludes failed or noncompliant requests. An absent measurement cannot pass its objective. This recommendation covers tested points only and does not guarantee production capacity.</p>{}</section>",
        display(c.objectives.max_end_to_end_ms),
        display(c.objectives.max_first_content_ms),
        display(c.objectives.max_error_rate.map(|r| r * 100.)),
        display(c.objectives.min_requests_per_second),
        c.repeats,
        if c.interrupted {
            "<p>Interrupted study; no recommendation issued.</p>"
        } else {
            ""
        }
    );
    capacity_uncertainty(&mut out, c);
    finish(out)
}

fn capacity_uncertainty(out: &mut String, c: &Capacity) {
    if !c
        .points
        .iter()
        .any(|point| point.repeat_statistics.is_some())
    {
        out.push_str("<section><h2>Uncertainty</h2><p>Insufficient evidence: this report predates run-level statistics.</p></section>");
        return;
    }
    out.push_str(r#"<section><h2>Uncertainty across runs</h2><p>One observation per completed repeat. Intervals estimate the mean and are conditional on independence; they are not pairwise tests or regression gates. “CV” is sample standard deviation divided by the mean.</p><details open><summary>Run-level statistics</summary><div class="scroll"><table><caption>Repeat summaries; confidence intervals use a percentile bootstrap</caption><thead><tr><th scope="col">C</th><th scope="col">Metric</th><th scope="col">N</th><th scope="col">Mean</th><th scope="col">Median</th><th scope="col">SD</th><th scope="col">CV</th><th scope="col">95% confidence interval</th></tr></thead><tbody>"#);
    for p in &c.points {
        let Some(s) = &p.repeat_statistics else {
            continue;
        };
        for (metric, x) in [
            ("Throughput (req/s)", &s.throughput),
            ("Goodput (req/s)", &s.goodput),
            ("Output throughput (tokens/s)", &s.output_tokens_per_second),
            ("End-to-end P95 (ms)", &s.latency_p95_ms),
            ("First-content P95 (ms)", &s.first_content_p95_ms),
            ("Error rate (fraction)", &s.error_rate),
            ("SLO compliance (fraction)", &s.slo_compliance),
        ] {
            let interval = x.confidence95.as_ref().map_or_else(
                || x.evidence.label().into(),
                |i| {
                    format!(
                        "{:.3} to {:.3} (seed {}, {} draws)",
                        i.lower, i.upper, i.seed, i.resamples
                    )
                },
            );
            let cv = x
                .coefficient_of_variation
                .map_or_else(|| "n/a".into(), |v| format!("{:.2}%", v * 100.0));
            let _ = write!(
                out,
                r#"<tr><td>{}</td><th scope="row">{metric}</th><td>{}/{}</td><td>{}</td><td>{}</td><td>{}</td><td>{cv}</td><td>{interval}</td></tr>"#,
                p.concurrency,
                x.n,
                x.expected,
                display(x.mean),
                display(x.median),
                display(x.sample_stddev)
            );
        }
    }
    out.push_str("</tbody></table></div></details></section>");
}

fn capacity_saturation(out: &mut String, c: &Capacity) {
    use crate::capacity::SaturationOutcome;
    let Some(saturation) = c.saturation else {
        return;
    };
    let status = match saturation.outcome {
        SaturationOutcome::Observed { concurrency } => format!(
            "Observed throughput plateau from c={concurrency}; this does not establish a hardware cause."
        ),
        SaturationOutcome::Indeterminate { reason } => {
            format!("Saturation indeterminate: {}.", reason.detail())
        }
    };
    let _ = write!(
        out,
        "<p>{status} Plateau threshold: {:.1}% throughput gain per doubling of concurrency.</p>",
        saturation.threshold_fraction_per_doubling * 100.0
    );
    out.push_str("<p>The recommendation maximizes median goodput among tested levels passing every repeat (or median successful throughput if no request-level latency objective was configured). Ties prefer lower concurrency. Saturation is reported separately and never overrides SLO-based selection.</p>");
}
