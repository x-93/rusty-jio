use thiserror::Error;

#[derive(Error, Debug, Clone, PartialEq, Eq)]
pub enum TxScriptError {
    #[error("Signature script is not push-only")]
    SignatureScriptNotPushOnly,

    #[error("Signature verification failed: nullfail violation")]
    NullFail,

    #[error("Script evaluated to false")]
    EvalFalse,

    #[error("Stack error: {0}")]
    Stack(String),

    #[error("Invalid signature")]
    InvalidSignature,

    #[error("General script error: {0}")]
    General(String),
}
