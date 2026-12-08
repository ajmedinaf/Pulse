use pulse::{
    adapter::{Adapter, Fault},
    config::{Backend, Scenario},
    engine::{Engine, FixtureInfo, Live, Provenance},
    mock::{Behavior, Fixture, Mock},
    workload::Workload,
};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

fn scenario(fixture: &Mock, backend: Backend) -> Scenario {
    Scenario {
        backend,
        endpoint: format!("http://{}{}", fixture.addr, backend.path()),
        model: "pulse-demo".into(),
        requests: 8,
        concurrency: 4,
        warmup: 2,
        max_tokens: 4,
        temperature: 0.0,
        seed: Some(42),
        timeout_ms: 2500,
        include_usage: true,
    }
}
fn workload() -> Workload {
    Workload::new(vec!["unit test prompt".to_owned()]).unwrap()
}

#[tokio::test]
async fn both_protocols_report_usage_without_inventing_token_timing() {
    let fixture = Mock::start(Fixture {
        first_ms: 6,
        gap_ms: 3,
        ..Fixture::default()
    })
    .await
    .unwrap();
    for backend in [Backend::Openai, Backend::Ollama] {
        let engine = Engine::new(
            scenario(&fixture, backend),
            workload(),
            None,
            Some(FixtureInfo {
                behavior: "normal".into(),
                first_ms: 6,
                gap_ms: 3,
                slots: 4,
            }),
        )
        .unwrap();
        let run = engine
            .run(CancellationToken::new(), watch::channel(Live::default()).0)
            .await
            .unwrap();
        assert_eq!(run.succeeded, 8);
        assert_eq!(run.warmup_completed, 2);
        assert_eq!(run.peak_in_flight, 4);
        assert_eq!(run.provenance, Provenance::SyntheticFixture);
        assert_eq!(run.metrics.output_tokens_reported, Some(32));
        assert_eq!(run.metrics.input_tokens_reported, Some(24));
        assert_eq!(run.metrics.content_event_gap_ms.as_ref().unwrap().count, 24);
        assert!(run.metrics.ttft_ms.is_none());
        assert!(run.metrics.client_tpot_ms.is_none());
        assert_eq!(
            run.metrics.server_decode_ms_per_token.is_some(),
            backend == Backend::Ollama
        );
        assert_eq!(run.metrics.error_rate, Some(0.0));
    }
}

#[tokio::test]
async fn classifies_http_incomplete_and_timeout() {
    for (behavior, timeout, expect) in [
        (Behavior::HttpError, 1000, Fault::Http(429)),
        (Behavior::Incomplete, 1000, Fault::Incomplete),
        (Behavior::Normal, 5, Fault::Timeout),
    ] {
        let fixture = Mock::start(Fixture {
            behavior,
            first_ms: 40,
            gap_ms: 1,
            ..Fixture::default()
        })
        .await
        .unwrap();
        let mut s = scenario(&fixture, Backend::Openai);
        s.timeout_ms = timeout;
        let a = Adapter::new(&s, None).unwrap();
        let r = a
            .request(&s, 0, "hello", &CancellationToken::new())
            .await
            .sample;
        assert_eq!(r.fault, Some(expect));
        assert!(r.output_tokens.is_none());
    }
}

#[tokio::test]
async fn cancellation_drains_only_started_work() {
    let fixture = Mock::start(Fixture {
        first_ms: 2000,
        ..Fixture::default()
    })
    .await
    .unwrap();
    let mut s = scenario(&fixture, Backend::Ollama);
    s.warmup = 0;
    let engine = Engine::new(s, workload(), None, None).unwrap();
    let stop = CancellationToken::new();
    let (tx, mut rx) = watch::channel(Live::default());
    let task = tokio::spawn(engine.run(stop.clone(), tx));
    rx.wait_for(|x| x.started == 4).await.unwrap();
    stop.cancel();
    let run = task.await.unwrap().unwrap();
    assert!(run.interrupted);
    assert_eq!(
        (run.succeeded, run.failed, run.cancelled, run.not_started),
        (0, 0, 4, 4)
    );
    assert_eq!(run.metrics.error_rate, None);
}

#[tokio::test]
async fn requests_without_optional_usage_do_not_get_token_rates() {
    let fixture = Mock::start(Fixture {
        first_ms: 0,
        gap_ms: 0,
        ..Fixture::default()
    })
    .await
    .unwrap();
    let mut s = scenario(&fixture, Backend::Openai);
    s.include_usage = false;
    let run = Engine::new(s, workload(), None, None)
        .unwrap()
        .run(CancellationToken::new(), watch::channel(Live::default()).0)
        .await
        .unwrap();
    assert_eq!(run.succeeded, 8);
    assert!(run.metrics.successful_output_tokens_per_second.is_none());
    assert!(run.metrics.output_tokens_reported.is_none());
    assert!(run.metrics.first_content_ms.is_some());
}
