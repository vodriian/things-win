use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    /// Wrong email/password, or the history key is no longer valid.
    #[error("Things Cloud rejected the credentials (HTTP {status})")]
    Auth { status: u16 },

    #[error("Things Cloud returned HTTP {status}: {body}")]
    Http { status: u16, body: String },

    #[error("network error: {0}")]
    Network(#[from] reqwest::Error),

    #[error("unexpected response from Things Cloud: {0}")]
    Decode(String),

    /// A safety cap was hit (response too large, too many pages, ...).
    #[error("sync limit exceeded: {0}")]
    Budget(String),
}

impl Error {
    pub fn is_auth(&self) -> bool {
        matches!(self, Error::Auth { .. })
    }

    /// Errors worth retrying later with backoff (network trouble, 5xx, 429).
    pub fn is_transient(&self) -> bool {
        match self {
            Error::Network(_) => true,
            Error::Http { status, .. } => *status >= 500 || *status == 429,
            _ => false,
        }
    }
}
