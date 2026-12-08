use pulse::{
    config::{Backend, Scenario},
    engine::{Engine, Live},
    mock::{Fixture, Mock},
    report::{self, Format},
    workload::Workload,
};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

#[tokio::test]
async fn exports_round_trip_and_escape_untrusted_fields() {
    let mock = Mock::start(Fixture {
        first_ms: 0,
        gap_ms: 0,
        ..Fixture::default()
    })
    .await
    .unwrap();
    let s = Scenario {
        backend: Backend::Openai,
        endpoint: format!("http://{}/v1/chat/completions", mock.addr),
        model: "=SUM(1,2)<script>\u{0026}|".into(),
        requests: 1,
        concurrency: 1,
        warmup: 0,
        max_tokens: 1,
        temperature: 0.0,
        seed: None,
        timeout_ms: 1000,
        include_usage: true,
    };
    let run = Engine::new(
        s,
        Workload::new(vec!["sensitive prompt".into()]).unwrap(),
        None,
        None,
    )
    .unwrap()
    .run(CancellationToken::new(), watch::channel(Live::default()).0)
    .await
    .unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("pulse.json");
    report::write_new(&path, &run, Format::Json).unwrap();
    assert!(report::write_new(&path, &run, Format::Json).is_err());
    let saved = report::load(&path).unwrap();
    assert_eq!(saved.requests.len(), 1);
    assert_eq!(report::compare(&saved, &run).unwrap().lines.len(), 6);
    let html = String::from_utf8(report::render(&run, Format::Html).unwrap()).unwrap();
    assert!(html.contains("&lt;script&gt;"));
    assert!(!html.contains("<script>"));
    let md = String::from_utf8(report::render(&run, Format::Markdown).unwrap()).unwrap();
    assert!(md.contains("\\|"));
    let csv = String::from_utf8(report::render(&run, Format::Csv).unwrap()).unwrap();
    assert!(csv.contains("'=SUM"));
    for format in [Format::Json, Format::Csv, Format::Markdown, Format::Html] {
        assert!(
            !String::from_utf8(report::render(&run, format).unwrap())
                .unwrap()
                .contains("sensitive prompt")
        );
    }
}
