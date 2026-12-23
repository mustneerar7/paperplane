//! Works out the app's version: the major and minor numbers from Cargo.toml, then the number of
//! commits. A build from sources without their git history has Cargo's version.
//!
//! Also checks the settings that turn the updater on. Only a release build has them, so that
//! other builds of the public sources never replace themselves with a release.
//!
//! On Windows it also puts the icon, name and version into the program.

// Build scripts talk to Cargo through stdout.
#![allow(clippy::print_stdout)]

use std::env;
use std::path::Path;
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

/// GPUI gives its windows the icon with the number 1.
fn add_windows_resources(version: &str) {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let var = |name: &str| env::var(name).expect("Cargo sets it");
    let manifest_dir = var("CARGO_MANIFEST_DIR");
    let icon = Path::new(&manifest_dir).join("../../packaging/windows/AppIcon.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    let icon = icon.display().to_string().replace('\\', "/");
    let numbers = version.replace('.', ",");
    let text = format!(
        r#"1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {numbers},0
PRODUCTVERSION {numbers},0
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "Paperplane"
      VALUE "FileDescription", "Paperplane"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "paperplane"
      VALUE "OriginalFilename", "Paperplane.exe"
      VALUE "ProductName", "Paperplane"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );
    let file = Path::new(&var("OUT_DIR")).join("paperplane.rc");
    std::fs::write(&file, text).expect("OUT_DIR can be written to");
    embed_resource::compile(&file, embed_resource::NONE)
        .manifest_required()
        .expect("the Windows SDK compiles resources");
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
    add_windows_resources(&version);
    println!("cargo:rustc-env=PAPERPLANE_VERSION={version}");
}
