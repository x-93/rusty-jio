use thiserror::Error;

#[derive(Error, Debug, Clone)]
pub enum Error {
    #[error("Channel closed")]
    ChannelClosed,
    #[error("Already subscribed")]
    AlreadySubscribed,
    #[error("General notification error: {0}")]
    General(String),
}
