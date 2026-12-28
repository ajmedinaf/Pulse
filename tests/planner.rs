//! Each formula against arithmetic done by hand, then the planner's invariants.

use pulse::planner::{
    self, Choice, Inputs, calibration,
    catalog::{ApiTierId, GPUS, GpuId, ModelId, Quant},
    cost, demand, export,
    hardware::{self, BatchLimit},
    latency, presets,
};

#[track_caller]
fn close(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} is not within {tolerance} of {expected}"
    );
}

fn a100() -> planner::catalog::Gpu {
    GPUS.into_iter().find(|g| g.id == GpuId::A100).unwrap()
}

#[test]
fn demand_from_users() {
    let d = demand::demand(&Inputs::default(), 500.0);
    close(d.requests_per_day, 3_600.0, 1e-9); // 500 x 0.6 x 12
    close(d.average_rps, 3_600.0 / 32_400.0, 1e-12); // over 9 hours
    close(d.peak_rps, 1.0 / 3.0, 1e-12); // x 3
    close(d.input_tokens_month, 118_800_000.0, 1e-3); // 3600 x 22 x 1500
    close(d.output_tokens_month, 31_680_000.0, 1e-3);
    close(d.peak_tokens_per_minute, 38_000.0, 1e-6);
}

#[test]
fn memory_for_weights_and_kv_cache() {
    let mut i = Inputs::default();
    for (quant, gb) in [
        (Quant::Fp16, 64.0),
        (Quant::Int8, 32.0),
        (Quant::Int4, 17.6),
    ] {
        i.quant = quant;
        close(hardware::weights_gb(&i), gb, 1e-9);
    }
    // 2 x 64 layers x 8 heads x 128 x 2 bytes
    close(hardware::kv_bytes_per_token(&i), 262_144.0, 0.0);
}

#[test]
fn replica_throughput_on_a100() {
    let i = Inputs::default();
    let r = hardware::replica(&i, &a100()).unwrap();
    assert_eq!(r.gpus, 1);
    close(r.kv_gb_per_sequence, 262_144.0 * 1_900.0 / 1e9, 1e-12);
    assert_eq!(r.kv_slots, 78); // (80 x 0.9 - 1 - 32) / 0.498
    // step(b) = (32e9 + b x 262144 x 1700) / 1.4e12 + b x 64e9 / 155e12
    let step = |b: f64| (32e9 + b * 262_144.0 * 1_700.0) / 1.4e12 + b * 64e9 / 155e12;
    assert_eq!(r.batch, 37); // the largest batch still above 20 tokens/s
    assert!(step(37.0) <= 0.05 && step(38.0) > 0.05);
    assert_eq!(r.batch_limit, BatchLimit::StreamSpeed);
    close(r.step_s, step(37.0), 1e-12);
    close(r.decode_tokens_per_s, 37.0 / step(37.0), 1e-6);
    close(r.prefill_tokens_per_s, 155e12 / 64e9, 1e-6);
    let seconds = 400.0 / r.decode_tokens_per_s + 1_500.0 / r.prefill_tokens_per_s;
    close(r.requests_per_s, 1.0 / seconds, 1e-12);
}

#[test]
fn large_models_span_gpus_and_impossible_ones_are_refused() {
    let l4 = GPUS[0];
    let mut i = Inputs {
        model: ModelId::Llm70b,
        quant: Quant::Fp16,
        ..Inputs::default()
    };
    assert_eq!(hardware::replica(&i, &a100()).unwrap().gpus, 4);
    i.input_tokens = 200_000.0;
    assert!(
        hardware::replica(&i, &l4)
            .unwrap_err()
            .contains("do not fit")
    );
}

#[test]
fn queue_wait_matches_queueing_theory() {
    // M/M/1 is exact: rho / (1 - rho) x service time.
    close(latency::queue_wait_s(0.5, 1.0, 1), 1.0, 1e-12);
    // M/M/2 at rho = 0.5 is exactly 1/3; the approximation is close.
    close(latency::queue_wait_s(1.0, 1.0, 2), 1.0 / 3.0, 0.05);
    assert_eq!(latency::queue_wait_s(2.0, 1.0, 2), f64::INFINITY);
    assert_eq!(latency::queue_wait_s(0.0, 1.0, 4), 0.0);
}

#[test]
fn monthly_cost_of_owned_hardware_and_api() {
    let i = Inputs::default();
    let own = cost::own_cost(&i, &a100(), 3);
    close(own.capex_usd, 64_800.0, 1e-9); // 3 x 16000 x 1.35
    close(own.amortization_usd, 1_800.0, 1e-9);
    close(own.power_usd, 183.96, 1e-9); // 1.2 kW x 730 h x 1.4 x 0.15
    close(own.total_usd, 5_983.96, 1e-9);
    let tier = planner::catalog::api_tier(ApiTierId::Auto, ModelId::Llm32b);
    let d = demand::demand(&i, i.users);
    close(cost::api_cost_usd(&tier, &d), 245.52, 1e-9); // 118.8 x 1 + 31.68 x 4
}

#[test]
fn default_plan_recommends_the_api_and_shows_its_work() {
    let plan = planner::plan(&Inputs::default()).unwrap();
    assert_eq!(plan.choice, Choice::Api);
    let own = plan.on_prem.as_ref().unwrap();
    assert!(own.meets_objectives);
    assert_eq!(own.replicas, own.serving_replicas + 1);
    close(
        plan.horizon_api_usd,
        plan.growth.iter().map(|m| m.api_usd).sum(),
        1e-6,
    );
    assert_eq!(plan.growth.len(), 24);
    assert!(
        export::workings(&plan)
            .iter()
            .any(|l| l.contains("= 0.333"))
    );
}

#[test]
fn every_scenario_has_a_feasible_answer_and_a_reproducible_command() {
    for preset in presets::presets() {
        let plan = planner::plan(&preset.inputs).unwrap();
        assert_ne!(plan.choice, Choice::Neither, "{}", preset.id);
        if preset.inputs.data_must_stay {
            assert_eq!(plan.choice, Choice::OnPrem);
        }
        assert_eq!(
            export::command_line(&preset.inputs).replace(" --scenario internal-assistant", ""),
            if preset.id == "internal-assistant" {
                "pulse plan".to_owned()
            } else {
                format!("pulse plan --scenario {}", preset.id)
            }
        );
    }
}

#[test]
fn more_demand_never_costs_less_and_break_even_is_real() {
    let base = presets::find("back-office").unwrap().inputs;
    let plan = planner::plan(&base).unwrap();
    assert_eq!(plan.choice, Choice::OnPrem);
    for pair in plan.scale.windows(2) {
        assert!(pair[1].api_usd >= pair[0].api_usd);
        assert!(pair[1].gpus >= pair[0].gpus);
    }
    let users = plan.break_even_users.unwrap();
    let at = planner::plan(&Inputs { users, ..base }).unwrap();
    assert!(at.on_prem.unwrap().cost.total_usd <= at.api.monthly_usd);
}

#[test]
fn a_tighter_latency_objective_never_needs_fewer_gpus() {
    let loose = planner::plan(&Inputs {
        users: 5_000.0,
        gpu: GpuId::H100,
        ..Inputs::default()
    })
    .unwrap();
    let tight = planner::plan(&Inputs {
        max_ttft_s: 0.8,
        ..loose.inputs.clone()
    })
    .unwrap();
    assert!(tight.on_prem.unwrap().gpus >= loose.on_prem.unwrap().gpus);
}

#[test]
fn impossible_objectives_are_explained_not_hidden() {
    let plan = planner::plan(&Inputs {
        max_ttft_s: 0.1,
        data_must_stay: true,
        ..Inputs::default()
    })
    .unwrap();
    assert_eq!(plan.choice, Choice::Neither);
    assert!(plan.on_prem.is_none());
    assert!(plan.on_prem_blocker.unwrap().contains("first-token"));
}

#[test]
fn inputs_reject_nonsense() {
    let base = Inputs::default();
    for bad in ["users=0", "active_share=2", "pue=0.5", "users=nan"] {
        let result = base.with_overrides(&[bad]).and_then(|i| planner::plan(&i));
        assert!(result.is_err(), "{bad}");
    }
    assert!(base.with_overrides(&["userz=3"]).is_err());
    assert!(base.with_overrides(&["users"]).is_err());
    let changed = base.with_overrides(&["users=42", "quant=int4"]).unwrap();
    assert_eq!((changed.users, changed.quant), (42.0, Quant::Int4));
}

#[test]
fn calibration_uses_a_committed_pulse_study() {
    let bytes = std::fs::read("docs/data/cpu-pilot-short/capacity.json").unwrap();
    let measured = calibration::from_json(&bytes).unwrap();
    assert!(measured.source.contains("gemma3:4b"));
    let mut inputs = Inputs {
        users: 20.0,
        output_tokens: 24.0,
        max_ttft_s: 10.0,
        min_tokens_per_s: 1.0,
        ..Inputs::default()
    };
    measured.apply(&mut inputs);
    assert!(planner::plan(&inputs).unwrap_err().contains("set gpu"));
    inputs.gpu = GpuId::L4;
    let own = planner::plan(&inputs).unwrap().on_prem.unwrap();
    assert_eq!(own.replica.batch_limit, BatchLimit::Measured);
    close(own.replica.decode_tokens_per_s, measured.tokens_per_s, 1e-9);
}

/// The README figures are generated output. Regenerate them with
/// `PULSE_UPDATE_FIGURES=1 cargo test --test planner readme_figures`.
#[cfg(target_os = "linux")]
#[test]
fn readme_figures_match_the_model() {
    for (scenario, chart, file) in [
        ("back-office", "cost", "cost"),
        ("back-office", "vram", "vram"),
        ("internal-assistant", "latency", "saturation"),
    ] {
        let plan = planner::plan(&presets::find(scenario).unwrap().inputs).unwrap();
        let svg = planner::chart::charts(&plan)
            .into_iter()
            .find(|c| c.id == chart)
            .unwrap()
            .svg
            + "\n";
        let path = format!("docs/media/plan/{file}.svg");
        if std::env::var_os("PULSE_UPDATE_FIGURES").is_some() {
            std::fs::write(&path, &svg).unwrap();
        }
        let committed = std::fs::read_to_string(&path).unwrap();
        assert!(committed == svg, "{path} is stale");
    }
}

#[test]
fn a_desktop_card_is_only_used_when_named() {
    let mut inputs = Inputs {
        model: pulse::planner::catalog::ModelId::Llm4b,
        ..Inputs::default()
    };
    let auto = planner::plan(&inputs).unwrap();
    assert!(auto.on_prem.unwrap().gpu.id.server_grade());
    inputs.gpu = GpuId::Rx9070xt;
    let own = planner::plan(&inputs).unwrap().on_prem.unwrap();
    assert_eq!(own.gpu.id, GpuId::Rx9070xt);
}

#[test]
fn only_an_unmeasured_plan_warns_about_capacity() {
    let mut inputs = Inputs {
        gpu: GpuId::H100,
        ..Inputs::default()
    };
    assert!(planner::plan(&inputs).unwrap().caveat.is_some());
    inputs.measured_tokens_per_s = Some(900.0);
    inputs.measured_concurrency = Some(16);
    assert!(planner::plan(&inputs).unwrap().caveat.is_none());
}
