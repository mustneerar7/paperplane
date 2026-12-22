use minisign_verify::PublicKey;
use reqwest::Url;

/// Where a release build looks for updates, and whose signature it accepts.
#[derive(Debug, Clone)]
pub struct UpdateConfig {
    pub(crate) feed: Url,
    pub(crate) keys: Vec<PublicKey>,
}

impl UpdateConfig {
    /// The settings compiled into this build. Only a release has them, so that any other build
    /// of the public sources never replaces itself with a release.
    pub fn built_in() -> Result<Option<Self>, ConfigError> {
        Self::from_build(
            option_env!("PAPERPLANE_UPDATE_FEED"),
            option_env!("PAPERPLANE_UPDATE_KEYS"),
        )
    }

    fn from_build(feed: Option<&str>, keys: Option<&str>) -> Result<Option<Self>, ConfigError> {
        let set = |value: Option<&str>| value.is_some_and(|value| !value.is_empty());
        match (feed, keys) {
            (Some(feed), Some(keys)) if set(Some(feed)) && set(Some(keys)) => {
                Self::new(feed, keys).map(Some)
            }
            _ if set(feed) || set(keys) => Err(ConfigError::Incomplete),
            _ => Ok(None),
        }
    }

    /// `keys` holds minisign public keys, separated by commas.
    pub fn new(feed: &str, keys: &str) -> Result<Self, ConfigError> {
        let feed = Url::parse(feed).map_err(|_| ConfigError::Feed)?;
        let keys = keys.split(',').map(|key| {
            let key = key.trim();
            PublicKey::from_base64(key).map_err(|_| ConfigError::Key(key.to_owned()))
        });
        Ok(Self {
            feed,
            keys: keys.collect::<Result<_, _>>()?,
        })
    }
}

/// Why the update settings of this build could not be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("the feed and the keys must be set together")]
    Incomplete,

    #[error("the feed is not an address")]
    Feed,

    #[error("not a minisign public key: {0}")]
    Key(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    const FEED: &str = "https://example.com/latest.json";
    const KEY: &str = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";

    fn from_build(feed: &str, keys: &str) -> Result<Option<UpdateConfig>, ConfigError> {
        UpdateConfig::from_build(Some(feed), Some(keys))
    }

    #[test]
    fn a_build_without_settings_has_no_updater() {
        assert!(UpdateConfig::from_build(None, None).unwrap().is_none());
        assert!(from_build("", "").unwrap().is_none());
    }

    #[test]
    fn half_the_settings_are_an_error() {
        assert_eq!(from_build(FEED, "").err(), Some(ConfigError::Incomplete));
        assert_eq!(from_build("", KEY).err(), Some(ConfigError::Incomplete));
    }

    #[test]
    fn several_keys_are_separated_by_commas() {
        let config = from_build(FEED, &format!("{KEY}, {KEY}")).unwrap().unwrap();
        assert_eq!(config.keys.len(), 2);
        let error = from_build(FEED, &format!("{KEY},nope")).err();
        assert_eq!(error, Some(ConfigError::Key("nope".to_owned())));
    }
}
