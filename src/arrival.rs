use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
use tokio::{sync::mpsc, task::JoinHandle};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArrivalConfig {
    pub requests_per_second: f64,
    pub queue: usize,
    /// When present, exponential inter-arrival gaps from a seeded generator.
    pub poisson_seed: Option<u64>,
}
impl ArrivalConfig {
    pub fn schedule(self, requests: usize) -> Result<Vec<Duration>, &'static str> {
        if !(0.1..=5000.0).contains(&self.requests_per_second) || !(1..=4096).contains(&self.queue)
        {
            return Err("arrival rate must be 0.1-5000/s and queue size 1-4096");
        }
        let mut state = self.poisson_seed.unwrap_or_default();
        let mut cumulative = 0.0;
        let mut times = Vec::with_capacity(requests);
        for id in 0..requests {
            if id > 0 {
                cumulative += if self.poisson_seed.is_some() {
                    // SplitMix64, midpoint on the 53-bit grid, strictly within (0,1).
                    state = state.wrapping_add(0x9E3779B97F4A7C15);
                    let mut z = state;
                    z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
                    z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
                    let u = (((z ^ (z >> 31)) >> 11) as f64 + 0.5) / 9_007_199_254_740_992.0;
                    -u.max(f64::MIN_POSITIVE).ln() / self.requests_per_second
                } else {
                    1.0 / self.requests_per_second
                };
            }
            if cumulative > 3600.0 {
                return Err("arrival schedule exceeds one hour");
            }
            times.push(Duration::from_secs_f64(cumulative));
        }
        Ok(times)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Timing {
    pub dispatch_ms: f64,
    pub scheduled_ms: Option<f64>,
    pub scheduler_lag_ms: Option<f64>,
    pub client_queue_ms: Option<f64>,
    pub arrival_to_completion_ms: Option<f64>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Rejection {
    pub id: usize,
    pub scheduled_ms: f64,
    pub scheduler_lag_ms: f64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ArrivalResult {
    pub config: ArrivalConfig,
    pub offered: usize,
    pub rejected: Vec<Rejection>,
    pub abandoned_before_dispatch: usize,
    pub last_scheduled_ms: Option<f64>,
}
pub(crate) struct Arrival {
    pub id: usize,
    pub scheduled: Instant,
    pub admitted: Instant,
}
#[derive(Default)]
pub(crate) struct Produced {
    offered: usize,
    rejected: Vec<Rejection>,
    last_scheduled_ms: Option<f64>,
}
pub(crate) struct Producer {
    pub rx: mpsc::Receiver<Arrival>,
    task: Option<JoinHandle<Produced>>,
    config: ArrivalConfig,
}
impl Producer {
    pub fn spawn(
        config: ArrivalConfig,
        times: Vec<Duration>,
        start: Instant,
        stop: CancellationToken,
    ) -> Self {
        let (tx, rx) = mpsc::channel(config.queue);
        let task = tokio::spawn(async move {
            let mut out = Produced::default();
            for (id, offset) in times.into_iter().enumerate() {
                let scheduled = start + offset;
                tokio::select! {
                    biased;
                    ()=stop.cancelled()=>break,
                    ()=tokio::time::sleep_until(tokio::time::Instant::from_std(scheduled))=>{}
                }
                let admitted = Instant::now();
                match tx.try_send(Arrival {
                    id,
                    scheduled,
                    admitted,
                }) {
                    Ok(()) => {}
                    Err(mpsc::error::TrySendError::Full(_)) => {
                        out.rejected.push(Rejection {
                            id,
                            scheduled_ms: crate::adapter::millis(offset),
                            scheduler_lag_ms: crate::adapter::millis(
                                admitted.saturating_duration_since(scheduled),
                            ),
                        });
                    }
                    Err(mpsc::error::TrySendError::Closed(_)) => break,
                }
                out.last_scheduled_ms = Some(crate::adapter::millis(offset));
                out.offered += 1;
            }
            out
        });
        Self {
            rx,
            task: Some(task),
            config,
        }
    }
    pub async fn finish(
        mut self,
        dispatched: usize,
    ) -> Result<ArrivalResult, tokio::task::JoinError> {
        let out = if let Some(t) = self.task.take() {
            t.await?
        } else {
            Produced::default()
        };
        Ok(ArrivalResult {
            config: self.config,
            offered: out.offered,
            abandoned_before_dispatch: out.offered.saturating_sub(dispatched + out.rejected.len()),
            rejected: out.rejected,
            last_scheduled_ms: out.last_scheduled_ms,
        })
    }
}
impl Drop for Producer {
    fn drop(&mut self) {
        if let Some(t) = self.task.take() {
            t.abort();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn arrival_clock_is_independent_of_completion() {
        let clock = ArrivalConfig {
            requests_per_second: 4.,
            queue: 1,
            poisson_seed: None,
        };
        let offsets = clock.schedule(4).unwrap();
        assert_eq!(
            offsets.iter().map(Duration::as_millis).collect::<Vec<_>>(),
            [0, 250, 500, 750]
        );
        let poisson = ArrivalConfig {
            poisson_seed: Some(42),
            ..clock
        };
        assert_eq!(poisson.schedule(30).unwrap(), poisson.schedule(30).unwrap());
        assert_ne!(poisson.schedule(4).unwrap(), offsets);
    }
    #[tokio::test(start_paused = true)]
    async fn full_queue_rejects_arrivals_instead_of_slipping_the_clock() {
        let config = ArrivalConfig {
            requests_per_second: 10.,
            queue: 1,
            poisson_seed: None,
        };
        let producer = Producer::spawn(
            config,
            config.schedule(4).unwrap(),
            Instant::now(),
            CancellationToken::new(),
        );
        let outcome = producer.finish(0).await.unwrap();
        assert_eq!(
            (
                outcome.offered,
                outcome.rejected.len(),
                outcome.abandoned_before_dispatch
            ),
            (4, 3, 1)
        );
        assert_eq!(outcome.last_scheduled_ms, Some(300.0));
    }
}
