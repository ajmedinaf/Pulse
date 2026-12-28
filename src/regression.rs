use crate::{
    capacity::Slo,
    engine::{Provenance, Run},
};

pub fn methodological_differences(a: &Run, b: &Run) -> Vec<&'static str> {
    let x = &a.scenario;
    let y = &b.scenario;
    let mut notes = Vec::new();
    if a.open_loop.as_ref().map(|p| p.config) != b.open_loop.as_ref().map(|p| p.config) {
        notes.push("Offered workload schedule differs.");
    }
    if a.interrupted || b.interrupted {
        notes.push("At least one run was interrupted.");
    }
    if a.provenance != b.provenance {
        notes.push("Provenance differs.");
    }
    if x.backend != y.backend || x.model != y.model {
        notes.push("Backend or model identifier differs.");
    }
    if a.provenance == Provenance::MeasuredEndpoint && x.endpoint != y.endpoint {
        notes.push("Endpoint differs.");
    }
    if x.requests != y.requests || x.warmup != y.warmup || x.concurrency != y.concurrency {
        notes.push("Request count, warm-up or concurrency differs.");
    }
    if x.seed != y.seed
        || x.max_tokens != y.max_tokens
        || x.temperature != y.temperature
        || x.timeout_ms != y.timeout_ms
        || x.include_usage != y.include_usage
    {
        notes.push("Generation, timeout or usage parameters differ.");
    }
    if a.workload.fingerprint_fnv1a64 != b.workload.fingerprint_fnv1a64 {
        notes.push("Workload differs.");
    }
    if a.fixture
        .as_ref()
        .map(|f| (&f.behavior, f.first_ms, f.gap_ms, f.slots))
        != b.fixture
            .as_ref()
            .map(|f| (&f.behavior, f.first_ms, f.gap_ms, f.slots))
    {
        notes.push("Fixture parameters differ.");
    }
    if a.warmup_failed != 0 || b.warmup_failed != 0 {
        notes.push("At least one warm-up request failed.");
    }
    if let (Some(x), Some(y)) = (&a.fingerprint, &b.fingerprint)
        && (x.method_version, &x.os, &x.arch) != (y.method_version, &y.os, &y.arch)
    {
        notes.push("Measurement method or client platform differs.");
    }
    if a.open_loop.is_none() && b.open_loop.is_none() {
        for run in [a, b] {
            if run.provenance == Provenance::MeasuredEndpoint
                && crate::validity::observed_peak(run)
                    .is_none_or(|peak| peak < run.scenario.concurrency)
            {
                notes.push("Measured closed-loop target load is not verified.");
                break;
            }
        }
    }
    if let (Some(a), Some(b)) = (&a.fingerprint, &b.fingerprint) {
        let (x, y) = (&a.operator_declared, &b.operator_declared);
        if [
            (&x.cpu, &y.cpu),
            (&x.gpu, &y.gpu),
            (&x.ram, &y.ram),
            (&x.backend_version, &y.backend_version),
            (&x.model_revision, &y.model_revision),
            (&x.quantization, &y.quantization),
            (&x.runtime, &y.runtime),
        ]
        .iter()
        .any(|(x, y)| x.as_ref().zip(y.as_ref()).is_some_and(|(x, y)| x != y))
        {
            notes.push(
                "Known environment declarations conflict; treat this as a descriptive comparison.",
            );
        }
    }
    notes
}

#[derive(Clone, Copy, Debug)]
pub struct Thresholds {
    pub relative_percent: f64,
    pub latency_ms: f64,
    pub rate: f64,
    pub error_points: f64,
}
impl Thresholds {
    pub fn valid(self) -> bool {
        [
            self.relative_percent,
            self.latency_ms,
            self.rate,
            self.error_points,
        ]
        .into_iter()
        .all(|n| n.is_finite() && n >= 0.0)
    }
}
#[derive(Debug)]
pub struct Gate {
    pub breaches: Vec<&'static str>,
    pub unavailable: Vec<&'static str>,
}
pub fn gate(a: &Run, b: &Run, t: Thresholds, slo: Option<Slo>) -> Gate {
    let mut out = Gate {
        breaches: Vec::new(),
        unavailable: Vec::new(),
    };
    if crate::validity::measurement_issue(a).is_some()
        || crate::validity::measurement_issue(b).is_some()
    {
        out.unavailable
            .push("reported observations do not pass integrity checks");
        return out;
    }
    let p95 = |p: &Option<crate::metrics::Percentiles>| p.as_ref().map(|p| p.p95);
    let am = &a.metrics;
    let bm = &b.metrics;
    let mut metric =
        |name, left: Option<f64>, right: Option<f64>, higher_is_bad, absolute: f64| match left
            .zip(right)
        {
            Some((x, y)) => {
                let change = if higher_is_bad { y - x } else { x - y };
                if change > absolute.max(x.abs() * t.relative_percent / 100.0) {
                    out.breaches.push(name);
                }
            }
            None => out.unavailable.push(name),
        };
    metric(
        if a.open_loop.is_some() {
            "dispatched-service p95"
        } else {
            "end-to-end p95"
        },
        p95(&am.latency_ms),
        p95(&bm.latency_ms),
        true,
        t.latency_ms,
    );
    metric(
        "first-content p95",
        p95(&am.first_content_ms),
        p95(&bm.first_content_ms),
        true,
        t.latency_ms,
    );
    metric(
        "successful requests/s",
        Some(am.fulfilled_requests_per_second),
        Some(bm.fulfilled_requests_per_second),
        false,
        t.rate,
    );
    if am.successful_output_tokens_per_second.is_some()
        || bm.successful_output_tokens_per_second.is_some()
    {
        metric(
            "successful output tokens/s",
            am.successful_output_tokens_per_second,
            bm.successful_output_tokens_per_second,
            false,
            t.rate,
        );
    }
    if let (Some(x), Some(y)) = (&a.open_loop, &b.open_loop) {
        let arrival_p95 = |r: &Run| {
            crate::fingerprint::ArrivalObservation::from_run(r)
                .and_then(|o| o.successful_arrival_to_completion_ms)
                .filter(|p| p.count as usize == r.succeeded)
                .map(|p| p.p95)
        };
        metric(
            "arrival-to-completion p95",
            arrival_p95(a),
            arrival_p95(b),
            true,
            t.latency_ms,
        );
        let ratio = |rejects: usize, offered: usize| {
            (offered > 0).then_some(rejects as f64 * 100.0 / offered as f64)
        };
        metric(
            "queue rejection rate (points)",
            ratio(x.rejected.len(), x.offered),
            ratio(y.rejected.len(), y.offered),
            true,
            t.error_points,
        );
    }
    metric(
        "error rate (points)",
        am.error_rate.map(|r| r * 100.0),
        bm.error_rate.map(|r| r * 100.0),
        true,
        t.error_points,
    );
    if let Some(slo) = slo {
        let baseline = slo.evaluate(a);
        let candidate = slo.evaluate(b);
        if slo.has_request_limits() {
            metric(
                "goodput",
                baseline.goodput,
                candidate.goodput,
                false,
                t.rate,
            );
        }
        match candidate.verdict {
            crate::capacity::Verdict::Fail => out.breaches.push("candidate SLO"),
            crate::capacity::Verdict::NotEvaluable => out.unavailable.push("candidate SLO"),
            _ => {}
        }
    }
    out
}
