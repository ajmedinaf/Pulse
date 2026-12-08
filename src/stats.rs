use serde::{Deserialize, Serialize};

pub const MIN_CONFIDENCE_REPEATS: usize = 8;
pub const BOOTSTRAP_RESAMPLES: usize = 4096;
pub const DEFAULT_BOOTSTRAP_SEED: u64 = 42;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Evidence {
    InsufficientRepeats,
    IncompleteCoverage,
    IndependenceNotEstablished,
    NoObservedVariation,
    ConditionalBootstrap,
}

impl Evidence {
    pub fn label(self) -> &'static str {
        match self {
            Self::InsufficientRepeats => {
                "Insufficient evidence: fewer than eight available repeats"
            }
            Self::IncompleteCoverage => "Insufficient evidence: incomplete repeat coverage",
            Self::IndependenceNotEstablished => {
                "Insufficient evidence: independence not established"
            }
            Self::NoObservedVariation => "Insufficient evidence: no observed repeat variation",
            Self::ConditionalBootstrap => "Conditional bootstrap; assumes independent repeats",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Interval {
    pub lower: f64,
    pub upper: f64,
    pub seed: u64,
    pub resamples: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RepeatStatistics {
    pub n: usize,
    pub expected: usize,
    pub mean: Option<f64>,
    pub median: Option<f64>,
    pub sample_stddev: Option<f64>,
    /// Fraction, not percentage; unavailable for non-positive means.
    pub coefficient_of_variation: Option<f64>,
    pub minimum: Option<f64>,
    pub maximum: Option<f64>,
    /// Percentile bootstrap interval for the mean of independent repeats.
    pub confidence95: Option<Interval>,
    pub evidence: Evidence,
}

/// Each input is one run's metric, never an individual request sample.
pub fn summarize(
    observations: impl IntoIterator<Item = Option<f64>>,
    expected: usize,
    assume_independent: bool,
    seed: u64,
) -> RepeatStatistics {
    let mut values: Vec<_> = observations
        .into_iter()
        .flatten()
        .filter(|x| x.is_finite())
        .collect();
    values.sort_unstable_by(f64::total_cmp);
    let n = values.len();
    let mean = average(&values);
    let median = match n {
        0 => None,
        n if n.is_multiple_of(2) => Some(values[n / 2 - 1] / 2.0 + values[n / 2] / 2.0),
        n => Some(values[n / 2]),
    };
    let sample_stddev = mean.filter(|_| n > 1).and_then(|mean| {
        // hypot accumulates the squared deviations without squaring large inputs.
        let norm = values.iter().fold(0.0_f64, |norm, &x| norm.hypot(x - mean));
        finite(norm / ((n - 1) as f64).sqrt())
    });
    let coefficient_of_variation = sample_stddev
        .zip(mean.filter(|&x| x > 0.0))
        .and_then(|(sd, mean)| finite(sd / mean));
    let evidence = if n != expected {
        Evidence::IncompleteCoverage
    } else if n < MIN_CONFIDENCE_REPEATS {
        Evidence::InsufficientRepeats
    } else if !assume_independent {
        Evidence::IndependenceNotEstablished
    } else if values.first() == values.last() {
        Evidence::NoObservedVariation
    } else {
        Evidence::ConditionalBootstrap
    };
    let confidence95 =
        (evidence == Evidence::ConditionalBootstrap).then(|| bootstrap_mean(&values, seed));
    RepeatStatistics {
        n,
        expected,
        mean,
        median,
        sample_stddev,
        coefficient_of_variation,
        minimum: values.first().copied(),
        maximum: values.last().copied(),
        confidence95,
        evidence,
    }
}

fn finite(x: f64) -> Option<f64> {
    x.is_finite().then_some(x)
}

fn average(values: &[f64]) -> Option<f64> {
    let n = values.len() as f64;
    (!values.is_empty())
        .then(|| values.iter().map(|x| x / n).sum::<f64>())
        .and_then(finite)
}

fn bootstrap_mean(values: &[f64], seed: u64) -> Interval {
    let mut state = seed;
    let n = values.len() as u64;
    let mut means = Vec::with_capacity(BOOTSTRAP_RESAMPLES);
    for _ in 0..BOOTSTRAP_RESAMPLES {
        let value = (0..n)
            .map(|_| {
                let index = loop {
                    // SplitMix64 plus rejection sampling for unbiased indices.
                    state = state.wrapping_add(0x9E3779B97F4A7C15);
                    let mut z = state;
                    z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
                    z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
                    z ^= z >> 31;
                    if z >= n.wrapping_neg() % n {
                        break (z % n) as usize;
                    }
                };
                values[index] / n as f64
            })
            .sum::<f64>();
        means.push(value.clamp(values[0], values[values.len() - 1]));
    }
    means.sort_unstable_by(f64::total_cmp);
    let percentile = |numerator: usize| means[(means.len() * numerator).div_ceil(1000) - 1];
    Interval {
        lower: percentile(25),
        upper: percentile(975),
        seed,
        resamples: BOOTSTRAP_RESAMPLES,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptors_use_sample_standard_deviation_not_request_count() {
        let result = summarize([Some(6.0), Some(2.0), Some(4.0)], 3, true, 42);
        assert_eq!(result.n, 3);
        assert_eq!(result.mean, Some(4.0));
        assert_eq!(result.median, Some(4.0));
        assert_eq!(result.sample_stddev, Some(2.0));
        assert_eq!(result.coefficient_of_variation, Some(0.5));
        assert_eq!(result.evidence, Evidence::InsufficientRepeats);
        assert_eq!(result.confidence95, None);
    }

    #[test]
    fn missing_nonfinite_identical_or_dependent_inputs_do_not_produce_an_interval() {
        let values = || (1..=8).map(|n| Some(f64::from(n)));
        for evidence in [
            summarize(values(), 8, false, 42),
            summarize(values().chain([Some(f64::NAN), None]), 10, true, 42),
            summarize([Some(1.0); 8], 8, true, 42),
        ] {
            assert_ne!(evidence.evidence, Evidence::ConditionalBootstrap);
            assert!(evidence.confidence95.is_none());
        }
    }

    #[test]
    fn bootstrap_is_seeded_and_order_invariant() {
        let values = || (1..=8).map(|n| Some(f64::from(n)));
        let forward = summarize(values(), 8, true, 42);
        assert_eq!(forward, summarize(values().rev(), 8, true, 42));
        let ci = forward.confidence95.unwrap();
        assert_eq!((ci.lower, ci.upper), (2.875, 6.125));
        assert_eq!(ci.seed, 42);
        assert_eq!(ci.resamples, 4096);
    }
}
