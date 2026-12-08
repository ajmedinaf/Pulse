# Pulse 1.2.1 release candidate

This candidate preserves the existing executable and saved report schema, and adds conservative validity checks rather than changing the workload architecture. The stricter capacity input rule rejects configurations that could never reach their requested load. Existing raw results are still readable; historical summaries are not retroactively certified.

## Install from source

Use a supported Rust toolchain from the source directory:

    cargo install --locked --path .
    pulse --version
    pulse demo --output demo.json
    pulse validate demo.json
    pulse report demo.json --format html --output demo.html

The Cargo distribution name is pulse-inference and the installed executable is pulse. Do not fetch a package named pulse from crates.io: it belongs to another project. Registry publishing is disabled.

## Verify a binary package

Extract the complete package into a clean directory, keep LICENSE and THIRD-PARTY-NOTICES.txt, and compare the ZIP's SHA-256 with the provided manifest. The demo needs no external model or language runtime. On Windows run .\pulse.exe; on Linux run ./pulse. Use the platform minimum in the packaged verification notes, not an assumed libc version. macOS is not verified by this candidate unless explicitly listed in those notes.

The source ZIP excludes Git author metadata. Public history should only be pushed after reviewing the author's publicly visible identity. No publish command is executed during candidate preparation.
