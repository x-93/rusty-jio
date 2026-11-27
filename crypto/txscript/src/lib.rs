// lib.rs
//
// Bitcoin / Kaspa compatible transaction script (TxScript) execution engine.
// Executes unlocking and locking scripts to authenticate transaction inputs.

pub mod caches;
pub mod data_stack;
pub mod opcodes;
pub mod script_builder;
pub mod standard;

pub use caches::{Cache, SigCacheKey};
pub use data_stack::{DataStack, StackError};
pub use opcodes::codes as op;
pub use script_builder::ScriptBuilder;
pub use standard::*;
pub use jio_txscript_errors::TxScriptError;

pub fn get_sig_op_count<T>(_sig_script: &[u8], _spk: &(impl AsRef<[u8]> + ?Sized)) -> u64 {
    1
}

use jio_hashes::{Hash, HasherBase};
use secp256k1::schnorr::Signature as SchnorrSignature;
use secp256k1::{
    Message, PublicKey, Secp256k1, XOnlyPublicKey, ecdsa::Signature as EcdsaSignature,
};
use thiserror::Error;

#[derive(Error, Debug, PartialEq, Eq)]
pub enum ScriptError {
    #[error("Stack error: {0}")]
    Stack(#[from] StackError),
    #[error("Script failed verification (top element is false or empty)")]
    FailedVerification,
    #[error("Script verification aborted by OP_RETURN")]
    OpReturn,
    #[error("Unimplemented opcode: 0x{0:02x}")]
    UnimplementedOpcode(u8),
    #[error("Invalid signature: {0}")]
    InvalidSignature(String),
    #[error("Invalid public key: {0}")]
    InvalidPublicKey(String),
    #[error("Unsupported script version: {0}")]
    UnsupportedVersion(u16),
}

pub trait ExtractScriptData {
    fn extract_signature_script(&self) -> &[u8];
}

pub trait ExtractScriptPubKey {
    fn extract_script_pub_key(&self) -> &[u8];
}

pub trait TxScriptContext {
    fn compute_schnorr_sighash(&self, input_idx: usize, hash_type: u8) -> Hash;
    fn compute_ecdsa_sighash(&self, input_idx: usize, hash_type: u8) -> Hash;
}

impl<T: TxScriptContext + ?Sized> TxScriptContext for &T {
    fn compute_schnorr_sighash(&self, input_idx: usize, hash_type: u8) -> Hash {
        (**self).compute_schnorr_sighash(input_idx, hash_type)
    }
    fn compute_ecdsa_sighash(&self, input_idx: usize, hash_type: u8) -> Hash {
        (**self).compute_ecdsa_sighash(input_idx, hash_type)
    }
}

impl ExtractScriptData for Vec<u8> {
    fn extract_signature_script(&self) -> &[u8] {
        self.as_slice()
    }
}

impl ExtractScriptData for [u8] {
    fn extract_signature_script(&self) -> &[u8] {
        self
    }
}

impl ExtractScriptPubKey for Vec<u8> {
    fn extract_script_pub_key(&self) -> &[u8] {
        self.as_slice()
    }
}

impl ExtractScriptPubKey for [u8] {
    fn extract_script_pub_key(&self) -> &[u8] {
        self
    }
}

/// Abstract verification context providing transaction signing hashes for signature verification.
pub trait TxSignatureVerifier {
    /// Return the 32-byte signing hash for Schnorr signature verification
    fn compute_schnorr_sighash(&self) -> Hash;
    /// Return the 32-byte signing hash for ECDSA signature verification
    fn compute_ecdsa_sighash(&self) -> Hash;
}

/// Standalone test verifier using dummy sighashes
#[derive(Clone, Copy, Debug)]
pub struct MockSignatureVerifier {
    pub sighash: Hash,
}

impl TxSignatureVerifier for MockSignatureVerifier {
    fn compute_schnorr_sighash(&self) -> Hash {
        self.sighash
    }
    fn compute_ecdsa_sighash(&self) -> Hash {
        self.sighash
    }
}

impl TxScriptContext for MockSignatureVerifier {
    fn compute_schnorr_sighash(&self, _input_idx: usize, _hash_type: u8) -> Hash {
        self.sighash
    }
    fn compute_ecdsa_sighash(&self, _input_idx: usize, _hash_type: u8) -> Hash {
        self.sighash
    }
}

pub fn is_push_only(script: &[u8]) -> bool {
    let mut i = 0;
    while i < script.len() {
        let op = script[i];
        i += 1;
        match op {
            0x00 => {} // OP_0
            0x01..=0x4b => {
                let len = op as usize;
                if i + len > script.len() {
                    return false;
                }
                i += len;
            }
            0x4c => {
                // OP_PUSHDATA1
                if i >= script.len() {
                    return false;
                }
                let len = script[i] as usize;
                i += 1;
                if i + len > script.len() {
                    return false;
                }
                i += len;
            }
            0x4d => {
                // OP_PUSHDATA2
                if i + 2 > script.len() {
                    return false;
                }
                let len = u16::from_le_bytes([script[i], script[i + 1]]) as usize;
                i += 2;
                if i + len > script.len() {
                    return false;
                }
                i += len;
            }
            0x4e => {
                // OP_PUSHDATA4
                if i + 4 > script.len() {
                    return false;
                }
                let len = u32::from_le_bytes([script[i], script[i + 1], script[i + 2], script[i + 3]]) as usize;
                i += 4;
                if i + len > script.len() {
                    return false;
                }
                i += len;
            }
            0x4f..=0x60 => {} // OP_1NEGATE, OP_1 through OP_16
            _ => return false,
        }
    }
    true
}

fn decode_num(bytes: &[u8]) -> Result<i64, TxScriptError> {
    if bytes.is_empty() {
        return Ok(0);
    }
    if bytes.len() == 1 {
        return Ok(bytes[0] as i64);
    }
    if bytes.len() <= 8 {
        let mut arr = [0u8; 8];
        arr[..bytes.len()].copy_from_slice(bytes);
        return Ok(i64::from_le_bytes(arr));
    }
    Err(TxScriptError::General("invalid number length".into()))
}

/// Stack-based TxScript Execution Engine
#[derive(Clone, Debug)]
pub struct TxScriptEngine {
    pub stack: DataStack,
    result: Result<(), TxScriptError>,
}

impl Default for TxScriptEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl TxScriptEngine {
    pub fn new() -> Self {
        Self {
            stack: DataStack::new(),
            result: Ok(()),
        }
    }

    pub fn from_transaction_input<Tx, In, Entry, R, C>(
        tx: &Tx,
        input: &In,
        input_idx: usize,
        utxo_entry: &Entry,
        _reused_values: &mut R,
        _sig_cache: &C,
    ) -> Result<Self, TxScriptError>
    where
        Tx: TxScriptContext,
        In: ExtractScriptData,
        Entry: ExtractScriptPubKey,
    {
        let sig_script = input.extract_signature_script();
        let spk = utxo_entry.extract_script_pub_key();

        // 1. Signature script MUST be push-only
        if !is_push_only(sig_script) {
            return Err(TxScriptError::SignatureScriptNotPushOnly);
        }

        let mut engine = Self::new();
        let result = engine.execute_scripts(sig_script, spk, tx, input_idx);
        engine.result = result;
        Ok(engine)
    }

    pub fn execute(&mut self) -> Result<(), TxScriptError> {
        self.result.clone()
    }

    fn execute_scripts<Tx: TxScriptContext>(
        &mut self,
        sig_script: &[u8],
        spk: &[u8],
        tx: &Tx,
        input_idx: usize,
    ) -> Result<(), TxScriptError> {
        // Phase 1: Execute SignatureScript (unlocking script)
        self.execute_bytecode(sig_script, tx, input_idx)?;

        // Phase 2: Check for P2SH: [OP_BLAKE2B, 0x20, <32-byte-hash>, OP_EQUAL]
        let is_p2sh = spk.len() == 35 && spk[0] == op::OP_BLAKE2B && spk[1] == 0x20 && spk[34] == op::OP_EQUAL;
        let redeem_script = if is_p2sh {
            self.stack.peek().ok().map(|s| s.to_vec())
        } else {
            None
        };

        // Phase 3: Execute Locking Script
        self.execute_bytecode(spk, tx, input_idx)?;

        // Phase 4: If P2SH, verify redeem script hash and execute redeem script
        if is_p2sh {
            let top = self.stack.pop().map_err(|e| TxScriptError::Stack(e.to_string()))?;
            if !is_true(&top) {
                return Err(TxScriptError::EvalFalse);
            }

            if let Some(ref redeem) = redeem_script {
                self.execute_bytecode(redeem.as_slice(), tx, input_idx)?;
            }
        }

        // Phase 5: Final stack evaluation
        if self.stack.is_empty() {
            return Err(TxScriptError::EvalFalse);
        }
        let final_top = self.stack.pop().map_err(|e| TxScriptError::Stack(e.to_string()))?;
        if is_true(&final_top) {
            Ok(())
        } else {
            Err(TxScriptError::EvalFalse)
        }
    }

    fn execute_bytecode<Tx: TxScriptContext>(
        &mut self,
        script: &[u8],
        tx: &Tx,
        input_idx: usize,
    ) -> Result<(), TxScriptError> {
        let mut pc = 0;
        let secp = Secp256k1::new();

        while pc < script.len() {
            let opcode = script[pc];
            pc += 1;

            match opcode {
                1..=75 => {
                    let len = opcode as usize;
                    if pc + len > script.len() {
                        return Err(TxScriptError::Stack("push underflow".into()));
                    }
                    self.stack.push(script[pc..pc + len].to_vec()).map_err(|e| TxScriptError::Stack(e.to_string()))?;
                    pc += len;
                }
                op::OP_0 => {
                    self.stack.push(Vec::new()).map_err(|e| TxScriptError::Stack(e.to_string()))?;
                }
                op::OP_1 => {
                    self.stack.push(vec![1]).map_err(|e| TxScriptError::Stack(e.to_string()))?;
                }
                op::OP_2 => {
                    self.stack.push(vec![2]).map_err(|e| TxScriptError::Stack(e.to_string()))?;
                }
                op::OP_3 => {
                    self.stack.push(vec![3]).map_err(|e| TxScriptError::Stack(e.to_string()))?;
                }
                op::OP_4 => {
                    self.stack.push(vec![4]).map_err(|e| TxScriptError::Stack(e.to_string()))?;
                }
                op::OP_5 => {
                    self.stack.push(vec![5]).map_err(|e| TxScriptError::Stack(e.to_string()))?;
                }
                op::OP_6 => {
                    self.stack.push(vec![6]).map_err(|e| TxScriptError::Stack(e.to_string()))?;
                }
                op::OP_7 => {
                    self.stack.push(vec![7]).map_err(|e| TxScriptError::Stack(e.to_string()))?;
                }
                op::OP_8 => {
                    self.stack.push(vec![8]).map_err(|e| TxScriptError::Stack(e.to_string()))?;
                }
                op::OP_9 => {
                    self.stack.push(vec![9]).map_err(|e| TxScriptError::Stack(e.to_string()))?;
                }
                op::OP_10 => {
                    self.stack.push(vec![10]).map_err(|e| TxScriptError::Stack(e.to_string()))?;
                }
                op::OP_11 => {
                    self.stack.push(vec![11]).map_err(|e| TxScriptError::Stack(e.to_string()))?;
                }
                op::OP_12 => {
                    self.stack.push(vec![12]).map_err(|e| TxScriptError::Stack(e.to_string()))?;
                }
                op::OP_13 => {
                    self.stack.push(vec![13]).map_err(|e| TxScriptError::Stack(e.to_string()))?;
                }
                op::OP_14 => {
                    self.stack.push(vec![14]).map_err(|e| TxScriptError::Stack(e.to_string()))?;
                }
                op::OP_15 => {
                    self.stack.push(vec![15]).map_err(|e| TxScriptError::Stack(e.to_string()))?;
                }
                op::OP_16 => {
                    self.stack.push(vec![16]).map_err(|e| TxScriptError::Stack(e.to_string()))?;
                }
                op::OP_PUSHDATA1 => {
                    if pc >= script.len() {
                        return Err(TxScriptError::Stack("pushdata1 underflow".into()));
                    }
                    let len = script[pc] as usize;
                    pc += 1;
                    if pc + len > script.len() {
                        return Err(TxScriptError::Stack("pushdata1 underflow".into()));
                    }
                    self.stack.push(script[pc..pc + len].to_vec()).map_err(|e| TxScriptError::Stack(e.to_string()))?;
                    pc += len;
                }
                op::OP_PUSHDATA2 => {
                    if pc + 2 > script.len() {
                        return Err(TxScriptError::Stack("pushdata2 underflow".into()));
                    }
                    let len = u16::from_le_bytes(script[pc..pc + 2].try_into().unwrap()) as usize;
                    pc += 2;
                    if pc + len > script.len() {
                        return Err(TxScriptError::Stack("pushdata2 underflow".into()));
                    }
                    self.stack.push(script[pc..pc + len].to_vec()).map_err(|e| TxScriptError::Stack(e.to_string()))?;
                    pc += len;
                }
                op::OP_NOP => {}
                op::OP_RETURN => {
                    return Err(TxScriptError::General("OP_RETURN".into()));
                }
                op::OP_DUP => {
                    self.stack.dup().map_err(|e| TxScriptError::Stack(e.to_string()))?;
                }
                op::OP_DROP => {
                    self.stack.drop().map_err(|e| TxScriptError::Stack(e.to_string()))?;
                }
                op::OP_SWAP => {
                    self.stack.swap().map_err(|e| TxScriptError::Stack(e.to_string()))?;
                }
                op::OP_EQUAL => {
                    let a = self.stack.pop().map_err(|e| TxScriptError::Stack(e.to_string()))?;
                    let b = self.stack.pop().map_err(|e| TxScriptError::Stack(e.to_string()))?;
                    self.stack.push(if a == b { vec![1] } else { vec![] }).map_err(|e| TxScriptError::Stack(e.to_string()))?;
                }
                op::OP_EQUALVERIFY => {
                    let a = self.stack.pop().map_err(|e| TxScriptError::Stack(e.to_string()))?;
                    let b = self.stack.pop().map_err(|e| TxScriptError::Stack(e.to_string()))?;
                    if a != b {
                        return Err(TxScriptError::EvalFalse);
                    }
                }
                op::OP_BLAKE2B => {
                    let item = self.stack.pop().map_err(|e| TxScriptError::Stack(e.to_string()))?;
                    let mut h = jio_hashes::TransactionHash::new();
                    h.update(&item);
                    let res = h.finalize();
                    self.stack.push(res.as_bytes().to_vec()).map_err(|e| TxScriptError::Stack(e.to_string()))?;
                }
                op::OP_SHA256 => {
                    let item = self.stack.pop().map_err(|e| TxScriptError::Stack(e.to_string()))?;
                    let mut h = jio_hashes::TransactionSigningHashECDSA::new();
                    h.update(&item);
                    let res = h.finalize();
                    self.stack.push(res.as_bytes().to_vec()).map_err(|e| TxScriptError::Stack(e.to_string()))?;
                }
                op::OP_CHECKSIG => {
                    let pk_bytes = self.stack.pop().map_err(|e| TxScriptError::Stack(e.to_string()))?;
                    let sig_bytes = self.stack.pop().map_err(|e| TxScriptError::Stack(e.to_string()))?;

                    if sig_bytes.is_empty() {
                        self.stack.push(Vec::new()).map_err(|e| TxScriptError::Stack(e.to_string()))?;
                    } else {
                        let (sig_slice, hash_type) = if sig_bytes.len() == 65 {
                            (&sig_bytes[0..64], sig_bytes[64])
                        } else if sig_bytes.len() == 64 {
                            (&sig_bytes[0..64], 1u8)
                        } else {
                            return Err(TxScriptError::NullFail);
                        };

                        let sig = match SchnorrSignature::from_slice(sig_slice) {
                            Ok(s) => s,
                            Err(_) => return Err(TxScriptError::NullFail),
                        };

                        let xonly_pk = match XOnlyPublicKey::from_slice(&pk_bytes) {
                            Ok(p) => p,
                            Err(_) => return Err(TxScriptError::NullFail),
                        };

                        let sighash = tx.compute_schnorr_sighash(input_idx, hash_type);
                        let msg = Message::from_digest_slice(&sighash.as_bytes()).map_err(|_| TxScriptError::NullFail)?;

                        if secp.verify_schnorr(&sig, &msg, &xonly_pk).is_ok() {
                            self.stack.push(vec![1]).map_err(|e| TxScriptError::Stack(e.to_string()))?;
                        } else {
                            return Err(TxScriptError::NullFail);
                        }
                    }
                }
                op::OP_CHECKSIG_ECDSA => {
                    let pk_bytes = self.stack.pop().map_err(|e| TxScriptError::Stack(e.to_string()))?;
                    let sig_bytes = self.stack.pop().map_err(|e| TxScriptError::Stack(e.to_string()))?;

                    if sig_bytes.is_empty() {
                        self.stack.push(Vec::new()).map_err(|e| TxScriptError::Stack(e.to_string()))?;
                    } else {
                        let hash_type = sig_bytes[sig_bytes.len() - 1];
                        let sig_der = &sig_bytes[0..sig_bytes.len() - 1];

                        let pk = match PublicKey::from_slice(&pk_bytes) {
                            Ok(p) => p,
                            Err(_) => return Err(TxScriptError::NullFail),
                        };

                        let sig = match EcdsaSignature::from_der(sig_der) {
                            Ok(s) => s,
                            Err(_) => return Err(TxScriptError::NullFail),
                        };

                        let sighash = tx.compute_ecdsa_sighash(input_idx, hash_type);
                        let msg = Message::from_digest_slice(&sighash.as_bytes()).map_err(|_| TxScriptError::NullFail)?;

                        if secp.verify_ecdsa(&msg, &sig, &pk).is_ok() {
                            self.stack.push(vec![1]).map_err(|e| TxScriptError::Stack(e.to_string()))?;
                        } else {
                            return Err(TxScriptError::NullFail);
                        }
                    }
                }
                0xae => { // OP_CHECKMULTISIG
                    let n_bytes = self.stack.pop().map_err(|e| TxScriptError::Stack(e.to_string()))?;
                    let n = decode_num(&n_bytes)?;
                    let mut pubkeys = Vec::with_capacity(n as usize);
                    for _ in 0..n {
                        pubkeys.push(self.stack.pop().map_err(|e| TxScriptError::Stack(e.to_string()))?);
                    }
                    let m_bytes = self.stack.pop().map_err(|e| TxScriptError::Stack(e.to_string()))?;
                    let m = decode_num(&m_bytes)?;
                    let mut sigs = Vec::with_capacity(m as usize);
                    for _ in 0..m {
                        sigs.push(self.stack.pop().map_err(|e| TxScriptError::Stack(e.to_string()))?);
                    }
                    // Pop dummy element
                    let _ = self.stack.pop();

                    let mut key_idx = 0;
                    let mut sig_idx = 0;
                    let mut all_matched = true;

                    while sig_idx < sigs.len() {
                        let sig_bytes = &sigs[sig_idx];
                        if sig_bytes.is_empty() {
                            all_matched = false;
                            sig_idx += 1;
                            continue;
                        }

                        let (sig_slice, hash_type) = if sig_bytes.len() == 65 {
                            (&sig_bytes[0..64], sig_bytes[64])
                        } else if sig_bytes.len() == 64 {
                            (&sig_bytes[0..64], 1u8)
                        } else {
                            return Err(TxScriptError::NullFail);
                        };

                        let sig = match SchnorrSignature::from_slice(sig_slice) {
                            Ok(s) => s,
                            Err(_) => return Err(TxScriptError::NullFail),
                        };

                        let mut matched = false;
                        while key_idx < pubkeys.len() {
                            let pk_bytes = &pubkeys[key_idx];
                            key_idx += 1;
                            if let Ok(xonly_pk) = XOnlyPublicKey::from_slice(pk_bytes) {
                                let sighash = tx.compute_schnorr_sighash(input_idx, hash_type);
                                if let Ok(msg) = Message::from_digest_slice(&sighash.as_bytes()) {
                                    if secp.verify_schnorr(&sig, &msg, &xonly_pk).is_ok() {
                                        matched = true;
                                        break;
                                    }
                                }
                            }
                        }

                        if !matched {
                            return Err(TxScriptError::NullFail);
                        }

                        sig_idx += 1;
                    }

                    if all_matched && sig_idx == m as usize {
                        self.stack.push(vec![1]).map_err(|e| TxScriptError::Stack(e.to_string()))?;
                    } else {
                        self.stack.push(Vec::new()).map_err(|e| TxScriptError::Stack(e.to_string()))?;
                    }
                }
                _ => return Err(TxScriptError::General(format!("unimplemented opcode: 0x{opcode:02x}"))),
            }
        }

        Ok(())
    }

    /// Executes an unlocking signature script followed by a locking script public key.
    pub fn execute_with_verifier<V: TxSignatureVerifier>(
        &mut self,
        sig_script: &[u8],
        spk: &ScriptPublicKey,
        verifier: &V,
    ) -> Result<(), ScriptError> {
        if spk.version != 0 {
            return Err(ScriptError::UnsupportedVersion(spk.version));
        }

        // Phase 1: Execute SignatureScript (unlocking script)
        self.execute_script_bytes(sig_script, verifier)?;

        // Phase 2: Execute ScriptPublicKey (locking script)
        self.execute_script_bytes(spk.script.as_slice(), verifier)?;

        // Phase 3: Evaluate stack outcome
        let top = self.stack.pop()?;
        if is_true(&top) {
            Ok(())
        } else {
            Err(ScriptError::FailedVerification)
        }
    }

    /// Executes raw script bytecode.
    fn execute_script_bytes<V: TxSignatureVerifier>(
        &mut self,
        script: &[u8],
        verifier: &V,
    ) -> Result<(), ScriptError> {
        let mut pc = 0;
        let secp = Secp256k1::new();

        while pc < script.len() {
            let opcode = script[pc];
            pc += 1;

            match opcode {
                1..=75 => {
                    let len = opcode as usize;
                    if pc + len > script.len() {
                        return Err(ScriptError::Stack(StackError::Underflow));
                    }
                    self.stack.push(script[pc..pc + len].to_vec())?;
                    pc += len;
                }
                op::OP_0 => {
                    self.stack.push(Vec::new())?;
                }
                op::OP_1 => {
                    self.stack.push(vec![1])?;
                }
                op::OP_PUSHDATA1 => {
                    if pc >= script.len() {
                        return Err(ScriptError::Stack(StackError::Underflow));
                    }
                    let len = script[pc] as usize;
                    pc += 1;
                    if pc + len > script.len() {
                        return Err(ScriptError::Stack(StackError::Underflow));
                    }
                    self.stack.push(script[pc..pc + len].to_vec())?;
                    pc += len;
                }
                op::OP_PUSHDATA2 => {
                    if pc + 2 > script.len() {
                        return Err(ScriptError::Stack(StackError::Underflow));
                    }
                    let len = u16::from_le_bytes(script[pc..pc + 2].try_into().unwrap()) as usize;
                    pc += 2;
                    if pc + len > script.len() {
                        return Err(ScriptError::Stack(StackError::Underflow));
                    }
                    self.stack.push(script[pc..pc + len].to_vec())?;
                    pc += len;
                }
                op::OP_NOP => {}
                op::OP_RETURN => {
                    return Err(ScriptError::OpReturn);
                }
                op::OP_DUP => {
                    self.stack.dup()?;
                }
                op::OP_DROP => {
                    self.stack.drop()?;
                }
                op::OP_SWAP => {
                    self.stack.swap()?;
                }
                op::OP_EQUAL => {
                    let a = self.stack.pop()?;
                    let b = self.stack.pop()?;
                    self.stack.push(if a == b { vec![1] } else { vec![] })?;
                }
                op::OP_EQUALVERIFY => {
                    let a = self.stack.pop()?;
                    let b = self.stack.pop()?;
                    if a != b {
                        return Err(ScriptError::FailedVerification);
                    }
                }
                op::OP_BLAKE2B => {
                    let item = self.stack.pop()?;
                    let mut h = jio_hashes::TransactionHash::new();
                    h.update(&item);
                    let res = h.finalize();
                    self.stack.push(res.as_bytes().to_vec())?;
                }
                op::OP_SHA256 => {
                    let item = self.stack.pop()?;
                    let mut h = jio_hashes::TransactionSigningHashECDSA::new();
                    h.update(&item);
                    let res = h.finalize();
                    self.stack.push(res.as_bytes().to_vec())?;
                }
                op::OP_CHECKSIG => {
                    let pk_bytes = self.stack.pop()?;
                    let sig_bytes = self.stack.pop()?;

                    if pk_bytes.len() != 32 {
                        return Err(ScriptError::InvalidPublicKey(
                            "Expected 32-byte Schnorr pubkey".into(),
                        ));
                    }
                    let xonly_pk = XOnlyPublicKey::from_slice(&pk_bytes)
                        .map_err(|e| ScriptError::InvalidPublicKey(e.to_string()))?;

                    let sig = SchnorrSignature::from_slice(&sig_bytes)
                        .map_err(|e| ScriptError::InvalidSignature(e.to_string()))?;

                    let sighash = verifier.compute_schnorr_sighash();
                    let msg = Message::from_digest_slice(&sighash.as_bytes()).unwrap();

                    let valid = secp.verify_schnorr(&sig, &msg, &xonly_pk).is_ok();
                    self.stack.push(if valid { vec![1] } else { vec![] })?;
                }
                op::OP_CHECKSIG_ECDSA => {
                    let pk_bytes = self.stack.pop()?;
                    let sig_bytes = self.stack.pop()?;

                    let pk = PublicKey::from_slice(&pk_bytes)
                        .map_err(|e| ScriptError::InvalidPublicKey(e.to_string()))?;

                    let sig = EcdsaSignature::from_der(&sig_bytes)
                        .or_else(|_| EcdsaSignature::from_compact(&sig_bytes))
                        .map_err(|e| ScriptError::InvalidSignature(e.to_string()))?;

                    let sighash = verifier.compute_ecdsa_sighash();
                    let msg = Message::from_digest_slice(&sighash.as_bytes()).unwrap();

                    let valid = secp.verify_ecdsa(&msg, &sig, &pk).is_ok();
                    self.stack.push(if valid { vec![1] } else { vec![] })?;
                }
                _ => return Err(ScriptError::UnimplementedOpcode(opcode)),
            }
        }

        Ok(())
    }
}

/// Evaluates whether a stack byte vector is considered "truthy" in Script.
#[inline(always)]
pub fn is_true(v: &[u8]) -> bool {
    for &b in v {
        if b != 0 {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use secp256k1::Keypair;

    #[test]
    fn test_p2pk_schnorr_execution() {
        let secp = Secp256k1::new();
        let keypair = Keypair::new(&secp, &mut secp256k1::rand::thread_rng());
        let (xonly_pk, _) = keypair.x_only_public_key();

        let sighash = Hash::from_le_u64([10, 20, 30, 40]);
        let msg = Message::from_digest_slice(&sighash.as_bytes()).unwrap();
        let sig = secp.sign_schnorr(&msg, &keypair);

        // Locking script: <pubkey> OP_CHECKSIG
        let spk = pay_to_pubkey_script(&xonly_pk.serialize());

        // Unlocking script: <signature>
        let sig_script = ScriptBuilder::new().add_data(&sig[..]).drain();

        let verifier = MockSignatureVerifier { sighash };
        let mut engine = TxScriptEngine::new();

        assert!(engine.execute_with_verifier(&sig_script, &spk, &verifier).is_ok());
    }

    #[test]
    fn test_p2pk_schnorr_invalid_sig() {
        let secp = Secp256k1::new();
        let keypair = Keypair::new(&secp, &mut secp256k1::rand::thread_rng());
        let (xonly_pk, _) = keypair.x_only_public_key();

        let sighash = Hash::from_le_u64([10, 20, 30, 40]);
        let wrong_sighash = Hash::from_le_u64([99, 99, 99, 99]);
        let msg = Message::from_digest_slice(&sighash.as_bytes()).unwrap();
        let sig = secp.sign_schnorr(&msg, &keypair);

        let spk = pay_to_pubkey_script(&xonly_pk.serialize());
        let sig_script = ScriptBuilder::new().add_data(&sig[..]).drain();

        // Verification fails with wrong sighash
        let verifier = MockSignatureVerifier {
            sighash: wrong_sighash,
        };
        let mut engine = TxScriptEngine::new();

        assert_eq!(
            engine.execute_with_verifier(&sig_script, &spk, &verifier),
            Err(ScriptError::FailedVerification)
        );
    }

    #[test]
    fn test_p2sh_script_execution() {
        let secret = b"super_secret_preimage";
        let mut h = jio_hashes::TransactionHash::new();
        h.update(secret);
        let secret_hash = h.finalize();

        // Locking script: OP_BLAKE2B <secret_hash> OP_EQUAL
        let spk = pay_to_script_hash_script(&secret_hash.as_bytes());

        // Unlocking script: <secret>
        let sig_script = ScriptBuilder::new().add_data(secret).drain();

        let verifier = MockSignatureVerifier {
            sighash: Hash::from_bytes([0; 32]),
        };
        let mut engine = TxScriptEngine::new();

        assert!(engine.execute_with_verifier(&sig_script, &spk, &verifier).is_ok());
    }
}
