//! Bounded stack-based script execution engine for classical and PQ scripts.

use jio_hashes::Hash;

use crate::data_stack::DataStack;
use crate::error::TxScriptError;
use crate::opcodes::macros::{OP_CHECK_SIG_HYBRID, OP_CHECK_SIG_PQ, OP_CHECK_SIG_SLHDSA};
use crate::result::Result;
use crate::standard::{SigAlgorithm, verify_pq_signature};

/// Maximum byte length of a single script.
pub const MAX_SCRIPT_SIZE: usize = 10_000;
/// Maximum number of non-push opcodes executed per script.
pub const MAX_OPCODES_PER_SCRIPT: usize = 201;
/// Maximum cumulative PQ-weighted sigop budget executed within a single script input.
///
/// Mirrors `SigOpWeight` mass units in `jio-consensus-core` (`Classical=1_000`,
/// `MlDsa65=1_500`, `HybridSecpMlDsa65=2_000`, `SlhDsaShake128s=16_000`), capping a
/// single input at 4 SLH-DSA checks (64,000 / 500,000 = 12.8% of `max_block_mass`),
/// 32 Hybrid checks, 42 ML-DSA-65 checks, or 64 classical Schnorr checks.
pub const MAX_SCRIPT_SIGOP_WEIGHT: u64 = 64_000;

const SIGOP_WEIGHT_CLASSICAL: u64 = 1_000;
const SIGOP_WEIGHT_MLDSA65: u64 = 1_500;
const SIGOP_WEIGHT_HYBRID: u64 = 2_000;
const SIGOP_WEIGHT_SLHDSA: u64 = 16_000;

const OP_0: u8 = 0x00;
const OP_PUSHDATA1: u8 = 0x4c;
const OP_PUSHDATA2: u8 = 0x4d;
const OP_PUSHDATA4: u8 = 0x4e;
const OP_DROP: u8 = 0x75;
const OP_DUP: u8 = 0x76;
const OP_EQUAL: u8 = 0x87;
const OP_EQUALVERIFY: u8 = 0x88;
const OP_BLAKE3: u8 = 0xaa;
const OP_CHECKSIG: u8 = 0xac;

/// Executes `signature_script` followed by `script_public_key` against `sighash`.
#[derive(Debug)]
pub struct ScriptEngine {
    stack: DataStack,
    op_count: usize,
    sigop_weight: u64,
    max_sigop_weight: u64,
}

impl Default for ScriptEngine {
    fn default() -> Self {
        Self {
            stack: DataStack::default(),
            op_count: 0,
            sigop_weight: 0,
            max_sigop_weight: MAX_SCRIPT_SIGOP_WEIGHT,
        }
    }
}

impl ScriptEngine {
    /// Creates an empty [`ScriptEngine`] with [`MAX_SCRIPT_SIGOP_WEIGHT`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates an empty [`ScriptEngine`] enforcing a custom runtime sigop-weight budget.
    pub fn with_sigop_weight_budget(max_sigop_weight: u64) -> Self {
        Self {
            max_sigop_weight,
            ..Self::default()
        }
    }

    /// Returns the cumulative PQ-weighted sigop cost charged during execution.
    pub const fn sigop_weight_used(&self) -> u64 {
        self.sigop_weight
    }

    fn charge_sigop_weight(&mut self, weight: u64) -> Result<()> {
        let next = self
            .sigop_weight
            .checked_add(weight)
            .ok_or(TxScriptError::InvalidScript)?;
        if next > self.max_sigop_weight {
            return Err(TxScriptError::InvalidScript);
        }
        self.sigop_weight = next;
        Ok(())
    }

    /// Executes `sig_script` then `pubkey_script`, requiring a single truthy item on the stack.
    pub fn execute(
        &mut self,
        sig_script: &[u8],
        pubkey_script: &[u8],
        sighash: &Hash,
    ) -> Result<()> {
        self.execute_script(sig_script, sighash)?;
        self.execute_script(pubkey_script, sighash)?;
        let top = self.stack.pop()?;
        if !self.stack.is_empty() || !is_truthy(&top) {
            return Err(TxScriptError::InvalidScript);
        }
        Ok(())
    }

    fn execute_script(&mut self, script: &[u8], sighash: &Hash) -> Result<()> {
        if script.len() > MAX_SCRIPT_SIZE {
            return Err(TxScriptError::ScriptTooLarge(script.len()));
        }
        let mut pc = 0usize;
        while pc < script.len() {
            let op = script[pc];
            pc += 1;

            match op {
                OP_0 => self.stack.push(Vec::new())?,
                1..=75 => {
                    let len = usize::from(op);
                    let end = pc.checked_add(len).ok_or(TxScriptError::InvalidScript)?;
                    let data = script.get(pc..end).ok_or(TxScriptError::InvalidScript)?;
                    self.stack.push(data.to_vec())?;
                    pc = end;
                }
                OP_PUSHDATA1 => {
                    let len = usize::from(*script.get(pc).ok_or(TxScriptError::InvalidScript)?);
                    pc += 1;
                    let end = pc.checked_add(len).ok_or(TxScriptError::InvalidScript)?;
                    let data = script.get(pc..end).ok_or(TxScriptError::InvalidScript)?;
                    self.stack.push(data.to_vec())?;
                    pc = end;
                }
                OP_PUSHDATA2 => {
                    let len_bytes: [u8; 2] = script
                        .get(pc..pc + 2)
                        .ok_or(TxScriptError::InvalidScript)?
                        .try_into()
                        .map_err(|_| TxScriptError::InvalidScript)?;
                    pc += 2;
                    let len = usize::from(u16::from_le_bytes(len_bytes));
                    let end = pc.checked_add(len).ok_or(TxScriptError::InvalidScript)?;
                    let data = script.get(pc..end).ok_or(TxScriptError::InvalidScript)?;
                    self.stack.push(data.to_vec())?;
                    pc = end;
                }
                OP_PUSHDATA4 => {
                    let len_bytes: [u8; 4] = script
                        .get(pc..pc + 4)
                        .ok_or(TxScriptError::InvalidScript)?
                        .try_into()
                        .map_err(|_| TxScriptError::InvalidScript)?;
                    pc += 4;
                    let len = u32::from_le_bytes(len_bytes) as usize;
                    let end = pc.checked_add(len).ok_or(TxScriptError::InvalidScript)?;
                    let data = script.get(pc..end).ok_or(TxScriptError::InvalidScript)?;
                    self.stack.push(data.to_vec())?;
                    pc = end;
                }
                _ => {
                    self.op_count += 1;
                    if self.op_count > MAX_OPCODES_PER_SCRIPT {
                        return Err(TxScriptError::InvalidScript);
                    }
                    self.exec_non_push(op, sighash)?;
                }
            }
        }
        Ok(())
    }

    fn exec_non_push(&mut self, op: u8, sighash: &Hash) -> Result<()> {
        match op {
            OP_DROP => {
                let _ = self.stack.pop()?;
            }
            OP_DUP => {
                let top = self.stack.pop()?;
                self.stack.push(top.clone())?;
                self.stack.push(top)?;
            }
            OP_EQUAL | OP_EQUALVERIFY => {
                let b = self.stack.pop()?;
                let a = self.stack.pop()?;
                let eq = a == b;
                if op == OP_EQUALVERIFY {
                    if !eq {
                        return Err(TxScriptError::InvalidScript);
                    }
                } else {
                    self.stack.push(if eq { vec![1] } else { Vec::new() })?;
                }
            }
            OP_BLAKE3 => {
                let top = self.stack.pop()?;
                let digest = blake3::hash(&top);
                self.stack.push(digest.as_bytes().to_vec())?;
            }
            OP_CHECKSIG => {
                self.charge_sigop_weight(SIGOP_WEIGHT_CLASSICAL)?;
                let pk = self.stack.pop()?;
                let sig = self.stack.pop()?;
                verify_pq_signature(SigAlgorithm::Secp256k1, &pk, &sig, sighash)?;
                self.stack.push(vec![1])?;
            }
            OP_CHECK_SIG_PQ => {
                self.charge_sigop_weight(SIGOP_WEIGHT_MLDSA65)?;
                let pk = self.stack.pop()?;
                let sig = self.stack.pop()?;
                verify_pq_signature(SigAlgorithm::MlDsa65, &pk, &sig, sighash)?;
                self.stack.push(vec![1])?;
            }
            OP_CHECK_SIG_HYBRID => {
                self.charge_sigop_weight(SIGOP_WEIGHT_HYBRID)?;
                let pk = self.stack.pop()?;
                let sig = self.stack.pop()?;
                verify_pq_signature(SigAlgorithm::HybridSecpMlDsa65, &pk, &sig, sighash)?;
                self.stack.push(vec![1])?;
            }
            OP_CHECK_SIG_SLHDSA => {
                self.charge_sigop_weight(SIGOP_WEIGHT_SLHDSA)?;
                let pk = self.stack.pop()?;
                let sig = self.stack.pop()?;
                verify_pq_signature(SigAlgorithm::SlhDsaShake128s, &pk, &sig, sighash)?;
                self.stack.push(vec![1])?;
            }
            _ => return Err(TxScriptError::InvalidScript),
        }
        Ok(())
    }
}

fn is_truthy(item: &[u8]) -> bool {
    item.iter().any(|&b| b != 0)
}

#[cfg(test)]
mod tests {
    use jio_hashes::{Hasher, TransactionSigningHash};
    use k256::schnorr::signature::Signer as _;

    use super::*;
    use crate::ScriptBuilder;

    #[test]
    fn engine_executes_p2pk_push_and_checksig() {
        let sighash = TransactionSigningHash::hash(b"engine-p2pk");
        let sk = k256::schnorr::SigningKey::from_slice(&[0x33_u8; 32]).expect("secp key");
        let vk = sk.verifying_key();
        let sig = sk.sign(sighash.as_ref());

        let mut sig_builder = ScriptBuilder::new();
        sig_builder.add_data(&sig.to_bytes());
        let mut pk_builder = ScriptBuilder::new();
        pk_builder.add_data(&vk.to_bytes()).add_op(OP_CHECKSIG);

        let mut engine = ScriptEngine::new();
        engine
            .execute(&sig_builder.drain(), &pk_builder.drain(), &sighash)
            .expect("valid p2pk script executes");
        assert_eq!(engine.sigop_weight_used(), SIGOP_WEIGHT_CLASSICAL);
    }

    #[test]
    fn runtime_sigop_weight_budget_rejects_excess_pq_sigops() {
        let sighash = TransactionSigningHash::hash(b"sigop-budget");

        // 4 SLH-DSA checks hit the exact 64_000 cap; a 5th MUST fail with InvalidScript
        // before attempting signature verification.
        let mut engine = ScriptEngine::new();
        assert!(engine.charge_sigop_weight(SIGOP_WEIGHT_SLHDSA).is_ok());
        assert!(engine.charge_sigop_weight(SIGOP_WEIGHT_SLHDSA).is_ok());
        assert!(engine.charge_sigop_weight(SIGOP_WEIGHT_SLHDSA).is_ok());
        assert!(engine.charge_sigop_weight(SIGOP_WEIGHT_SLHDSA).is_ok());
        assert_eq!(engine.sigop_weight_used(), MAX_SCRIPT_SIGOP_WEIGHT);
        assert_eq!(
            engine.charge_sigop_weight(SIGOP_WEIGHT_SLHDSA),
            Err(TxScriptError::InvalidScript)
        );
        // Budget counter must not overflow or advance on rejected charge.
        assert_eq!(engine.sigop_weight_used(), MAX_SCRIPT_SIGOP_WEIGHT);

        // End-to-end ScriptEngine::execute rejects OP_CHECK_SIG_SLHDSA when budget < 16_000
        // with InvalidScript (NOT InvalidSignatureLength / StackUnderflow).
        let mut tight = ScriptEngine::with_sigop_weight_budget(15_999);
        assert_eq!(
            tight.execute(&[OP_CHECK_SIG_SLHDSA], &[], &sighash),
            Err(TxScriptError::InvalidScript)
        );

        // Custom budget allows 2 ML-DSA-65 checks (3_000) and rejects a 3rd (4_500 > 3_000).
        let mut mldsa = ScriptEngine::with_sigop_weight_budget(3_000);
        assert!(mldsa.charge_sigop_weight(SIGOP_WEIGHT_MLDSA65).is_ok());
        assert!(mldsa.charge_sigop_weight(SIGOP_WEIGHT_MLDSA65).is_ok());
        assert_eq!(mldsa.sigop_weight_used(), 3_000);
        assert_eq!(
            mldsa.charge_sigop_weight(SIGOP_WEIGHT_MLDSA65),
            Err(TxScriptError::InvalidScript)
        );
    }
}
