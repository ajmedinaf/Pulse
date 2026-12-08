use criterion::{Criterion, criterion_group, criterion_main};
use pulse::{arrival::ArrivalConfig, metrics::nearest_rank, protocol::Framer};
use std::hint::black_box;

fn bench(c: &mut Criterion) {
    for (name, sse, event) in [
        (
            "SSE",
            true,
            "data: {\"choices\":[{\"delta\":{\"content\":\"foo\"}}]}\n\n",
        ),
        (
            "NDJSON",
            false,
            "{\"message\":{\"content\":\"foo\"},\"done\":false}\n",
        ),
    ] {
        let payload = event.repeat(256);
        c.bench_function(&format!("frame 256 {name} events"), |b| {
            b.iter(|| {
                let mut f = Framer::new(sse, 256 * 1024);
                for chunk in payload.as_bytes().chunks(128) {
                    f.push(black_box(chunk), |message| {
                        black_box(message);
                    })
                    .unwrap();
                }
            })
        });
    }
    let latencies: Vec<_> = (0..1000).rev().map(|n| f64::from(n) * 0.41).collect();
    c.bench_function("aggregate 1000 nearest-rank observations", |b| {
        b.iter(|| black_box(nearest_rank(black_box(latencies.clone()))))
    });
    let mut histogram = pulse::adapter::gap_histogram();
    for offset in 1..=1000 {
        histogram.record(offset * 410).unwrap();
    }
    c.bench_function("project live snapshot histogram percentiles", |b| {
        b.iter(|| black_box(pulse::metrics::histogram_ms(black_box(&histogram))))
    });
    let plan = ArrivalConfig {
        requests_per_second: 200.0,
        queue: 32,
        poisson_seed: Some(42),
    };
    c.bench_function("schedule 1000 seeded arrivals", |b| {
        b.iter(|| black_box(plan.schedule(black_box(1000)).unwrap()))
    });
    c.bench_function("serialize 1000 scalar observations", |b| {
        b.iter(|| black_box(serde_json::to_vec(black_box(&latencies)).unwrap()))
    });
}
criterion_group!(benches, bench);
criterion_main!(benches);
