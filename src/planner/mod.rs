//! Capacity planner: demand, hardware, latency and cost for serving an LLM,
//! on owned GPUs or through a hosted API. Pure functions, no I/O.
//! Formulas and assumptions: `docs/capacity-planning.md`.

pub mod calibration;
pub mod catalog;
pub mod chart;
pub mod cost;
pub mod demand;
pub mod export;
pub mod hardware;
pub mod inputs;
pub mod latency;
pub mod presets;

pub use inputs::Inputs;

use catalog::{ApiTier, GPUS, Gpu, GpuId};
use cost::OwnCost;
use demand::Demand;
use hardware::{BatchLimit, Replica};
use serde::Serialize;

const UNCALIBRATED: &str = "Own-GPU capacity is estimated, not measured, and can be far too high: \
in our one test (RX 9070 XT, Ollama, 8 parallel requests) the model predicted 3.4 times the measured throughput. \
Calibrate on your hardware before deciding.";

const MAX_REPLICAS: u32 = 100_000;
/// A hosted API wins ties: less to operate and no hardware commitment.
pub const API_PREFERENCE_MARGIN: f64 = 1.15;

#[derive(Clone, Debug, Serialize)]
pub struct OwnPlan {
    pub gpu: Gpu,
    pub replica: Replica,
    /// Replicas needed to serve the peak.
    pub serving_replicas: u32,
    /// Including the spare when high availability is on.
    pub replicas: u32,
    pub gpus: u32,
    pub utilization: f64,
    pub ttft_p95_s: f64,
    pub end_to_end_s: f64,
    pub concurrent_requests: f64,
    /// Users this fleet supports at the target utilization.
    pub users_supported: f64,
    pub cost: OwnCost,
    pub meets_objectives: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct ApiPlan {
    pub tier: ApiTier,
    pub monthly_usd: f64,
    pub ttft_p95_s: f64,
    pub end_to_end_s: f64,
    pub concurrent_requests: f64,
    pub within_rate_limit: bool,
    pub meets_objectives: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    Api,
    OnPrem,
    Neither,
}

#[derive(Clone, Debug, Serialize)]
pub struct Month {
    pub month: u32,
    pub users: f64,
    pub peak_rps: f64,
    pub api_usd: f64,
    pub own_usd: Option<f64>,
    pub gpus: Option<u32>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ScalePoint {
    pub users: f64,
    pub api_usd: f64,
    pub own_usd: Option<f64>,
    pub gpus: Option<u32>,
    /// Requests being answered at once at peak (Little's law).
    pub api_concurrent: f64,
    pub own_concurrent: Option<f64>,
    /// p95 first-token time if today's fleet had to absorb this many users.
    pub todays_fleet_ttft_s: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Plan {
    pub inputs: Inputs,
    pub demand: Demand,
    pub on_prem: Option<OwnPlan>,
    /// Why owned hardware is not an option, when it is not.
    pub on_prem_blocker: Option<String>,
    pub api: ApiPlan,
    pub choice: Choice,
    pub headline: String,
    pub reasons: Vec<String>,
    pub bottlenecks: Vec<String>,
    /// Set when own-GPU capacity comes from the model alone, not a measurement.
    pub caveat: Option<&'static str>,
    pub horizon_api_usd: f64,
    pub horizon_own_usd: Option<f64>,
    /// Smallest user count at which owning costs no more than the API.
    pub break_even_users: Option<f64>,
    pub growth: Vec<Month>,
    pub scale: Vec<ScalePoint>,
}

/// Fewest replicas that meet utilization and first-token objectives.
fn size(i: &Inputs, gpu: &Gpu, users: f64) -> Result<OwnPlan, String> {
    let replica = hardware::replica(i, gpu)?;
    let d = demand::demand(i, users);
    let needed = (d.peak_rps / replica.requests_per_s / i.target_utilization).ceil();
    if needed > f64::from(MAX_REPLICAS) {
        return Err(format!("needs more than {MAX_REPLICAS} replicas"));
    }
    let mut serving = (needed as u32).max(1);
    let floor = latency::ttft_p95_s(i, &replica, 0.0, serving);
    if floor > i.max_ttft_s {
        return Err(format!(
            "reading the prompt alone takes {floor:.1}s on {}, above the {}s first-token objective",
            gpu.label, i.max_ttft_s
        ));
    }
    while latency::ttft_p95_s(i, &replica, d.peak_rps, serving) > i.max_ttft_s {
        serving += 1 + serving / 100;
    }
    let replicas = serving + u32::from(i.high_availability);
    let gpus = replicas * replica.gpus;
    let ttft = latency::ttft_p95_s(i, &replica, d.peak_rps, serving);
    let end_to_end = ttft + (i.output_tokens - 1.0) * replica.step_s;
    let capacity_rps = f64::from(serving) * replica.requests_per_s * i.target_utilization;
    Ok(OwnPlan {
        gpu: *gpu,
        serving_replicas: serving,
        replicas,
        gpus,
        utilization: d.peak_rps / (f64::from(serving) * replica.requests_per_s),
        ttft_p95_s: ttft,
        end_to_end_s: end_to_end,
        concurrent_requests: d.peak_rps * end_to_end,
        users_supported: capacity_rps / demand::demand(i, 1.0).peak_rps,
        cost: cost::own_cost(i, gpu, gpus),
        meets_objectives: replica.stream_tokens_per_s() >= i.min_tokens_per_s
            && ttft <= i.max_ttft_s,
        replica,
    })
}

fn users_in_month(i: &Inputs, month: u32) -> f64 {
    i.users * (1.0 + i.monthly_growth).powf(f64::from(month))
}

/// The requested GPU, or the one with the lowest cost over the planning horizon.
fn pick_gpu(i: &Inputs) -> Result<Gpu, String> {
    let candidates = GPUS.iter().filter(|g| match i.gpu {
        GpuId::Auto => g.id.server_grade(),
        chosen => g.id == chosen,
    });
    let mut best: Option<(f64, Gpu)> = None;
    let mut blockers = Vec::new();
    for gpu in candidates {
        let total: Result<f64, String> = (0..i.horizon_months)
            .map(|m| {
                let plan = size(i, gpu, users_in_month(i, m))?;
                if !plan.meets_objectives {
                    return Err(format!("{} misses the latency objectives", gpu.label));
                }
                Ok(plan.cost.total_usd)
            })
            .sum();
        match total {
            Ok(total) if best.is_none_or(|(b, _)| total < b) => best = Some((total, *gpu)),
            Ok(_) => {}
            Err(reason) => blockers.push(reason),
        }
    }
    // Report the blocker from the most capable GPU tried.
    best.map(|(_, g)| g)
        .ok_or_else(|| blockers.pop().unwrap_or_else(|| "no GPU available".into()))
}

fn api_plan(i: &Inputs, users: f64) -> ApiPlan {
    let tier = cost::priced(i, catalog::api_tier(i.api_tier, i.model));
    let d = demand::demand(i, users);
    let end_to_end = tier.ttft_s + i.output_tokens / tier.tokens_per_s;
    let within = d.peak_tokens_per_minute <= tier.tpm_limit;
    ApiPlan {
        monthly_usd: cost::api_cost_usd(&tier, &d),
        ttft_p95_s: tier.ttft_s,
        end_to_end_s: end_to_end,
        concurrent_requests: d.peak_rps * end_to_end,
        within_rate_limit: within,
        meets_objectives: tier.ttft_s <= i.max_ttft_s && tier.tokens_per_s >= i.min_tokens_per_s,
        tier,
    }
}

pub fn plan(inputs: &Inputs) -> Result<Plan, String> {
    inputs.validate()?;
    let i = inputs;
    let today = demand::demand(i, i.users);
    let api = api_plan(i, i.users);
    let gpu = pick_gpu(i);
    let on_prem = gpu.as_ref().ok().and_then(|g| size(i, g, i.users).ok());
    let (gpu, blocker) = match gpu {
        Ok(g) => (Some(g), None),
        Err(e) => (None, Some(e)),
    };
    let at = |users: f64| gpu.and_then(|g| size(i, &g, users).ok());

    let growth: Vec<Month> = (0..i.horizon_months)
        .map(|month| {
            let users = users_in_month(i, month);
            let d = demand::demand(i, users);
            let own = at(users);
            Month {
                month: month + 1,
                users,
                peak_rps: d.peak_rps,
                api_usd: api_plan(i, users).monthly_usd,
                own_usd: own.as_ref().map(|p| p.cost.total_usd),
                gpus: own.map(|p| p.gpus),
            }
        })
        .collect();
    let horizon_api: f64 = growth.iter().map(|m| m.api_usd).sum();
    let horizon_own: Option<f64> = growth.iter().map(|m| m.own_usd).sum();

    let low = (i.users / 20.0).max(1.0);
    let high = (i.users * 30.0).min(10_000_000.0);
    let scale: Vec<ScalePoint> = (0..48)
        .map(|k| {
            let users = low * (high / low).powf(f64::from(k) / 47.0);
            let own = at(users);
            ScalePoint {
                users,
                api_usd: api_plan(i, users).monthly_usd,
                own_usd: own.as_ref().map(|p| p.cost.total_usd),
                gpus: own.as_ref().map(|p| p.gpus),
                api_concurrent: api_plan(i, users).concurrent_requests,
                own_concurrent: own.map(|p| p.concurrent_requests),
                todays_fleet_ttft_s: on_prem.as_ref().and_then(|p| {
                    let t = latency::ttft_p95_s(
                        i,
                        &p.replica,
                        demand::demand(i, users).peak_rps,
                        p.serving_replicas,
                    );
                    t.is_finite().then_some(t)
                }),
            }
        })
        .collect();

    let break_even = (0..=280)
        .map(|k| 10f64.powf(f64::from(k) / 40.0))
        .find(|&users| {
            at(users).is_some_and(|p| p.cost.total_usd <= api_plan(i, users).monthly_usd)
        });

    let own_ok = on_prem.as_ref().is_some_and(|p| p.meets_objectives);
    let (choice, headline, mut reasons) = recommend(i, own_ok, &api, horizon_own, horizon_api);
    if choice == Choice::Api && !api.within_rate_limit {
        reasons.push(
            "Negotiate a higher rate limit first: today's peak exceeds the assumed quota.".into(),
        );
    }
    let bottlenecks = bottlenecks(i, on_prem.as_ref(), blocker.as_deref(), &api, &growth);
    let caveat = (on_prem.is_some() && i.measured_tokens_per_s.is_none()).then_some(UNCALIBRATED);
    Ok(Plan {
        inputs: i.clone(),
        demand: today,
        on_prem,
        on_prem_blocker: blocker,
        api,
        choice,
        headline,
        reasons,
        bottlenecks,
        caveat,
        horizon_api_usd: horizon_api,
        horizon_own_usd: horizon_own,
        break_even_users: break_even,
        growth,
        scale,
    })
}

fn recommend(
    i: &Inputs,
    own_ok: bool,
    api: &ApiPlan,
    horizon_own: Option<f64>,
    horizon_api: f64,
) -> (Choice, String, Vec<String>) {
    let months = i.horizon_months;
    let money = export::money;
    let own = horizon_own.filter(|_| own_ok);
    if i.data_must_stay {
        return match own {
            Some(total) => (
                Choice::OnPrem,
                "Run it on your own GPUs".into(),
                vec![
                    "Your data must stay in house, which rules out a hosted API.".into(),
                    format!(
                        "Owned hardware costs about {} over {months} months.",
                        money(total)
                    ),
                ],
            ),
            None => (
                Choice::Neither,
                "No option meets these requirements yet".into(),
                vec![
                    "Data must stay in house, and no listed GPU meets the objectives.".into(),
                    "Try a smaller model, shorter prompts or a slower response target.".into(),
                ],
            ),
        };
    }
    match own {
        Some(total) if !api.meets_objectives || total * API_PREFERENCE_MARGIN < horizon_api => (
            Choice::OnPrem,
            "Buy GPUs and run it yourself".into(),
            vec![
                format!(
                    "Over {months} months: {} owned versus {} through an API.",
                    money(total),
                    money(horizon_api)
                ),
                if api.meets_objectives {
                    "The saving is above the 15% margin that justifies operating hardware.".into()
                } else {
                    "The hosted tier misses your latency objectives.".into()
                },
            ],
        ),
        _ if api.meets_objectives => (
            Choice::Api,
            "Start with a hosted API".into(),
            vec![
                match own {
                    Some(total) => format!(
                        "Over {months} months: {} through an API versus {} owned.",
                        money(horizon_api),
                        money(total)
                    ),
                    None => "Owned hardware cannot meet the objectives as specified.".into(),
                },
                "An API has no upfront purchase and absorbs growth and peaks.".into(),
            ],
        ),
        _ => (
            Choice::Neither,
            "No option meets these requirements yet".into(),
            vec!["Relax the latency objective or choose a different model size.".into()],
        ),
    }
}

fn bottlenecks(
    i: &Inputs,
    own: Option<&OwnPlan>,
    blocker: Option<&str>,
    api: &ApiPlan,
    growth: &[Month],
) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(b) = blocker {
        out.push(format!("Owned hardware: {b}."));
    }
    if let Some(p) = own {
        let r = &p.replica;
        out.push(match r.batch_limit {
            BatchLimit::Vram => format!(
                "VRAM: the KV cache caps each replica at {} simultaneous requests.",
                r.batch
            ),
            BatchLimit::StreamSpeed => format!(
                "Memory bandwidth: keeping {} tokens/s per user caps the batch at {}.",
                i.min_tokens_per_s, r.batch
            ),
            BatchLimit::EngineMax => format!(
                "Batching: the engine limit of {} requests per replica is reached first.",
                r.batch
            ),
            BatchLimit::Measured => format!(
                "Measured: {:.0} output tokens/s per replica at {} concurrent requests.",
                r.decode_tokens_per_s, r.batch
            ),
        });
        if r.batch_limit != BatchLimit::Measured && r.prefill_share(i) > 0.5 {
            out.push(format!(
                "Long prompts: reading them takes {:.0}% of GPU time. Prompt caching or \
                 shorter context cuts cost directly.",
                r.prefill_share(i) * 100.0
            ));
        }
        if r.gpus > 1 {
            out.push(format!(
                "Model size: one copy spans {} GPUs, so capacity grows in steps of {}.",
                r.gpus, r.gpus
            ));
        }
        if p.utilization < 0.2 {
            out.push(format!(
                "Idle hardware: peak load uses {:.0}% of the fleet; the fixed cost dominates.",
                p.utilization * 100.0
            ));
        }
    }
    let final_peak = growth.last().map_or(0.0, |m| m.peak_rps);
    let final_tpm = final_peak * 60.0 * (i.input_tokens + i.output_tokens);
    if !api.within_rate_limit {
        out.push(
            "API rate limit: today's peak exceeds the assumed tokens-per-minute limit.".into(),
        );
    } else if final_tpm > api.tier.tpm_limit {
        out.push(format!(
            "API rate limit: growth exceeds the assumed tokens-per-minute limit within {} months.",
            i.horizon_months
        ));
    }
    out
}
