//! The concurrency figure in the README is generated output too. Regenerate with
//! `PULSE_UPDATE_FIGURES=1 cargo test --test figures`.

#[cfg(target_os = "linux")]
#[test]
fn concurrency_figure_matches_the_model() {
    use pulse::planner::{chart, plan, presets};
    let plan = plan(&presets::find("back-office").unwrap().inputs).unwrap();
    let svg = chart::charts(&plan)
        .into_iter()
        .find(|c| c.id == "concurrency")
        .unwrap()
        .svg
        + "\n";
    let path = "docs/media/plan/concurrency.svg";
    if std::env::var_os("PULSE_UPDATE_FIGURES").is_some() {
        std::fs::write(path, &svg).unwrap();
    }
    assert!(
        std::fs::read_to_string(path).unwrap() == svg,
        "{path} is stale"
    );
}
