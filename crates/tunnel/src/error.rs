use thiserror::Error;

#[derive(Debug, Error)]
pub enum TunnelError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("protocol/codec error: {0}")]
    Codec(String),
    #[error("connection closed")]
    Closed,
    #[error("stream open rejected by agent: {0}")]
    StreamRejected(String),
    #[error("tunnel open rejected by agent: {0}")]
    TunnelRejected(String),
    #[error("operation timed out")]
    Timeout,
}
