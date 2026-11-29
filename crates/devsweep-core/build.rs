use std::{path::PathBuf, process::Command};

fn git(args: &[&str]) -> Option<String> {
    let result = Command::new("git").args(args).output().ok()?;
    result
        .status
        .success()
        .then(|| String::from_utf8_lossy(&result.stdout).trim().to_owned())
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // Worktrees have a private HEAD and share the branch refs with the main checkout.
    for reference in [
        Some("HEAD".to_owned()),
        git(&["symbolic-ref", "-q", "HEAD"]),
    ]
    .into_iter()
    .flatten()
    {
        if let Some(path) = git(&["rev-parse", "--git-path", &reference]) {
            println!("cargo:rerun-if-changed={}", PathBuf::from(path).display());
        }
    }
    if let Some(commit) = git(&["rev-parse", "--verify", "HEAD"])
        && matches!(commit.len(), 40 | 64)
        && commit.bytes().all(|c| c.is_ascii_hexdigit())
    {
        println!("cargo:rustc-env=DEVSWEEP_BUILD_COMMIT={commit}");
    }
}
