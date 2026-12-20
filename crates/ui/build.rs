//! Works out the version that Settings shows: the major and minor numbers from Cargo.toml, then
//! the number of commits. A build from sources without their git history shows Cargo's version.

// Build scripts talk to Cargo through stdout.
#![allow(clippy::print_stdout)]

use std::env;
use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    let text = text.trim();
    (output.status.success() && !text.is_empty()).then(|| text.to_owned())
}

fn main() {
    // Git appends to this file at every commit, checkout and pull.
    if let Some(log) = git(&[
        "rev-parse",
        "--path-format=absolute",
        "--git-path",
        "logs/HEAD",
    ]) {
        println!("cargo:rerun-if-changed={log}");
    }
    println!("cargo:rerun-if-changed=build.rs");

    let var = |name: &str| env::var(name).unwrap_or_default();
    let version = match git(&["rev-list", "--count", "HEAD"]) {
        Some(commits) => format!(
            "{}.{}.{commits}",
            var("CARGO_PKG_VERSION_MAJOR"),
            var("CARGO_PKG_VERSION_MINOR")
        ),
        None => var("CARGO_PKG_VERSION"),
    };
    println!("cargo:rustc-env=PAPERPLANE_VERSION={version}");
}
