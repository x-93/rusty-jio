use crate::tx::TransactionOutpoint;
use jio_txscript_errors::TxScriptError;
use thiserror::Error;

#[derive(Error, Debug, Clone, PartialEq, Eq)]
pub enum TxRuleError {
    #[error("Transaction is missing input spending {0:?}")]
    MissingTxOut(TransactionOutpoint),

    #[error("Transaction is missing input spending outpoints")]
    MissingTxOutpoints,

    #[error("Transaction mass {0} exceeds max allowed {1}")]
    ExceedsMassLimit(u64, u64),

    #[error("Transaction signature verification failed at input {0}")]
    InvalidSignature(usize),

    #[error("Signature invalid: {0}")]
    SignatureInvalid(TxScriptError),

    #[error("Transaction fee below minimum")]
    InsufficientFee,

    #[error("Coinbase transaction in non-coinbase position")]
    UnexpectedCoinbase,

    #[error("Immature coinbase output spent at input {0} outpoint {1:?}, block DAA {2}, POV DAA {3}, maturity {4}")]
    ImmatureCoinbaseSpend(usize, TransactionOutpoint, u64, u64, u64),

    #[error("Input amount overflow")]
    InputAmountOverflow,

    #[error("Input amount exceeds max sompi limit")]
    InputAmountTooHigh,

    #[error("Spend too high: outputs {0} > inputs {1}")]
    SpendTooHigh(u64, u64),

    #[error("Sequence lock conditions are not met")]
    SequenceLockConditionsAreNotMet,

    #[error("Wrong sig op count at input {0}: expected {1}, calculated {2}")]
    WrongSigOpCount(usize, u64, u64),

    #[error("Coinbase payload script public key exceeds max len")]
    CoinbasePayloadScriptPublicKeyTooLong,

    #[error("Coinbase payload exceeds max len")]
    CoinbasePayloadTooLong,

    #[error("Coinbase transaction has {0} inputs")]
    CoinbaseHasInputs(usize),

    #[error("Coinbase transaction has {0} outputs, max allowed {1}")]
    CoinbaseTooManyOutputs(usize, u64),

    #[error("Coinbase script public key at output {0} is too long")]
    CoinbaseScriptPublicKeyTooLong(usize),

    #[error("Transaction has no inputs")]
    NoTxInputs,

    #[error("Transaction inputs {0} exceed max allowed {1}")]
    TooManyInputs(usize, usize),

    #[error("Transaction outputs {0} exceed max allowed {1}")]
    TooManyOutputs(usize, usize),

    #[error("Signature script exceeds max length")]
    SignatureScriptTooLong,

    #[error("Script public key exceeds max length")]
    ScriptPublicKeyTooLong,

    #[error("Transaction input {0} signature script exceeds max length {1}")]
    TooBigSignatureScript(usize, usize),

    #[error("Transaction output {0} script public key exceeds max length {1}")]
    TooBigScriptPublicKey(usize, usize),

    #[error("Duplicate transaction inputs spending same outpoint")]
    TxDuplicateInputs,

    #[error("Transaction has gas")]
    TxHasGas,

    #[error("Non-coinbase transaction has non-empty payload")]
    NonCoinbaseTxHasPayload,

    #[error("Unknown transaction version: {0}")]
    UnknownTxVersion(u16),

    #[error("Transaction output {0} value is zero")]
    TxOutZero(usize),

    #[error("Transaction output {0} value exceeds maximum allowed")]
    TxOutTooHigh(usize),

    #[error("Outputs total value overflowed")]
    OutputsValueOverflow,

    #[error("Total transaction output value exceeds maximum allowed")]
    TotalTxOutTooHigh,

    #[error("Transaction input {0} is not finalized")]
    NotFinalized(usize),
}

pub type TxResult<T> = Result<T, TxRuleError>;
