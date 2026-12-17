use thiserror::Error;

/// Unified error type for all Tabloom v2 core operations.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum TabloomError {
    #[error("invalid configuration: {0}")]
    InvalidConfig(String),

    #[error("invalid URL '{0}': {1}")]
    InvalidUrl(String, String),

    #[error("invalid proxy '{0}': {1}")]
    InvalidProxy(String, String),

    #[error("serialization error: {0}")]
    Serialization(String),

    #[error("engine already running")]
    AlreadyRunning,

    #[error("engine not running")]
    NotRunning,

    #[error("platform '{platform}' does not support feature '{feature}'")]
    UnsupportedPlatformFeature { platform: String, feature: String },

    #[error("CDP protocol error: {0}")]
    Cdp(String),

    #[error("network error: {0}")]
    Network(String),
}

pub type Result<T> = std::result::Result<T, TabloomError>;

impl From<serde_json::Error> for TabloomError {
    fn from(err: serde_json::Error) -> Self {
        Self::Serialization(crate::proxy::redact_urls_in_text(&err.to_string()))
    }
}
