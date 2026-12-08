use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=PULSE_BUILD_COMMIT");
    println!("cargo:rerun-if-changed=.git/HEAD");
    if let Ok(head) = std::fs::read_to_string(".git/HEAD")
        && let Some(reference) = head.trim().strip_prefix("ref: refs/heads/")
    {
        println!("cargo:rerun-if-changed=.git/refs/heads/{reference}");
    }
    let declared = std::env::var("PULSE_BUILD_COMMIT").ok();
    // Only consult Git inside the project itself, not a parent repository of a source archive.
    let commit = declared.or_else(|| {
        std::fs::metadata(".git").ok()?;
        let out = Command::new("git")
            .args(["rev-parse", "HEAD"])
            .output()
            .ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
    });
    if let Some(commit) =
        commit.filter(|s| s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        println!("cargo:rustc-env=PULSE_BUILD_COMMIT={commit}");
    }
}
