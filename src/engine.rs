use crate::{
    adapter::{Adapter, Fault, Observation, Sample, gap_histogram, millis},
    config::Scenario,
    metrics::{Metrics, Percentiles, calculate, histogram_ms},
    scheduler::ClosedLoop,
    workload::{Workload, WorkloadInfo},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, VecDeque},
    sync::Arc,
    time::Instant,
};
use thiserror::Error;
use tokio::{sync::watch, task::JoinSet};
use tokio_util::sync::CancellationToken;

pub const LIMITATIONS: &[&str] = &[
    "Closed-loop workload; concurrency is bounded, not an offered arrival rate. Coordinated omission is not corrected.",
    "Client observes HTTP read boundaries. Content chunks may contain zero, one or several tokens; content-event delays are not token delays.",
    "True TTFT, token gaps and client TPOT are unavailable from these streams. No client-side tokenizer estimates are used.",
    "Only successful responses contribute to latency percentiles and usage. Usage totals can have partial coverage; aggregate token rate requires full successful-response coverage.",
    "Ollama decode rate is based on server-reported decode time, not client measurements; treat backend and model usage semantics as implementation-specific.",
    "Repeated prompts and warm-up can affect caches. Comparisons are descriptive, not tests of statistical significance.",
];
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provenance {
    MeasuredEndpoint,
    SyntheticFixture,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Run {
    pub schema: u32,
    pub pulse_version: String,
    pub started_utc: String,
    pub provenance: Provenance,
    pub fixture: Option<FixtureInfo>,
    pub scenario: Scenario,
    pub workload: WorkloadInfo,
    pub elapsed_ms: f64,
    pub started: usize,
    pub succeeded: usize,
    pub failed: usize,
    pub cancelled: usize,
    pub not_started: usize,
    pub warmup_completed: usize,
    pub warmup_failed: usize,
    pub peak_in_flight: usize,
    pub interrupted: bool,
    pub limitations: Vec<String>,
    pub metrics: Metrics,
    pub requests: Vec<Sample>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live_snapshots: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tui_render: Option<TuiRender>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<crate::fingerprint::Fingerprint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arrival_observation: Option<crate::fingerprint::ArrivalObservation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_loop: Option<crate::arrival::ArrivalResult>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FixtureInfo {
    pub behavior: String,
    pub first_ms: u64,
    pub gap_ms: u64,
    pub slots: usize,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TuiRender {
    pub frames: usize,
    pub total_ms: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Live {
    pub phase: &'static str,
    pub started: usize,
    pub completed: usize,
    pub failed: usize,
    pub cancelled: usize,
    pub active: Vec<usize>,
    pub fulfilled_rate: f64,
    pub output_rate: Option<f64>,
    pub latency_ms: Option<Percentiles>,
    pub first_content_ms: Option<Percentiles>,
    pub gaps_ms: Option<Percentiles>,
    pub last_errors: VecDeque<String>,
}

#[derive(Debug, Error)]
pub enum EngineError {
    #[error("{0}")]
    Configuration(&'static str),
    #[error("request task failed")]
    Worker,
}

pub struct Engine {
    provenance: Provenance,
    fixture: Option<FixtureInfo>,
    scenario: Arc<Scenario>,
    workload: Arc<Workload>,
    adapter: Arc<Adapter>,
    arrivals: Option<(crate::arrival::ArrivalConfig, Vec<std::time::Duration>)>,
    execution_mode: &'static str,
}
impl Engine {
    pub fn new(
        scenario: Scenario,
        workload: Workload,
        key: Option<&str>,
        fixture: Option<FixtureInfo>,
    ) -> Result<Self, EngineError> {
        let adapter = Arc::new(Adapter::new(&scenario, key).map_err(EngineError::Configuration)?);
        Ok(Self {
            provenance: if fixture.is_some() {
                Provenance::SyntheticFixture
            } else {
                Provenance::MeasuredEndpoint
            },
            scenario: Arc::new(scenario),
            workload: Arc::new(workload),
            adapter,
            arrivals: None,
            execution_mode: "cli",
            fixture,
        })
    }

    pub fn interactive(mut self) -> Self {
        self.execution_mode = "tui";
        self
    }

    pub fn with_arrivals(
        mut self,
        plan: Option<crate::arrival::ArrivalConfig>,
    ) -> Result<Self, EngineError> {
        self.arrivals = plan
            .map(|p| p.schedule(self.scenario.requests).map(|times| (p, times)))
            .transpose()
            .map_err(EngineError::Configuration)?;
        Ok(self)
    }

    pub async fn run(
        mut self,
        stop: CancellationToken,
        live: watch::Sender<Live>,
    ) -> Result<Run, EngineError> {
        live.send_modify(|s| s.phase = "Warm-up");
        let (mut warmup_completed, mut warmup_failed) = (0, 0);
        for id in 0..self.scenario.warmup {
            if stop.is_cancelled() {
                break;
            }
            let o = self
                .adapter
                .request(&self.scenario, id, self.workload.prompt(id), &stop)
                .await;
            match o.sample.fault {
                None => warmup_completed += 1,
                Some(Fault::Cancelled) => break,
                _ => warmup_failed += 1,
            }
        }
        let started_utc = jiff::Timestamp::now().to_string();
        let start = Instant::now();
        let mut producer = self
            .arrivals
            .take()
            .map(|(plan, times)| crate::arrival::Producer::spawn(plan, times, start, stop.clone()));
        let mut workers = JoinSet::<Observation>::new();
        let mut scheduler = ClosedLoop::new(self.scenario.requests, self.scenario.concurrency);
        let mut out = Vec::with_capacity(self.scenario.requests);
        let mut active = BTreeSet::new();
        let mut gaps = gap_histogram();
        let mut live_latency = gap_histogram();
        let mut live_first = gap_histogram();
        let mut started = 0;
        let mut peak = 0;
        let mut success = 0;
        let mut failed = 0;
        let mut cancelled = 0;
        let mut tokens = 0u128;
        let mut missing_output = false;
        let mut live_snapshots = 1; // Warm-up phase notification.
        let mut last_update = start;
        let mut last_errors = VecDeque::new();

        let dispatch = |workers: &mut JoinSet<Observation>,
                        id,
                        arrival: Option<crate::arrival::Arrival>| {
            let (adapter, scenario, workload, token) = (
                self.adapter.clone(),
                self.scenario.clone(),
                self.workload.clone(),
                stop.clone(),
            );
            workers.spawn(async move {
                let sent = Instant::now();
                let mut obs = adapter
                    .request(&scenario, id, workload.prompt(id), &token)
                    .await;
                let opt = arrival.as_ref();
                obs.sample.timing = Some(crate::arrival::Timing {
                    dispatch_ms: millis(sent.duration_since(start)),
                    scheduled_ms: opt.map(|a| millis(a.scheduled.duration_since(start))),
                    scheduler_lag_ms: opt
                        .map(|a| millis(a.admitted.saturating_duration_since(a.scheduled))),
                    client_queue_ms: opt.map(|a| millis(sent.duration_since(a.admitted))),
                    arrival_to_completion_ms: opt.map(|a| {
                        millis(sent.saturating_duration_since(a.scheduled)) + obs.sample.elapsed_ms
                    }),
                });
                obs
            });
        };
        loop {
            if producer.is_none() {
                while !stop.is_cancelled() {
                    let Some(id) = scheduler.claim(workers.len()) else {
                        break;
                    };
                    dispatch(&mut workers, id, None);
                    active.insert(id);
                    started += 1;
                    peak = peak.max(active.len());
                }
            }
            if started > 0 && live.borrow().started == 0 {
                live_snapshots += 1;
                live.send_modify(|s| {
                    s.phase = "Measuring";
                    s.started = started;
                    s.active = active.iter().copied().collect();
                });
            }
            let joined = if let Some(source) = producer.as_mut() {
                if stop.is_cancelled() {
                    source.rx.close();
                    workers.join_next().await
                } else if (source.rx.is_closed() && source.rx.is_empty())
                    || workers.len() >= self.scenario.concurrency
                {
                    workers.join_next().await
                } else {
                    tokio::select! {
                        biased;
                        ()=stop.cancelled()=>continue,
                        done=workers.join_next(), if !workers.is_empty()=>done,
                        arrival=source.rx.recv()=>{
                            if let Some(a)=arrival {
                                let id=a.id;
                                dispatch(&mut workers,id,Some(a));
                                active.insert(id);
                                started+=1;
                                peak=peak.max(active.len());
                            }
                            continue;
                        }
                    }
                }
            } else {
                workers.join_next().await
            };
            let Some(joined) = joined else {
                break;
            };
            let Observation { sample, gaps_us } = joined.map_err(|_| EngineError::Worker)?;
            active.remove(&sample.id);
            match &sample.fault {
                None => {
                    success += 1;
                    if let Some(n) = sample.output_tokens {
                        tokens += u128::from(n);
                    } else {
                        missing_output = true;
                    }
                    gaps.add(&gaps_us).map_err(|_| EngineError::Worker)?;
                    let us = |ms: f64| (ms * 1000.0).clamp(0.0, 300_000_000.0) as u64;
                    let _ = live_latency.record(us(sample.elapsed_ms));
                    if let Some(ms) = sample.first_content_ms {
                        let _ = live_first.record(us(ms));
                    }
                }
                Some(Fault::Cancelled) => cancelled += 1,
                Some(f) => {
                    failed += 1;
                    if last_errors.len() == 8 {
                        last_errors.pop_front();
                    }
                    last_errors.push_back(format!("#{:04}: {f}", sample.id + 1));
                }
            }
            out.push(sample);
            if start.elapsed().as_millis() > 0
                && (last_update.elapsed().as_millis() >= 80 || workers.is_empty())
            {
                let seconds = start.elapsed().as_secs_f64();
                live_snapshots += 1;
                live.send_replace(Live {
                    phase: "Measuring",
                    started,
                    completed: success,
                    failed,
                    cancelled,
                    active: active.iter().copied().collect(),
                    fulfilled_rate: success as f64 / seconds,
                    output_rate: (success > 0 && !missing_output)
                        .then_some(tokens as f64 / seconds),
                    latency_ms: histogram_ms(&live_latency),
                    first_content_ms: histogram_ms(&live_first),
                    gaps_ms: histogram_ms(&gaps),
                    last_errors: last_errors.clone(),
                });
                last_update = Instant::now();
            }
        }
        let elapsed = start.elapsed();
        let open_loop = match producer {
            Some(p) => Some(p.finish(started).await.map_err(|_| EngineError::Worker)?),
            None => None,
        };
        out.sort_unstable_by_key(|s| s.id);
        let metrics = calculate(&out, &gaps, elapsed.as_secs_f64());
        let interrupted =
            cancelled > 0 || (stop.is_cancelled() && started < self.scenario.requests);
        live.send_replace(Live {
            phase: if interrupted { "Cancelled" } else { "Complete" },
            started,
            completed: success,
            failed,
            cancelled,
            active: Vec::new(),
            fulfilled_rate: metrics.fulfilled_requests_per_second,
            output_rate: metrics.successful_output_tokens_per_second,
            latency_ms: metrics.latency_ms.clone(),
            first_content_ms: metrics.first_content_ms.clone(),
            gaps_ms: metrics.content_event_gap_ms.clone(),
            last_errors,
        });
        tracing::debug!(started, success, failed, cancelled, "measurement closed");
        let mut run = Run {
            schema: 1,
            pulse_version: env!("CARGO_PKG_VERSION").into(),
            started_utc,
            provenance: self.provenance,
            fixture: self.fixture,
            workload: self.workload.info.clone(),
            elapsed_ms: millis(elapsed),
            started,
            succeeded: success,
            failed,
            cancelled,
            not_started: self.scenario.requests - started,
            warmup_completed,
            warmup_failed,
            peak_in_flight: peak,
            interrupted,
            limitations: LIMITATIONS.iter().enumerate().map(|(i,s)| {
                if i==0 && open_loop.is_some(){
                    "Open-loop scheduled arrivals; bounded client queue rejects excess work instead of delaying the offered schedule.".into()
                }else{(*s).into()}
            }).collect(),
            open_loop,
            metrics,
            requests: out,
            live_snapshots: Some(live_snapshots + 1), // Final notification.
            tui_render: None,
            fingerprint: None,
            arrival_observation: None,
            scenario: (*self.scenario).clone(),
        };
        if !run.valid_accounting() {
            return Err(EngineError::Worker);
        }
        run.arrival_observation = crate::fingerprint::ArrivalObservation::from_run(&run);
        run.fingerprint = Some(crate::fingerprint::Fingerprint::capture(
            &run,
            self.execution_mode,
        ));
        Ok(run)
    }
}

impl Run {
    pub(crate) fn valid_accounting(&self) -> bool {
        if self.requests.len() != self.started
            || self.started.checked_add(self.not_started) != Some(self.scenario.requests)
            || self
                .warmup_completed
                .checked_add(self.warmup_failed)
                .is_none_or(|n| n > self.scenario.warmup)
            || self.peak_in_flight > self.scenario.concurrency
        {
            return false;
        }
        let offered = self.open_loop.as_ref().map_or(self.started, |o| o.offered);
        if offered > self.scenario.requests {
            return false;
        }
        let mut seen = vec![false; offered];
        let mut claim = |id| {
            seen.get_mut(id)
                .is_some_and(|x| !std::mem::replace(x, true))
        };
        let (mut ok, mut failed, mut cancelled) = (0, 0, 0);
        for request in &self.requests {
            if !claim(request.id) || !request.elapsed_ms.is_finite() || request.elapsed_ms < 0.0 {
                return false;
            }
            match request.fault {
                None => ok += 1,
                Some(Fault::Cancelled) => cancelled += 1,
                _ => failed += 1,
            }
        }
        if (ok, failed, cancelled) != (self.succeeded, self.failed, self.cancelled) {
            return false;
        }
        if let Some(o) = &self.open_loop {
            if self
                .started
                .checked_add(o.rejected.len())
                .and_then(|n| n.checked_add(o.abandoned_before_dispatch))
                != Some(o.offered)
                || !o.rejected.iter().all(|r| claim(r.id))
            {
                return false;
            }
            if !self.interrupted
                && (offered != self.scenario.requests || o.abandoned_before_dispatch != 0)
            {
                return false;
            }
        } else if !self.interrupted && self.not_started != 0 {
            return false;
        }
        true
    }
}
