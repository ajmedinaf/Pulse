# Contributing to Pulse

Use stable Rust and keep `Cargo.lock` in sync. Run the fmt, Clippy, test and release commands in the README. A protocol change should include a fragmented-wire test and a loopback integration test.

Keep the benchmark engine independent of the terminal and command line. Name metrics after what was observed. If a number is not measured, explain why it is absent instead of substituting zero or estimating it. Include a reproducible scenario for any performance change; a single run does not establish a regression.

Do not put real API keys, private prompts, environment files or captured provider responses in a patch. For new fixture cases, submit the smallest deterministic response that reproduces the behavior.
