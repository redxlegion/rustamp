//! Errors produced by the user interface.

/// Failure of a user-interface operation.
#[derive(Debug, thiserror::Error)]
pub enum UiError {
    /// A snapshot could not be encoded.
    #[error("cannot encode a snapshot: {0}")]
    Encode(String),

    /// A skin definition is not usable.
    #[error("invalid skin: {0}")]
    Skin(String),

    /// The player rejected a request.
    #[error("the player rejected the request: {0}")]
    Player(String),

    /// Window hosting failed.
    #[error("window hosting failed: {0}")]
    Host(String),

    /// An action the host carries out rather than the application.
    #[error("{0}")]
    HostAction(String),
}
