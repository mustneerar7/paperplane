//! The Google OAuth client Paperplane signs in with: the one in `google-client.toml`, or else
//! the one `scripts/build-dmg.sh` builds into the app.
//!
//! The file lives in the app's config folder, never in the repo:
//!
//! ```toml
//! client_id = "1234-abc.apps.googleusercontent.com"
//! client_secret = "GOCSPX-..."
//! ```
//!
//! Google documents that a Desktop client's secret cannot stay confidential, so nothing
//! here depends on keeping it hidden. `Debug` still masks it, to keep it out of logs.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::Deserialize;

/// Every Google OAuth client id ends with this.
const CLIENT_ID_SUFFIX: &str = ".apps.googleusercontent.com";

#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoogleClientConfig {
    client_id: String,
    client_secret: String,
}

impl GoogleClientConfig {
    pub const FILE_NAME: &'static str = "google-client.toml";

    pub fn load(path: &Path) -> Result<Option<Self>, ConfigError> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(source) => {
                return Err(ConfigError::Read {
                    path: path.to_owned(),
                    source,
                });
            }
        };
        let config: Self = toml::from_str(&text).map_err(|source| ConfigError::Parse {
            path: path.to_owned(),
            source,
        })?;
        config.validate().map_err(|reason| ConfigError::Invalid {
            path: path.to_owned(),
            reason,
        })?;
        Ok(Some(config))
    }

    /// The client compiled into this build, if it was built with one.
    pub fn built_in() -> Option<Self> {
        Self::from_build(
            option_env!("PAPERPLANE_GOOGLE_CLIENT_ID"),
            option_env!("PAPERPLANE_GOOGLE_CLIENT_SECRET"),
        )
    }

    fn from_build(client_id: Option<&str>, client_secret: Option<&str>) -> Option<Self> {
        let config = Self {
            client_id: client_id?.to_owned(),
            client_secret: client_secret?.to_owned(),
        };
        config.validate().is_ok().then_some(config)
    }

    #[cfg(test)]
    pub(crate) fn new(client_id: &str, client_secret: &str) -> Self {
        Self {
            client_id: client_id.to_owned(),
            client_secret: client_secret.to_owned(),
        }
    }

    pub fn client_id(&self) -> &str {
        &self.client_id
    }

    pub fn client_secret(&self) -> &str {
        &self.client_secret
    }

    fn validate(&self) -> Result<(), &'static str> {
        if self.client_id.is_empty() {
            return Err("client_id is empty");
        }
        if !self.client_id.ends_with(CLIENT_ID_SUFFIX) {
            return Err("client_id should end in .apps.googleusercontent.com; \
                 copy it from the client JSON downloaded from Google Cloud");
        }
        if self.client_secret.is_empty() {
            return Err("client_secret is empty");
        }
        Ok(())
    }
}

impl fmt::Debug for GoogleClientConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GoogleClientConfig")
            .field("client_id", &self.client_id)
            .field("client_secret", &"***")
            .finish()
    }
}

/// Why `google-client.toml` could not be used.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("could not read {}", path.display())]
    Read { path: PathBuf, source: io::Error },

    #[error("{} is not a valid Google client config", path.display())]
    Parse {
        path: PathBuf,
        source: toml::de::Error,
    },

    #[error("{} is not a valid Google client config: {reason}", path.display())]
    Invalid { path: PathBuf, reason: &'static str },
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "1234-abc.apps.googleusercontent.com";

    /// Writes `text` to a config file in a fresh temp folder and loads it.
    fn load_text(text: &str) -> Result<Option<GoogleClientConfig>, ConfigError> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(GoogleClientConfig::FILE_NAME);
        fs::write(&path, text).unwrap();
        GoogleClientConfig::load(&path)
    }

    #[test]
    fn loads_the_client_id_and_secret() {
        let text = format!("client_id = \"{ID}\"\nclient_secret = \"GOCSPX-s3cret\"\n");
        let config = load_text(&text).unwrap().unwrap();
        assert_eq!(config.client_id(), ID);
        assert_eq!(config.client_secret(), "GOCSPX-s3cret");
    }

    #[test]
    fn a_missing_file_means_not_configured() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(GoogleClientConfig::FILE_NAME);
        assert!(GoogleClientConfig::load(&path).unwrap().is_none());
    }

    #[test]
    fn an_unreadable_path_is_a_read_error() {
        // A folder where the file should be cannot be read as text.
        let dir = tempfile::tempdir().unwrap();
        let result = GoogleClientConfig::load(dir.path());
        assert!(
            matches!(result, Err(ConfigError::Read { .. })),
            "{result:?}"
        );
    }

    #[test]
    fn broken_toml_is_a_parse_error() {
        let result = load_text("client_id = \"unterminated\n");
        assert!(
            matches!(result, Err(ConfigError::Parse { .. })),
            "{result:?}"
        );
    }

    #[test]
    fn a_missing_secret_is_a_parse_error() {
        let result = load_text(&format!("client_id = \"{ID}\"\n"));
        assert!(
            matches!(result, Err(ConfigError::Parse { .. })),
            "{result:?}"
        );
    }

    #[test]
    fn a_misspelt_key_is_a_parse_error() {
        let text = format!("client_id = \"{ID}\"\nclient_secret = \"s\"\nclientsecret = \"s\"\n");
        let result = load_text(&text);
        assert!(
            matches!(result, Err(ConfigError::Parse { .. })),
            "{result:?}"
        );
    }

    #[test]
    fn a_client_id_from_elsewhere_is_rejected() {
        // The project id is an easy value to paste by mistake.
        let result = load_text("client_id = \"paperplane-517706\"\nclient_secret = \"s\"\n");
        assert!(
            matches!(result, Err(ConfigError::Invalid { .. })),
            "{result:?}"
        );
    }

    #[test]
    fn an_empty_secret_is_rejected() {
        let result = load_text(&format!("client_id = \"{ID}\"\nclient_secret = \"\"\n"));
        let Err(ConfigError::Invalid { reason, .. }) = result else {
            panic!("expected Invalid, got {result:?}");
        };
        assert_eq!(reason, "client_secret is empty");
    }

    #[test]
    fn a_build_has_a_client_only_with_both_valid_values() {
        let config = GoogleClientConfig::from_build(Some(ID), Some("s")).unwrap();
        assert_eq!((config.client_id(), config.client_secret()), (ID, "s"));
        for (id, secret) in [
            (None, None),
            (Some(ID), None),
            (None, Some("s")),
            (Some(""), Some("")),
            (Some("paperplane-517706"), Some("s")),
        ] {
            assert!(GoogleClientConfig::from_build(id, secret).is_none());
        }
    }

    #[test]
    fn debug_masks_the_secret() {
        let config = GoogleClientConfig {
            client_id: ID.to_owned(),
            client_secret: "GOCSPX-s3cret".to_owned(),
        };
        let debug = format!("{config:?}");
        assert!(debug.contains(ID));
        assert!(!debug.contains("s3cret"), "{debug}");
    }
}
