use crate::{
    engine::{Provenance, Run},
    stats::RepeatStatistics,
    validity::Coverage,
};
use clap::Args;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

#[derive(Clone, Copy, Debug, Default, PartialEq, Args, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Slo {
    #[arg(long)]
    pub max_end_to_end_ms: Option<f64>,
    #[arg(long)]
    pub max_first_content_ms: Option<f64>,
    /// Run-level ceiling, measured as a fraction of settled requests.
    #[arg(long)]
    pub max_error_rate: Option<f64>,
    #[arg(long)]
    pub min_requests_per_second: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Pass,
    Fail,
    NotEvaluable,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SloResult {
    pub verdict: Verdict,
    pub settled: usize,
    pub compliant: usize,
    pub first_content_missing: usize,
    pub compliance: Option<f64>,
    pub goodput: Option<f64>,
    pub reasons: Vec<String>,
}

impl Slo {
    pub fn validate(self) -> Result<(), &'static str> {
        for value in [
            self.max_end_to_end_ms,
            self.max_first_content_ms,
            self.min_requests_per_second,
        ]
        .into_iter()
        .flatten()
        {
            if !value.is_finite() || value <= 0.0 {
                return Err("latency and rate thresholds must be finite and positive");
            }
        }
        if self
            .max_error_rate
            .is_some_and(|x| !(0.0..=1.0).contains(&x))
        {
            return Err("error-rate threshold must be between 0 and 1");
        }
        if !self.has_request_limits()
            && self.max_error_rate.is_none()
            && self.min_requests_per_second.is_none()
        {
            return Err("provide at least one capacity objective");
        }
        Ok(())
    }
    pub fn has_request_limits(self) -> bool {
        self.max_end_to_end_ms.is_some() || self.max_first_content_ms.is_some()
    }
    pub fn evaluate(self, run: &Run) -> SloResult {
        let rejected = run.open_loop.as_ref().map_or(0, |p| p.rejected.len());
        let settled = run.succeeded + run.failed + rejected;
        let mut compliant = 0;
        let mut missing = 0;
        for r in run.requests.iter().filter(|r| r.fault.is_none()) {
            let end_to_end = if run.open_loop.is_some() {
                r.timing.as_ref().and_then(|t| t.arrival_to_completion_ms)
            } else {
                Some(r.elapsed_ms)
            };
            let first = if run.open_loop.is_some() {
                r.timing.as_ref().and_then(|t| {
                    Some(t.scheduler_lag_ms? + t.client_queue_ms? + r.first_content_ms?)
                })
            } else {
                r.first_content_ms
            };
            if (self.max_first_content_ms.is_some() && first.is_none())
                || (self.max_end_to_end_ms.is_some() && end_to_end.is_none())
            {
                missing += 1;
                continue;
            }
            if self
                .max_end_to_end_ms
                .is_none_or(|x| end_to_end.is_some_and(|y| y <= x))
                && self
                    .max_first_content_ms
                    .is_none_or(|x| first.is_some_and(|y| y <= x))
            {
                compliant += 1;
            }
        }
        let mut reasons = Vec::new();
        let evaluable = !run.interrupted && settled > 0 && missing == 0 && run.elapsed_ms > 0.0;
        if !evaluable {
            reasons.push("Incomplete run or required measurements missing.".into());
        }
        if self.has_request_limits() && compliant < run.succeeded {
            reasons.push("At least one successful request missed a latency objective.".into());
        }
        if self
            .max_error_rate
            .is_some_and(|max| settled > 0 && (run.failed + rejected) as f64 / settled as f64 > max)
        {
            reasons.push("Run error-rate ceiling exceeded.".into());
        }
        if self
            .min_requests_per_second
            .is_some_and(|min| run.metrics.fulfilled_requests_per_second < min)
        {
            reasons.push("Successful throughput target not reached.".into());
        }
        if run.succeeded == 0 {
            reasons.push("No successful requests.".into());
        }
        let verdict = if !evaluable {
            Verdict::NotEvaluable
        } else if reasons.is_empty() {
            Verdict::Pass
        } else {
            Verdict::Fail
        };
        SloResult {
            verdict,
            settled,
            compliant,
            first_content_missing: missing,
            compliance: (evaluable && self.has_request_limits())
                .then_some(compliant as f64 / settled as f64),
            goodput: (evaluable && self.has_request_limits())
                .then_some(compliant as f64 * 1000.0 / run.elapsed_ms),
            reasons,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PointStatistics {
    pub throughput: RepeatStatistics,
    pub goodput: RepeatStatistics,
    pub output_tokens_per_second: RepeatStatistics,
    pub latency_p95_ms: RepeatStatistics,
    pub first_content_p95_ms: RepeatStatistics,
    pub error_rate: RepeatStatistics,
    pub slo_compliance: RepeatStatistics,
}

/// Observed ranges are descriptive, not confidence intervals.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Saturation {
    pub threshold_fraction_per_doubling: f64,
    pub outcome: SaturationOutcome,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum SaturationOutcome {
    Observed { concurrency: usize },
    Indeterminate { reason: SaturationLimit },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SaturationLimit {
    InsufficientPoints,
    IncompleteOrInsufficientRepeats,
    InvalidOrNonmonotonicThroughput,
    NoClearPlateau,
}

impl SaturationLimit {
    pub fn detail(self) -> &'static str {
        match self {
            Self::InsufficientPoints => "fewer than four tested levels",
            Self::IncompleteOrInsufficientRepeats => {
                "requires at least three complete throughput and p95 repeats at every level"
            }
            Self::InvalidOrNonmonotonicThroughput => {
                "throughput is non-positive, nonmonotonic, or cannot be normalized"
            }
            Self::NoClearPlateau => {
                "no sustained low-gain plateau after proven observed growth with rising latency"
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct SaturationPoint {
    concurrency: usize,
    throughput: [f64; 3], // min, median, max
    latency: [f64; 2],    // min, max run-level p95
}

fn gain_per_doubling(a: f64, b: f64, left: usize, right: usize) -> f64 {
    ((b / a).ln() / (right as f64 / left as f64).log2()).exp_m1()
}

fn find_plateau(p: &[SaturationPoint], threshold: f64) -> SaturationOutcome {
    let indeterminate = |reason| SaturationOutcome::Indeterminate { reason };
    if p.len() < 4 {
        return indeterminate(SaturationLimit::InsufficientPoints);
    }
    if !threshold.is_finite()
        || !(0.0..=1.0).contains(&threshold)
        || p.iter().any(|point| {
            point.concurrency == 0
                || point.throughput.iter().any(|v| !v.is_finite() || *v <= 0.0)
                || point.latency.iter().any(|v| !v.is_finite() || *v < 0.0)
        })
        || p.windows(2).any(|w| {
            w[0].concurrency >= w[1].concurrency || w[0].throughput[1] > w[1].throughput[1]
        })
    {
        return indeterminate(SaturationLimit::InvalidOrNonmonotonicThroughput);
    }
    let mut previous_growth = false;
    let mut plateau = None;
    for (i, w) in p.windows(2).enumerate() {
        let [a, b] = [w[0], w[1]];
        let upper = gain_per_doubling(
            a.throughput[0],
            b.throughput[2],
            a.concurrency,
            b.concurrency,
        );
        let lower = gain_per_doubling(
            a.throughput[2],
            b.throughput[0],
            a.concurrency,
            b.concurrency,
        );
        if !lower.is_finite() || !upper.is_finite() {
            return indeterminate(SaturationLimit::InvalidOrNonmonotonicThroughput);
        }
        if upper <= threshold && previous_growth {
            if plateau.is_none() {
                plateau = Some(i);
            }
        } else {
            plateau = None;
        }
        previous_growth |= lower > threshold;
    }
    if let Some(start) = plateau
        && p.len() - start >= 3
        && p.last()
            .is_some_and(|last| last.latency[0] > p[start].latency[1])
    {
        return SaturationOutcome::Observed {
            concurrency: p[start].concurrency,
        };
    }
    indeterminate(SaturationLimit::NoClearPlateau)
}

pub fn report_marginal_gains(points: &mut [Point]) {
    for i in 1..points.len() {
        let (left, right) = (&points[i - 1], &points[i]);
        let valid =
            |p: &Point| p.slo.verdict != Verdict::NotEvaluable && p.successful_per_second > 0.0;
        let gain = (valid(left) && valid(right) && left.concurrency < right.concurrency)
            .then(|| {
                gain_per_doubling(
                    left.successful_per_second,
                    right.successful_per_second,
                    left.concurrency,
                    right.concurrency,
                )
            })
            .filter(|gain| gain.is_finite());
        points[i].marginal_throughput_gain_per_doubling = gain;
    }
}

pub fn assess_saturation(points: &[Point], threshold: f64, interrupted: bool) -> Saturation {
    let tested: Option<Vec<_>> = (!interrupted)
        .then(|| {
            points
                .iter()
                .map(|p| {
                    let stats = p.repeat_statistics.as_ref()?;
                    let (r, l) = (&stats.throughput, &stats.latency_p95_ms);
                    if r.n < 3
                        || r.n != r.expected
                        || l.n != r.n
                        || p.slo.verdict == Verdict::NotEvaluable
                        || !p.coverage.is_some_and(Coverage::eligible)
                    {
                        return None;
                    }
                    Some(SaturationPoint {
                        concurrency: p.concurrency,
                        throughput: [r.minimum?, r.median?, r.maximum?],
                        latency: [l.minimum?, l.maximum?],
                    })
                })
                .collect()
        })
        .flatten();
    let outcome = tested.map_or(
        SaturationOutcome::Indeterminate {
            reason: SaturationLimit::IncompleteOrInsufficientRepeats,
        },
        |p| find_plateau(&p, threshold),
    );
    Saturation {
        threshold_fraction_per_doubling: threshold,
        outcome,
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Point {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coverage: Option<Coverage>,
    pub concurrency: usize,
    pub successful_per_second: f64,
    pub output_tokens_per_second: Option<f64>,
    pub latency_p95_ms: Option<f64>,
    pub first_content_p95_ms: Option<f64>,
    pub error_rate: Option<f64>,
    pub elapsed_ms: f64,
    pub succeeded: usize,
    pub failed: usize,
    pub slo: SloResult,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat_statistics: Option<PointStatistics>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marginal_throughput_gain_per_doubling: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Capacity {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommendation_note: Option<String>,
    pub schema: u32,
    pub pulse_version: String,
    pub model: String,
    pub backend: crate::config::Backend,
    pub provenance: Provenance,
    pub objectives: Slo,
    pub points: Vec<Point>,
    pub best_throughput: Option<usize>,
    pub best_goodput: Option<usize>,
    pub first_failure: Option<usize>,
    pub recommended: Option<usize>,
    pub interrupted: bool,
    pub repeats: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saturation: Option<Saturation>,
}

impl Capacity {
    pub fn analyze(runs: &[Run], objectives: Slo, interrupted: bool) -> Option<Self> {
        let first = runs.first()?;
        let mut points: Vec<_> = runs
            .iter()
            .map(|r| Point {
                concurrency: r.scenario.concurrency,
                coverage: Some(Coverage::from_runs([r], 1)),
                successful_per_second: r.metrics.fulfilled_requests_per_second,
                output_tokens_per_second: r.metrics.successful_output_tokens_per_second,
                latency_p95_ms: r.metrics.latency_ms.as_ref().map(|p| p.p95),
                first_content_p95_ms: r.metrics.first_content_ms.as_ref().map(|p| p.p95),
                error_rate: r.metrics.error_rate,
                succeeded: r.succeeded,
                failed: r.failed,
                elapsed_ms: r.elapsed_ms,
                slo: objectives.evaluate(r),
                repeat_statistics: None,
                marginal_throughput_gain_per_doubling: None,
            })
            .collect();
        points.sort_by_key(|p| p.concurrency);
        let order = |a: &Point, b: &Point, value: fn(&Point) -> f64| -> Ordering {
            value(a)
                .total_cmp(&value(b))
                .then_with(|| b.concurrency.cmp(&a.concurrency))
        };
        let observed = || {
            points
                .iter()
                .filter(|p| p.slo.verdict != Verdict::NotEvaluable && p.succeeded > 0)
        };
        let best_throughput = observed()
            .max_by(|a, b| order(a, b, |p| p.successful_per_second))
            .map(|p| p.concurrency);
        let best_goodput = observed()
            .filter(|p| p.slo.goodput.is_some())
            .max_by(|a, b| order(a, b, |p| p.slo.goodput.unwrap_or_default()))
            .map(|p| p.concurrency);
        let recommended = (!interrupted && points.len() == 1)
            .then(|| {
                observed()
                    .filter(|p| {
                        p.slo.verdict == Verdict::Pass
                            && p.coverage.is_some_and(Coverage::eligible)
                            && (p.failed == 0 || objectives.max_error_rate.is_some())
                    })
                    .max_by(|a, b| {
                        order(a, b, |p| p.slo.goodput.unwrap_or(p.successful_per_second))
                    })
                    .map(|p| p.concurrency)
            })
            .flatten();
        let first_failure = points
            .iter()
            .find(|p| p.slo.verdict == Verdict::Fail)
            .map(|p| p.concurrency);
        Some(Self {
            schema: 1,
            recommendation_note: None,
            pulse_version: env!("CARGO_PKG_VERSION").into(),
            model: first.scenario.model.clone(),
            backend: first.scenario.backend,
            provenance: first.provenance,
            objectives,
            points,
            best_throughput,
            best_goodput,
            first_failure,
            recommended,
            interrupted,
            repeats: 1,
            saturation: None,
        })
    }
}

pub fn recommend(
    points: &[Point],
    objectives: Slo,
    interrupted: bool,
) -> (Option<usize>, &'static str) {
    if interrupted
        || points
            .iter()
            .any(|p| !p.coverage.is_some_and(Coverage::eligible))
    {
        return (
            None,
            "At least one tested level lacks complete, verified load coverage.",
        );
    }
    let mut candidates: Vec<_> = points
        .iter()
        .filter(|p| {
            p.slo.verdict == Verdict::Pass && (p.failed == 0 || objectives.max_error_rate.is_some())
        })
        .collect();
    if candidates.is_empty() {
        return (
            None,
            "No fully exercised point met the stated objectives; specify an error limit to tolerate failures.",
        );
    }
    if candidates.len() == 1 {
        return (
            Some(candidates[0].concurrency),
            "Only one fully exercised point met the stated objectives.",
        );
    }
    let value = |p: &Point| p.slo.goodput.unwrap_or(p.successful_per_second);
    candidates.sort_by(|a, b| {
        value(b)
            .total_cmp(&value(a))
            .then(a.concurrency.cmp(&b.concurrency))
    });
    let range = |p: &Point| {
        let s = p.repeat_statistics.as_ref()?;
        let metric = if objectives.has_request_limits() {
            &s.goodput
        } else {
            &s.throughput
        };
        (metric.n >= 2 && metric.n == metric.expected).then_some((metric.minimum, metric.maximum))
    };
    if let Some((Some(low), _)) = range(candidates[0])
        && candidates
            .iter()
            .skip(1)
            .all(|p| range(p).is_some_and(|(_, top)| top.is_some_and(|high| low > high * 1.05)))
    {
        return (
            Some(candidates[0].concurrency),
            "Across complete repetitions, the best point's observed minimum rate exceeds every alternative's maximum by more than 5%; descriptive, not a significance test.",
        );
    }
    (
        None,
        "Multiple points meet the objectives, but repeat coverage or observed ranges do not separate the options by more than 5%.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn curve(rates: &[f64]) -> Vec<SaturationPoint> {
        rates
            .iter()
            .enumerate()
            .map(|(i, rate)| SaturationPoint {
                concurrency: 1 << i,
                throughput: [*rate * 0.998, *rate, *rate * 1.002],
                latency: [10.0 + i as f64 * 20.0, 12.0 + i as f64 * 20.0],
            })
            .collect()
    }
    #[test]
    fn plateau_requires_growth_followed_by_two_low_gain_steps_and_latency_increase() {
        let plateau = curve(&[10.0, 18.0, 18.2, 18.4]);
        assert_eq!(
            find_plateau(&plateau, 0.05),
            SaturationOutcome::Observed { concurrency: 2 }
        );
        for rates in [
            &[10.0, 14.0, 19.0, 28.0][..],
            &[10.0, 10.0, 10.0, 10.0],
            &[10.0, 22.0, 19.0, 20.0],
            &[10.0, 18.0, 18.2],
        ] {
            assert!(matches!(
                find_plateau(&curve(rates), 0.05),
                SaturationOutcome::Indeterminate { .. }
            ));
        }
        let mut no_pressure = plateau;
        no_pressure.last_mut().unwrap().latency = [1., 2.];
        assert!(matches!(
            find_plateau(&no_pressure, 0.05),
            SaturationOutcome::Indeterminate { .. }
        ));
        assert_eq!(
            assess_saturation(&[], 0.05, true).outcome,
            SaturationOutcome::Indeterminate {
                reason: SaturationLimit::IncompleteOrInsufficientRepeats
            }
        );
    }
}
