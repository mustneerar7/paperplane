use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use paperplane_core::{CoreError, CoreResult, DownloadProgress};
use reqwest::Client;
use sha2::{Digest, Sha256};
use tokio::fs::{self, File};
use tokio::io::AsyncWriteExt;
use tokio::time::sleep;

use crate::feed::{Release, network};
use crate::rejected;

const TRIES: u32 = 3;

const PAUSE: Duration = Duration::from_secs(1);

/// A downloaded file. It is deleted again unless it is kept, so that a download that fails or
/// is cancelled leaves nothing behind.
#[derive(Debug)]
pub(crate) struct Download {
    path: PathBuf,
    kept: bool,
}

impl Download {
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn keep(mut self) {
        self.kept = true;
    }
}

impl Drop for Download {
    fn drop(&mut self) {
        if !self.kept {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Downloads the release's file into the folder. The answer is exactly the file that the feed
/// was signed for.
pub(crate) async fn download(
    http: &Client,
    release: &Release,
    folder: &Path,
    progress: &DownloadProgress,
) -> CoreResult<Download> {
    let mut tries = 1;
    loop {
        match attempt(http, release, folder, progress).await {
            Err(CoreError::Network(_)) if tries < TRIES => {
                tries += 1;
                sleep(PAUSE).await;
            }
            result => return result,
        }
    }
}

async fn attempt(
    http: &Client,
    release: &Release,
    folder: &Path,
    progress: &DownloadProgress,
) -> CoreResult<Download> {
    let broken = |e: reqwest::Error| network("could not download the update", &e);
    let request = http.get(release.url.clone());
    let mut response = request.send().await.map_err(broken)?;
    if !response.status().is_success() {
        let status = response.status();
        return Err(CoreError::Network(format!(
            "the download answered {status}"
        )));
    }

    fs::create_dir_all(folder).await.map_err(not_saved)?;
    let download = Download {
        path: folder.join(format!("{}.download", release.info.version)),
        kept: false,
    };
    let mut file = File::create(&download.path).await.map_err(not_saved)?;
    let mut hash = Sha256::new();
    let mut done = 0;
    while let Some(chunk) = response.chunk().await.map_err(broken)? {
        done += chunk.len() as u64;
        if done > release.info.size {
            return Err(rejected("the download is larger than the feed says"));
        }
        hash.update(&chunk);
        file.write_all(&chunk).await.map_err(not_saved)?;
        progress(done);
    }
    file.sync_all().await.map_err(not_saved)?;

    if done < release.info.size {
        return Err(rejected("the download is smaller than the feed says"));
    }
    if !hex(&hash.finalize()).eq_ignore_ascii_case(&release.sha256) {
        return Err(rejected("the download is not the file in the feed"));
    }
    Ok(download)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    })
}

fn not_saved(error: std::io::Error) -> CoreError {
    tracing::warn!(%error, "could not save the update");
    CoreError::FileNotSaved(error.to_string())
}

#[cfg(test)]
pub(crate) fn sha256(content: &[u8]) -> String {
    hex(&Sha256::digest(content))
}
