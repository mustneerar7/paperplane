//! Swaps `Paperplane.app` for the one in a release's DMG.
//!
//! The Keychain ties a saved password to the exact build that saved it, unless Apple issued the
//! app's certificate. The new version could not read the sign-ins without a prompt, so the old
//! one hands them over, and the new one saves them again as its own.

use std::fs;
use std::io::{Read as _, Write as _};
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread::sleep;
use std::time::{Duration, Instant};

use paperplane_core::{CoreError, CoreResult, StagedUpdate, UpdateInfo, UpdateSupport};
use rustix::fs::{Access, access};

use super::{Installer, SignIns};
use crate::{TAKE_OVER, rejected};

const APP: &str = "Paperplane.app";
const PROGRAM: &str = "Contents/MacOS/paperplane";

/// macOS scans a program the first time it starts, which can take a while.
const FIRST_START: Duration = Duration::from_secs(60);

/// The user waits for this one, and macOS has scanned the program by then.
const HAND_OVER: Duration = Duration::from_secs(10);

pub(super) struct MacInstaller {
    /// The app to replace. The user may have renamed or moved it.
    bundle: PathBuf,
    sign_ins: SignIns,
}

impl MacInstaller {
    /// `None` when the app cannot replace itself where it is.
    pub(super) fn for_this_app(folder: &Path, sign_ins: SignIns) -> Option<Self> {
        let bundle = bundle_of(&std::env::current_exe().ok()?)?;
        let replaceable = is_replaceable(&bundle, folder);
        if !replaceable {
            tracing::info!(bundle = %bundle.display(), "the app cannot replace itself here");
        }
        replaceable.then_some(Self { bundle, sign_ins })
    }
}

fn bundle_of(program: &Path) -> Option<PathBuf> {
    let bundle = program.ancestors().nth(3)?;
    (bundle.extension()? == "app").then(|| bundle.to_owned())
}

fn is_replaceable(bundle: &Path, folder: &Path) -> bool {
    // macOS runs a downloaded app that was never moved from a read-only copy.
    let is_copy = bundle
        .components()
        .any(|c| c.as_os_str() == "AppTranslocation");
    let writable = |path: &Path| access(path, Access::WRITE_OK).is_ok();
    let disk = |path: &Path| fs::metadata(path).ok().map(|m| m.dev());
    let Some(parent) = bundle.parent() else {
        return false;
    };
    // The folder may not exist yet. Renaming works only within one disk.
    let existing = folder.ancestors().find(|path| path.exists());
    !is_copy
        && writable(parent)
        && writable(bundle)
        && disk(bundle).is_some()
        && disk(bundle) == existing.and_then(disk)
}

impl Installer for MacInstaller {
    fn support(&self) -> UpdateSupport {
        UpdateSupport::Installs
    }

    fn stage(&self, file: &Path, update: &UpdateInfo) -> CoreResult<Arc<dyn StagedUpdate>> {
        // One folder per version, as an older one may still be waiting for the app to quit.
        let folder = file.with_file_name(&update.version);
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).map_err(not_unpacked)?;
        let app = folder.join(APP);
        let staged = unpack(file, &folder, &app)
            .and_then(|()| check(&app, &update.version))
            // Also proves that it starts on this Mac, while the old version is still in place.
            .and_then(|()| take_over(&app, "", FIRST_START));
        if let Err(error) = staged {
            let _ = fs::remove_dir_all(&folder);
            return Err(error);
        }
        Ok(Arc::new(Staged {
            app,
            old: folder.join("old.app"),
            bundle: self.bundle.clone(),
            sign_ins: self.sign_ins.clone(),
        }))
    }
}

/// Copies the app out of the DMG.
fn unpack(dmg: &Path, folder: &Path, app: &Path) -> CoreResult<()> {
    let volume = folder.join("volume");
    fs::create_dir(&volume).map_err(not_unpacked)?;
    let attach = Command::new("/usr/bin/hdiutil")
        .args(["attach", "-quiet", "-nobrowse", "-readonly", "-noautoopen"])
        .arg("-mountpoint")
        .args([&volume, dmg])
        .output();
    succeeded("could not open the update", attach)?;
    let copy = Command::new("/usr/bin/ditto")
        .args([&volume.join(APP), app])
        .output();
    let detach = Command::new("/usr/bin/hdiutil")
        .args(["detach", "-quiet", "-force"])
        .arg(&volume)
        .output();
    if let Err(error) = succeeded("could not close the update", detach) {
        tracing::warn!(%error, "the update's disk image stays open");
    }
    succeeded("could not copy the update", copy).map(|_| ())
}

/// The feed's signature already vouches for the file. This finds a release that was built wrong.
fn check(app: &Path, version: &str) -> CoreResult<()> {
    let verify = Command::new("/usr/bin/codesign")
        .args(["--verify", "--strict"])
        .arg(app)
        .output();
    succeeded("the app is damaged", verify)?;
    let built = Command::new("/usr/bin/plutil")
        .args(["-extract", "CFBundleShortVersionString", "raw"])
        .arg(app.join("Contents/Info.plist"))
        .output();
    let built = succeeded("the app has no version", built)?;
    if built.trim() != version {
        return Err(rejected(format!("the app is version {}", built.trim())));
    }
    Ok(())
}

fn succeeded(what: &str, output: std::io::Result<std::process::Output>) -> CoreResult<String> {
    let output = output.map_err(|error| rejected(format!("{what}: {error}")))?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        return Err(rejected(format!("{what}: {}", error.trim())));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn not_unpacked(error: std::io::Error) -> CoreError {
    tracing::warn!(%error, "could not unpack the update");
    CoreError::FileNotSaved(error.to_string())
}

/// Starts the app's program only to save these sign-ins as its own.
fn take_over(app: &Path, sign_ins: &str, limit: Duration) -> CoreResult<()> {
    let failed = |error: std::io::Error| rejected(format!("the new version did not run: {error}"));
    let mut child = Command::new(app.join(PROGRAM))
        .arg(TAKE_OVER)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(failed)?;
    // Dropping the pipe tells the program that this was all. If it ended early, its exit code
    // says more than the broken pipe.
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(sign_ins.as_bytes());
    }
    let deadline = Instant::now() + limit;
    let status = loop {
        match child.try_wait().map_err(failed)? {
            Some(status) => break status,
            None if Instant::now() > deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(rejected("the new version did not answer"));
            }
            None => sleep(Duration::from_millis(10)),
        }
    };
    if status.success() {
        return Ok(());
    }
    let mut error = String::new();
    if let Some(mut stderr) = child.stderr.take() {
        let _ = stderr.read_to_string(&mut error);
    }
    Err(rejected(format!(
        "the new version ended with {status}: {}",
        error.trim()
    )))
}

struct Staged {
    app: PathBuf,
    /// Where the replaced version goes. It still runs, and the next start deletes it.
    old: PathBuf,
    bundle: PathBuf,
    sign_ins: SignIns,
}

impl StagedUpdate for Staged {
    fn restart_path(&self) -> Option<PathBuf> {
        Some(self.bundle.clone())
    }

    fn install(&self, _restart: bool) -> CoreResult<()> {
        let failed = |error: std::io::Error| CoreError::FileNotSaved(error.to_string());
        fs::rename(&self.bundle, &self.old).map_err(failed)?;
        if let Err(error) = fs::rename(&self.app, &self.bundle) {
            fs::rename(&self.old, &self.bundle).map_err(failed)?;
            return Err(failed(error));
        }
        // Without them the new version still works: macOS asks for the Keychain password.
        if let Err(error) = take_over(&self.bundle, &(self.sign_ins)(), HAND_OVER) {
            tracing::warn!(%error, "could not hand the sign-ins to the new version");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use tempfile::TempDir;

    use super::*;

    /// Saves what it is handed, as the app would in the Keychain.
    const TAKES_OVER: &str = "[ \"$1\" = --take-over ] && cat >>\"$0.taken\"";

    fn run(program: &str, args: &[&Path], more: &[&str]) {
        let output = Command::new(program).args(more).args(args).output();
        succeeded(program, output).unwrap();
    }

    /// An app whose program is a script.
    fn build(app: &Path, version: &str, script: &str) {
        fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        let program = app.join(PROGRAM);
        fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let plist = format!(
            "<plist version=\"1.0\"><dict>\
             <key>CFBundleIdentifier</key><string>dev.paperplane.Test</string>\
             <key>CFBundleExecutable</key><string>paperplane</string>\
             <key>CFBundleShortVersionString</key><string>{version}</string></dict></plist>"
        );
        fs::write(app.join("Contents/Info.plist"), plist).unwrap();
        run("/usr/bin/codesign", &[app], &["--force", "--sign", "-"]);
    }

    struct Setup {
        dir: TempDir,
        installer: MacInstaller,
    }

    impl Setup {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let bundle = dir.path().join("Applications/My Mail.app");
            build(&bundle, "0.1.87", "exit 0");
            fs::create_dir(dir.path().join("updates")).unwrap();
            let sign_ins: SignIns = Arc::new(|| "the sign-ins".to_owned());
            let installer = MacInstaller { bundle, sign_ins };
            Self { dir, installer }
        }

        /// Stages 0.1.90 from a DMG with an app of this version.
        fn stage(&self, version: &str, script: &str) -> CoreResult<Arc<dyn StagedUpdate>> {
            let source = self.dir.path().join("source");
            build(&source.join(APP), version, script);
            let made = self.dir.path().join("made.dmg");
            let args = ["create", "-quiet", "-fs", "HFS+", "-srcfolder"];
            run("/usr/bin/hdiutil", &[&source, &made], &args);
            let file = self.updates().join("0.1.90.download");
            fs::rename(made, &file).unwrap();
            let update = UpdateInfo {
                version: "0.1.90".to_owned(),
                notes_url: String::new(),
                notes: None,
                size: 1,
            };
            self.installer.stage(&file, &update)
        }

        fn updates(&self) -> PathBuf {
            self.dir.path().join("updates")
        }

        fn installed(&self) -> String {
            fs::read_to_string(self.installer.bundle.join("Contents/Info.plist")).unwrap()
        }
    }

    #[test]
    #[ignore = "the Release workflow runs it on the DMG it has built"]
    fn manual_built_dmg_replaces_an_installed_app() {
        let var = |name| std::env::var(name).unwrap();
        let mut s = Setup::new();
        let dmg = s.updates().join("built.download");
        fs::copy(var("PAPERPLANE_BUILT_DMG"), &dmg).unwrap();
        let update = UpdateInfo {
            version: var("PAPERPLANE_BUILT_VERSION"),
            notes_url: String::new(),
            notes: None,
            size: 1,
        };
        s.installer.sign_ins = Arc::new(String::new);
        let staged = s.installer.stage(&dmg, &update).unwrap();
        staged.install(true).unwrap();
        check(&s.installer.bundle, &update.version).unwrap();
    }

    #[test]
    fn the_new_version_takes_the_place_and_the_sign_ins_of_the_old_one() {
        let s = Setup::new();
        let staged = s.stage("0.1.90", TAKES_OVER).unwrap();
        assert!(s.installed().contains("0.1.87"));
        assert_eq!(staged.restart_path(), Some(s.installer.bundle.clone()));

        staged.install(true).unwrap();
        assert!(s.installed().contains("0.1.90"));
        let taken = s.installer.bundle.join(format!("{PROGRAM}.taken"));
        assert_eq!(fs::read_to_string(taken).unwrap(), "the sign-ins");
        let volume = s.updates().join("0.1.90/volume");
        assert_eq!(fs::read_dir(volume).unwrap().count(), 0, "still open");
    }

    #[test]
    fn a_new_version_that_is_wrong_or_does_not_start_is_refused() {
        let s = Setup::new();
        for (version, script) in [("0.1.89", TAKES_OVER), ("0.1.90", "echo no >&2; exit 1")] {
            let staged = s.stage(version, script);
            assert!(matches!(staged.err(), Some(CoreError::UpdateRejected(_))));
            assert!(!s.updates().join("0.1.90").exists());
        }
        assert!(s.installed().contains("0.1.87"));
    }

    #[test]
    fn the_old_version_stays_when_the_new_one_is_gone() {
        let s = Setup::new();
        let staged = s.stage("0.1.90", TAKES_OVER).unwrap();
        fs::remove_dir_all(s.updates().join("0.1.90").join(APP)).unwrap();
        assert!(staged.install(false).is_err());
        assert!(s.installed().contains("0.1.87"));
    }

    #[test]
    fn a_program_that_hangs_is_stopped() {
        let s = Setup::new();
        let app = s.dir.path().join(APP);
        build(&app, "0.1.90", "exec sleep 60");
        let started = Instant::now();
        assert!(take_over(&app, "", Duration::from_millis(300)).is_err());
        assert!(started.elapsed() < Duration::from_secs(30));
    }

    #[test]
    fn an_app_replaces_itself_only_where_it_may() {
        let s = Setup::new();
        let (bundle, updates) = (&s.installer.bundle, s.updates());
        assert!(is_replaceable(bundle, &updates.join("not/there/yet")));

        let copy = s.dir.path().join("AppTranslocation/d/Paperplane.app");
        fs::create_dir_all(&copy).unwrap();
        assert!(!is_replaceable(&copy, &updates));

        let parent = bundle.parent().unwrap();
        fs::set_permissions(parent, fs::Permissions::from_mode(0o555)).unwrap();
        let locked = is_replaceable(bundle, &updates);
        fs::set_permissions(parent, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(!locked);

        assert_eq!(bundle_of(&bundle.join(PROGRAM)).as_ref(), Some(bundle));
        assert_eq!(bundle_of(Path::new("/src/target/debug/paperplane")), None);
    }
}
