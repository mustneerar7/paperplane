//! Works out the app's version: the major and minor numbers from Cargo.toml, then the number of
//! commits. A build from sources without their git history has Cargo's version.
//!
//! Also checks the settings that turn the updater on. Only a release build has them, so that
//! other builds of the public sources never replace themselves with a release.

// Build scripts talk to Cargo through stdout.
#![allow(clippy::print_stdout)]

use std::env;
use std::process::Command;

use minisign_verify::PublicKey;

fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    let text = text.trim();
    (output.status.success() && !text.is_empty()).then(|| text.to_owned())
}

/// Fails the build, as a release with half an updater could not be fixed by an update.
fn check_update_settings() {
    let setting = |name: &str| {
        println!("cargo:rerun-if-env-changed={name}");
        // An unset GitHub variable arrives as an empty one.
        env::var(name).ok().filter(|value| !value.is_empty())
    };
    let feed = setting("PAPERPLANE_UPDATE_FEED");
    let keys = setting("PAPERPLANE_UPDATE_KEYS");
    assert_eq!(
        feed.is_some(),
        keys.is_some(),
        "set both PAPERPLANE_UPDATE_FEED and PAPERPLANE_UPDATE_KEYS, or neither"
    );
    if let Some(feed) = feed {
        assert!(
            feed.starts_with("https://"),
            "PAPERPLANE_UPDATE_FEED must be an https address"
        );
    }
    for key in keys.iter().flat_map(|keys| keys.split(',')) {
        assert!(
            PublicKey::from_base64(key.trim()).is_ok(),
            "PAPERPLANE_UPDATE_KEYS has a key that is not a minisign public key: {key}"
        );
    }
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
    check_update_settings();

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
