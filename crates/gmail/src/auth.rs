//! Google sign-in: the auth URL (step 03), the code exchange (step 05) and token refresh
//! (step 09) all hang off [`GoogleAuth`].

use crate::config::GoogleClientConfig;

#[derive(Debug, Clone)]
pub struct GoogleAuth {
    config: GoogleClientConfig,
    #[allow(
        dead_code,
        reason = "token calls arrive with the code exchange in step 05"
    )]
    http: reqwest::Client,
}

impl GoogleAuth {
    pub fn new(config: GoogleClientConfig, http: reqwest::Client) -> Self {
        Self { config, http }
    }

    pub fn client_id(&self) -> &str {
        self.config.client_id()
    }
}
