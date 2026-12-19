//! Opcode definition macros and post-quantum opcode constants.

/// Defines a constant opcode byte.
#[macro_export]
macro_rules! define_opcode {
    ($name:ident, $val:expr) => {
        /// Script opcode constant.
        pub const $name: u8 = $val;
    };
}

define_opcode!(OP_CHECK_SIG_PQ, 0xb0);
define_opcode!(OP_CHECK_SIG_HYBRID, 0xb1);
define_opcode!(OP_CHECK_SIG_SLHDSA, 0xb2);
