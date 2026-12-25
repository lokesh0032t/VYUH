use thiserror::Error;

#[derive(Debug, Error)]
pub enum TunError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("insufficient privileges: {0}")]
    Privilege(String),
    #[error("invalid interface name: {0}")]
    InvalidName(String),
    #[error("ioctl {op} failed: {source}")]
    Ioctl {
        op: &'static str,
        source: std::io::Error,
    },
    #[error("not implemented on this platform: {0}")]
    Unimplemented(String),
}
