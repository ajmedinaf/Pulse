//! Deterministic evidence checks. Findings are not a quality score.
use crate::{capacity::Capacity, engine::Run, metrics::nearest_rank};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Pass,
    Warning,
    Fail,
    Unknown,
    NotApplicable,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pass => "PASS",
            Self::Warning => "WARNING",
            Self::Fail => "FAIL",
            Self::Unknown => "UNKNOWN",
            Self::NotApplicable => "NOT APPLICABLE",
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Finding {
    pub id: &'static str,
    pub status: Status,
    pub evidence: String,
    pub explanation: &'static str,
    pub consequence: &'static str,
    pub corrective_action: &'static str,
}

#[derive(Clone, Debug, Serialize)]
pub struct Validation {
    pub measurement: Status,
    pub evidence: Status,
    pub recommendation: Status,
    pub findings: Vec<Finding>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Coverage {
    pub scheduled: usize,
    pub dispatched: usize,
    pub peak_min: usize,
    pub peak_max: usize,
    pub complete: usize,
    pub expected: usize,
    pub full_load_repeats: usize,
}

impl Coverage {
    pub fn from_runs<'a>(runs: impl IntoIterator<Item = &'a Run>, expected: usize) -> Self {
        let mut c = Self {
            expected,
            ..Self::default()
        };
        let mut min = None::<usize>;
        for run in runs {
            c.scheduled += run.scenario.requests;
            c.dispatched += run.started;
            let peak = observed_peak(run).unwrap_or(0);
            min = Some(min.map_or(peak, |m| m.min(peak)));
            c.peak_max = c.peak_max.max(peak);
            if complete(run) && measurement_issue(run).is_none() {
                c.complete += 1;
                if run.open_loop.is_none() && peak >= run.scenario.concurrency {
                    c.full_load_repeats += 1;
                }
            }
        }
        c.peak_min = min.unwrap_or(0);
        c
    }

    pub fn eligible(self) -> bool {
        self.expected > 0
            && self.complete == self.expected
            && self.full_load_repeats == self.expected
    }
}

fn complete(run: &Run) -> bool {
    !run.interrupted
        && run.cancelled == 0
        && run.warmup_failed == 0
        && run.warmup_completed == run.scenario.warmup
        && run
            .open_loop
            .as_ref()
            .map_or(run.started == run.scenario.requests, |o| {
                o.offered == run.scenario.requests && o.abandoned_before_dispatch == 0
            })
}

/// Client-measured overlapping adapter intervals, not server compute concurrency.
/// Unlike the legacy scheduler high-water mark, a spawned but unpolled task is excluded.
pub fn observed_peak(run: &Run) -> Option<usize> {
    let mut edges = Vec::with_capacity(run.requests.len() * 2);
    for s in &run.requests {
        let start = s.timing.as_ref()?.dispatch_ms;
        if s.elapsed_ms > 0.0 && start.is_finite() && start >= 0.0 {
            edges.push((start, 1isize));
            edges.push((start + s.elapsed_ms, -1));
        }
    }
    edges.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let (mut current, mut peak) = (0, 0);
    for (_, delta) in edges {
        current += delta;
        peak = peak.max(current);
    }
    Some(peak as usize)
}

fn close(x: f64, y: f64) -> bool {
    x.is_finite() && y.is_finite() && (x - y).abs() <= 1e-6 * x.abs().max(y.abs()).max(1.0)
}

pub fn measurement_issue(run: &Run) -> Option<&'static str> {
    if run.schema != 1
        || run.scenario.validate().is_err()
        || !run.valid_accounting()
        || !run.elapsed_ms.is_finite()
        || run.elapsed_ms < 0.0
    {
        return Some("request_accounting_inconsistent");
    }
    let valid_time = |t: f64| t.is_finite() && t >= 0.0;
    for s in &run.requests {
        if s.first_content_ms
            .is_some_and(|t| !valid_time(t) || t > s.elapsed_ms)
            || s.elapsed_ms > run.elapsed_ms
            || s.timing.as_ref().is_some_and(|t| {
                !valid_time(t.dispatch_ms)
                    || t.dispatch_ms + s.elapsed_ms > run.elapsed_ms + 0.001
                    || [
                        t.scheduled_ms,
                        t.scheduler_lag_ms,
                        t.client_queue_ms,
                        t.arrival_to_completion_ms,
                    ]
                    .into_iter()
                    .flatten()
                    .any(|v| !valid_time(v))
                    || (run.open_loop.is_some()
                        && (t.scheduled_ms.is_none_or(|v| v > t.dispatch_ms)
                            || t.scheduler_lag_ms.is_none()
                            || t.client_queue_ms.is_none()
                            || t.arrival_to_completion_ms.is_none_or(|v| v < s.elapsed_ms)
                            || !close(
                                t.dispatch_ms - t.scheduled_ms.unwrap_or_default(),
                                t.scheduler_lag_ms.unwrap_or_default()
                                    + t.client_queue_ms.unwrap_or_default(),
                            )
                            || !close(
                                t.arrival_to_completion_ms.unwrap_or_default(),
                                t.dispatch_ms - t.scheduled_ms.unwrap_or_default() + s.elapsed_ms,
                            )))
            })
        {
            return Some("invalid_request_timing");
        }
    }
    if run.elapsed_ms > 0.0
        && !close(
            run.metrics.fulfilled_requests_per_second,
            run.succeeded as f64 * 1000.0 / run.elapsed_ms,
        )
    {
        return Some("stored_throughput_mismatch");
    }
    let ok = || run.requests.iter().filter(|s| s.fault.is_none());
    for (got, actual) in [
        (
            &run.metrics.latency_ms,
            nearest_rank(ok().map(|s| s.elapsed_ms).collect()),
        ),
        (
            &run.metrics.first_content_ms,
            nearest_rank(ok().filter_map(|s| s.first_content_ms).collect()),
        ),
    ] {
        if let Some(got) = got
            && actual.is_none_or(|q| {
                got.count != q.count
                    || !close(got.p50, q.p50)
                    || !close(got.p90, q.p90)
                    || !close(got.p95, q.p95)
                    || !close(got.p99, q.p99)
            })
        {
            return Some("stored_percentile_mismatch");
        }
    }
    if run
        .fingerprint
        .as_ref()
        .is_some_and(|f| f.method_version == 1 && f.config_fnv1a64 != f.compute(run))
    {
        return Some("stored_fingerprint_mismatch");
    }
    if run.metrics.error_rate.is_some_and(|got| {
        let settled = run.succeeded + run.failed;
        settled == 0 || !close(got, run.failed as f64 / settled as f64)
    }) {
        return Some("stored_error_rate_mismatch");
    }
    if let Some(rate) = run.metrics.successful_output_tokens_per_second {
        let mut tokens = ok().map(|r| r.output_tokens);
        let total = tokens.try_fold(0u64, |n, t| n.checked_add(t?));
        if run.succeeded == 0
            || run.elapsed_ms <= 0.0
            || total.is_none_or(|n| !close(rate, n as f64 * 1000.0 / run.elapsed_ms))
        {
            return Some("stored_output_rate_mismatch");
        }
    }
    None
}

pub fn validate_run(run: &Run) -> Validation {
    let issue = measurement_issue(run);
    let mut out = Validation {
        measurement: if issue.is_some() {
            Status::Fail
        } else {
            Status::Pass
        },
        evidence: Status::Pass,
        recommendation: Status::Unknown,
        findings: Vec::new(),
    };
    let mut add = |id, status, evidence, explanation, consequence, corrective_action| {
        out.findings.push(Finding {
            id,
            status,
            evidence,
            explanation,
            consequence,
            corrective_action,
        });
    };
    if let Some(id) = issue {
        add(
            id,
            Status::Fail,
            format!("{} recorded requests", run.requests.len()),
            "Stored fields disagree with request observations, timing bounds, or configuration.",
            "Do not use this result to gate or recommend.",
            "Rerun and export a fresh report.",
        );
    }
    let peak = observed_peak(run);
    if run.open_loop.is_some() {
        add(
            "open_loop_ceiling_not_a_target",
            Status::NotApplicable,
            format!("ceiling {}, observed {:?}", run.scenario.concurrency, peak),
            "An open-loop rate need not fill every configured worker.",
            "The ceiling alone is not evidence of underload or overload.",
            "Use offered load, queue observations and rejections together.",
        );
    } else if run.scenario.requests < run.scenario.concurrency
        || peak.unwrap_or(run.peak_in_flight) < run.scenario.concurrency
    {
        out.recommendation = Status::Fail;
        add(
            "closed_loop_target_not_reached",
            Status::Warning,
            format!(
                "configured {}, planned {}, dispatched {}, observed {:?}, scheduler peak {}",
                run.scenario.concurrency,
                run.scenario.requests,
                run.started,
                peak,
                run.peak_in_flight
            ),
            "The configured closed-loop concurrency was not exercised.",
            "Descriptive observations remain usable, but cannot support this operating point.",
            "Use enough requests to exercise several waves and recheck overlap.",
        );
    } else if peak.is_none() {
        add(
            "legacy_overlap_unknown",
            Status::Unknown,
            format!("scheduler peak {}", run.peak_in_flight),
            "This report lacks worker interval evidence.",
            "Server or client overlap cannot be verified.",
            "Rerun with a candidate that records request timings.",
        );
    }
    if !complete(run) {
        out.recommendation = Status::Fail;
        add(
            "incomplete_run",
            Status::Warning,
            format!(
                "planned {}, dispatched {}, cancelled {}, warm-up {}/{}",
                run.scenario.requests,
                run.started,
                run.cancelled,
                run.warmup_completed,
                run.scenario.warmup
            ),
            "The workload or warm-up did not complete as planned.",
            "Do not recommend this operating point.",
            "Rerun with an adequate budget and healthy warm-up.",
        );
    }
    if let Some(peak) = peak {
        let mean = if run.elapsed_ms > 0.0 {
            run.requests.iter().map(|r| r.elapsed_ms).sum::<f64>() / run.elapsed_ms
        } else {
            0.0
        };
        add(
            "observed_client_overlap",
            Status::Pass,
            format!(
                "peak {peak}, mean adapter occupancy {mean:.2}, measured {:.2} ms",
                run.elapsed_ms
            ),
            "Worker-side timing distinguishes active adapter work from spawned tasks.",
            "The measurement does not establish server-side parallel compute.",
            "Use the configured and measured client load together.",
        );
    }
    if run.succeeded < 100 {
        let tail = match run.succeeded {
            0 => "No successful latency observations.",
            1..=19 => "P95 and P99 are the observed maximum under nearest rank.",
            _ => "P99 is the observed maximum under nearest rank.",
        };
        add(
            "tail_sample_limit",
            Status::Warning,
            format!("{} successful requests", run.succeeded),
            tail,
            "Do not infer tail reliability from this sample.",
            "Collect more independent evidence if a tail claim matters.",
        );
    }
    if issue.is_some() {
        out.evidence = Status::Fail;
        out.recommendation = Status::Fail;
    } else if out.findings.iter().any(|f| f.status == Status::Warning) {
        out.evidence = Status::Warning;
    } else if out.findings.iter().any(|f| f.status == Status::Unknown) {
        out.evidence = Status::Unknown;
    }
    out
}

pub fn validate_capacity(c: &Capacity) -> Validation {
    let mut out = Validation {
        measurement: Status::Unknown,
        evidence: Status::Pass,
        recommendation: if c.recommended.is_some() {
            Status::Pass
        } else {
            Status::Unknown
        },
        findings: vec![Finding {
            id: "summary_not_raw_measurement",
            status: Status::Unknown,
            evidence: format!("{} summary points", c.points.len()),
            explanation: "A capacity summary does not contain individual request observations.",
            consequence: "Summary checks cannot attest measurement integrity.",
            corrective_action: "Validate the accompanying raw run JSON files.",
        }],
    };
    for p in &c.points {
        match p.coverage {
            Some(coverage) if coverage.eligible() => {}
            coverage => {
                let status = if coverage.is_some() {
                    Status::Warning
                } else {
                    Status::Unknown
                };
                let invalid_recommendation = c.recommended == Some(p.concurrency);
                if invalid_recommendation {
                    out.recommendation = if coverage.is_some() {
                        Status::Fail
                    } else {
                        Status::Unknown
                    };
                }
                out.evidence = status;
                out.findings.push(Finding {
                    id: if coverage.is_some() {"capacity_point_ineligible"} else {"legacy_capacity_coverage_unknown"},
                    status, evidence: format!("configured c={}, coverage {:?}", p.concurrency, coverage),
                    explanation: "Full planned repeat coverage at the configured load is unverified.",
                    consequence: "Do not act on a recommendation at this level.",
                    corrective_action: "Check raw runs or repeat with a properly sized workload.",
                });
            }
        }
    }
    let (checked, _) = crate::capacity::recommend(&c.points, c.objectives, c.interrupted);
    if c.points.iter().all(|p| p.coverage.is_some()) && c.recommended != checked {
        out.measurement = Status::Fail;
        out.evidence = Status::Fail;
        out.recommendation = Status::Fail;
        out.findings.push(Finding {
            id: "stored_recommendation_mismatch", status: Status::Fail,
            evidence: format!("stored {:?}, evaluated {:?}", c.recommended, checked),
            explanation: "The saved recommendation does not follow the recorded eligibility and decision policy.",
            consequence: "Do not use the reported recommendation.",
            corrective_action: "Recreate the summary from the raw runs.",
        });
    }
    if c.interrupted || c.points.is_empty() {
        out.recommendation = Status::Fail;
        out.evidence = Status::Warning;
    }
    if let Some(note) = &c.recommendation_note {
        out.findings.push(Finding {
            id: "recommendation_policy", status: out.recommendation, evidence: note.clone(),
            explanation: "Ranking observations does not guarantee that the difference is repeatable.",
            consequence: "Only act on an eligible setting supported by the stated policy.",
            corrective_action: "Collect multiple complete repeats if points cannot be distinguished.",
        });
    }
    out
}
