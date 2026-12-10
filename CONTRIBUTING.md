# Contributing to Pulse

Use stable Rust and keep `Cargo.lock` in sync. Run the same commands as [CI](.github/workflows/ci.yml) from the repository root:

```sh
rustup toolchain install stable --profile minimal --component rustfmt --component clippy
cargo +stable fmt --all -- --check
cargo +stable clippy --locked --all-targets --all-features -- -D warnings
cargo +stable test --locked --all-features
cargo +stable build --locked --release
```

A protocol change should include a fragmented-wire test and a loopback integration test.

Keep the benchmark engine independent of the terminal and command line. Name metrics after what was observed. If a number is not measured, explain why it is absent instead of substituting zero or estimating it. Include a reproducible scenario for any performance change; a single run does not establish a regression.

Do not put real API keys, private prompts, environment files or captured provider responses in a patch. For new fixture cases, submit the smallest deterministic response that reproduces the behavior.
