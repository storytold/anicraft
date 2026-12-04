//! A small AVM2 assembler: labels, branch fix-ups, and an exact operand-stack height pass
//! that yields `max_stack` for the method body. Every instruction the lowering emits goes
//! through a method here, so a stack imbalance is caught while the code is built rather than
//! by the player.

/// Opcodes the writer emits (AVM2 Overview §2.5, checked against the published table).
pub(crate) mod op {
    pub const NOP: u8 = 0x02;
    pub const THROW: u8 = 0x03;
    pub const KILL: u8 = 0x08;
    pub const JUMP: u8 = 0x10;
    pub const IF_TRUE: u8 = 0x11;
    pub const IF_FALSE: u8 = 0x12;
    pub const IF_EQ: u8 = 0x13;
    pub const IF_NE: u8 = 0x14;
    pub const IF_LT: u8 = 0x15;
    pub const IF_LE: u8 = 0x16;
    pub const IF_GT: u8 = 0x17;
    pub const IF_GE: u8 = 0x18;
    pub const IF_STRICT_EQ: u8 = 0x19;
    pub const IF_STRICT_NE: u8 = 0x1A;
    pub const PUSH_NULL: u8 = 0x20;
    pub const PUSH_UNDEFINED: u8 = 0x21;
    pub const PUSH_BYTE: u8 = 0x24;
    pub const PUSH_SHORT: u8 = 0x25;
    pub const PUSH_TRUE: u8 = 0x26;
    pub const PUSH_FALSE: u8 = 0x27;
    pub const PUSH_NAN: u8 = 0x28;
    pub const POP: u8 = 0x29;
    pub const DUP: u8 = 0x2A;
    pub const SWAP: u8 = 0x2B;
    pub const PUSH_STRING: u8 = 0x2C;
    pub const PUSH_INT: u8 = 0x2D;
    pub const PUSH_UINT: u8 = 0x2E;
    pub const PUSH_DOUBLE: u8 = 0x2F;
    pub const PUSH_SCOPE: u8 = 0x30;
    pub const POP_SCOPE: u8 = 0x1D;
    pub const PUSH_NAMESPACE: u8 = 0x31;
    pub const NEW_FUNCTION: u8 = 0x40;
    pub const CALL: u8 = 0x41;
    pub const CONSTRUCT: u8 = 0x42;
    pub const CALL_PROPERTY: u8 = 0x46;
    pub const RETURN_VOID: u8 = 0x47;
    pub const RETURN_VALUE: u8 = 0x48;
    pub const CONSTRUCT_SUPER: u8 = 0x49;
    pub const CONSTRUCT_PROP: u8 = 0x4A;
    pub const CALL_SUPER_VOID: u8 = 0x4E;
    pub const CALL_PROP_VOID: u8 = 0x4F;
    pub const NEW_OBJECT: u8 = 0x55;
    pub const NEW_ARRAY: u8 = 0x56;
    pub const NEW_CLASS: u8 = 0x58;
    pub const FIND_PROP_STRICT: u8 = 0x5D;
    pub const FIND_PROPERTY: u8 = 0x5E;
    pub const GET_LEX: u8 = 0x60;
    pub const SET_PROPERTY: u8 = 0x61;
    pub const GET_LOCAL: u8 = 0x62;
    pub const SET_LOCAL: u8 = 0x63;
    pub const GET_GLOBAL_SCOPE: u8 = 0x64;
    pub const GET_SCOPE_OBJECT: u8 = 0x65;
    pub const GET_PROPERTY: u8 = 0x66;
    pub const INIT_PROPERTY: u8 = 0x68;
    pub const DELETE_PROPERTY: u8 = 0x6A;
    pub const GET_SLOT: u8 = 0x6C;
    pub const SET_SLOT: u8 = 0x6D;
    pub const CONVERT_S: u8 = 0x70;
    pub const CONVERT_I: u8 = 0x73;
    pub const CONVERT_U: u8 = 0x74;
    pub const CONVERT_D: u8 = 0x75;
    pub const CONVERT_B: u8 = 0x76;
    pub const COERCE: u8 = 0x80;
    pub const COERCE_A: u8 = 0x82;
    pub const COERCE_S: u8 = 0x85;
    pub const NEGATE: u8 = 0x90;
    pub const INCREMENT: u8 = 0x91;
    pub const DECREMENT: u8 = 0x93;
    pub const TYPEOF: u8 = 0x95;
    pub const NOT: u8 = 0x96;
    pub const BITNOT: u8 = 0x97;
    pub const ADD: u8 = 0xA0;
    pub const SUBTRACT: u8 = 0xA1;
    pub const MULTIPLY: u8 = 0xA2;
    pub const DIVIDE: u8 = 0xA3;
    pub const MODULO: u8 = 0xA4;
    pub const EQUALS: u8 = 0xAB;
    pub const STRICT_EQUALS: u8 = 0xAC;
    pub const LESS_THAN: u8 = 0xAD;
    pub const LESS_EQUALS: u8 = 0xAE;
    pub const GREATER_THAN: u8 = 0xAF;
    pub const GREATER_EQUALS: u8 = 0xB0;
    pub const IN: u8 = 0xB4;
    pub const INCREMENT_I: u8 = 0xC0;
    pub const DECREMENT_I: u8 = 0xC1;
    pub const NEGATE_I: u8 = 0xC4;
    pub const GET_LOCAL_0: u8 = 0xD0;
    pub const GET_LOCAL_1: u8 = 0xD1;
    pub const GET_LOCAL_2: u8 = 0xD2;
    pub const GET_LOCAL_3: u8 = 0xD3;
    pub const SET_LOCAL_0: u8 = 0xD4;
    pub const SET_LOCAL_1: u8 = 0xD5;
    pub const SET_LOCAL_2: u8 = 0xD6;
    pub const SET_LOCAL_3: u8 = 0xD7;
    pub const DEBUG_LINE: u8 = 0xF0;
}

/// A label in a code stream, resolved when the body is finished.
pub type Label = usize;

/// A finished code stream.
#[derive(Clone, Debug)]
pub struct Code {
    pub bytes: Vec<u8>,
    pub max_stack: u32,
}

#[derive(Debug, Default)]
pub struct Asm {
    code: Vec<u8>,
    labels: Vec<Option<usize>>,
    fixups: Vec<(usize, Label)>,
    stack: i32,
    max_stack: i32,
    error: Option<String>,
}

impl Asm {
    pub fn new() -> Asm {
        Asm::default()
    }

    pub fn new_label(&mut self) -> Label {
        self.labels.push(None);
        self.labels.len() - 1
    }

    pub fn place(&mut self, label: Label) {
        match self.labels.get_mut(label) {
            Some(slot @ None) => *slot = Some(self.code.len()),
            Some(Some(_)) => self.fail(format!("label {label} is placed twice")),
            None => self.fail(format!("label {label} does not exist")),
        }
    }

    pub fn stack_height(&self) -> i32 {
        self.stack
    }

    fn fail(&mut self, message: String) {
        if self.error.is_none() {
            self.error = Some(message);
        }
    }

    fn apply(&mut self, delta: i32) {
        self.stack += delta;
        if self.stack < 0 {
            self.fail("the operand stack goes below zero".into());
            self.stack = 0;
        }
        self.max_stack = self.max_stack.max(self.stack);
    }

    fn emit(&mut self, opcode: u8) {
        self.code.push(opcode);
        if let Some(delta) = simple_delta(opcode) {
            self.apply(delta);
        } else {
            self.fail(format!("opcode {opcode:#04x} needs operands or a stack effect"));
        }
    }

    fn emit_u8(&mut self, opcode: u8, v: u8, delta: i32) {
        self.code.push(opcode);
        self.code.push(v);
        self.apply(delta);
    }

    fn emit_u30(&mut self, opcode: u8, v: u32, delta: i32) {
        self.code.push(opcode);
        write_u30(&mut self.code, v);
        self.apply(delta);
    }

    fn emit_u30_u30(&mut self, opcode: u8, a: u32, b: u32, delta: i32) {
        self.code.push(opcode);
        write_u30(&mut self.code, a);
        write_u30(&mut self.code, b);
        self.apply(delta);
    }

    pub fn op(&mut self, opcode: u8) {
        self.emit(opcode);
    }

    pub fn push_null(&mut self) {
        self.emit(op::PUSH_NULL);
    }
    pub fn push_undefined(&mut self) {
        self.emit(op::PUSH_UNDEFINED);
    }
    pub fn push_true(&mut self) {
        self.emit(op::PUSH_TRUE);
    }
    pub fn push_false(&mut self) {
        self.emit(op::PUSH_FALSE);
    }
    pub fn push_nan(&mut self) {
        self.emit(op::PUSH_NAN);
    }
    pub fn push_byte(&mut self, v: i8) {
        self.emit_u8(op::PUSH_BYTE, v as u8, 1);
    }
    pub fn push_short(&mut self, v: i16) {
        self.emit_u30(op::PUSH_SHORT, u32::from(v as u16), 1);
    }
    pub fn push_int(&mut self, pool: u32) {
        self.emit_u30(op::PUSH_INT, pool, 1);
    }
    pub fn push_uint(&mut self, pool: u32) {
        self.emit_u30(op::PUSH_UINT, pool, 1);
    }
    pub fn push_double(&mut self, pool: u32) {
        self.emit_u30(op::PUSH_DOUBLE, pool, 1);
    }
    pub fn push_string(&mut self, pool: u32) {
        self.emit_u30(op::PUSH_STRING, pool, 1);
    }
    pub fn push_namespace(&mut self, pool: u32) {
        self.emit_u30(op::PUSH_NAMESPACE, pool, 1);
    }
    pub fn push_scope(&mut self) {
        self.emit(op::PUSH_SCOPE);
    }
    pub fn pop_scope(&mut self) {
        self.emit(op::POP_SCOPE);
    }
    pub fn get_scope_object(&mut self, index: u8) {
        self.emit_u8(op::GET_SCOPE_OBJECT, index, 1);
    }
    pub fn get_global_scope(&mut self) {
        self.emit(op::GET_GLOBAL_SCOPE);
    }

    pub fn pop(&mut self) {
        self.emit(op::POP);
    }
    pub fn dup(&mut self) {
        self.emit(op::DUP);
    }
    pub fn swap(&mut self) {
        self.emit(op::SWAP);
    }
    pub fn not(&mut self) {
        self.emit(op::NOT);
    }
    pub fn negate(&mut self) {
        self.emit(op::NEGATE);
    }
    pub fn increment(&mut self) {
        self.emit(op::INCREMENT);
    }
    pub fn decrement(&mut self) {
        self.emit(op::DECREMENT);
    }
    pub fn convert_s(&mut self) {
        self.emit(op::CONVERT_S);
    }
    pub fn convert_i(&mut self) {
        self.emit(op::CONVERT_I);
    }
    pub fn convert_u(&mut self) {
        self.emit(op::CONVERT_U);
    }
    pub fn convert_d(&mut self) {
        self.emit(op::CONVERT_D);
    }
    pub fn convert_b(&mut self) {
        self.emit(op::CONVERT_B);
    }
    pub fn coerce_s(&mut self) {
        self.emit(op::COERCE_S);
    }
    pub fn coerce_a(&mut self) {
        self.emit(op::COERCE_A);
    }
    pub fn coerce(&mut self, mn: u32) {
        self.emit_u30(op::COERCE, mn, 0);
    }
    pub fn binary(&mut self, opcode: u8) {
        self.emit(opcode);
    }
    pub fn get_local(&mut self, register: u32) {
        match register {
            0 => self.emit(op::GET_LOCAL_0),
            1 => self.emit(op::GET_LOCAL_1),
            2 => self.emit(op::GET_LOCAL_2),
            3 => self.emit(op::GET_LOCAL_3),
            _ => self.emit_u30(op::GET_LOCAL, register, 1),
        }
    }
    pub fn set_local(&mut self, register: u32) {
        match register {
            0 => self.emit(op::SET_LOCAL_0),
            1 => self.emit(op::SET_LOCAL_1),
            2 => self.emit(op::SET_LOCAL_2),
            3 => self.emit(op::SET_LOCAL_3),
            _ => self.emit_u30(op::SET_LOCAL, register, -1),
        }
    }
    pub fn kill(&mut self, register: u32) {
        self.emit_u30(op::KILL, register, 0);
    }
    pub fn get_property(&mut self, mn: u32) {
        self.emit_u30(op::GET_PROPERTY, mn, 0);
    }
    pub fn set_property(&mut self, mn: u32) {
        self.emit_u30(op::SET_PROPERTY, mn, -2);
    }
    pub fn init_property(&mut self, mn: u32) {
        self.emit_u30(op::INIT_PROPERTY, mn, -2);
    }
    pub fn delete_property(&mut self, mn: u32) {
        self.emit_u30(op::DELETE_PROPERTY, mn, 0);
    }
    pub fn get_lex(&mut self, mn: u32) {
        self.emit_u30(op::GET_LEX, mn, 1);
    }
    pub fn find_prop_strict(&mut self, mn: u32) {
        self.emit_u30(op::FIND_PROP_STRICT, mn, 1);
    }
    pub fn find_property(&mut self, mn: u32) {
        self.emit_u30(op::FIND_PROPERTY, mn, 1);
    }
    pub fn get_slot(&mut self, slot: u32) {
        self.emit_u30(op::GET_SLOT, slot, 0);
    }
    pub fn set_slot(&mut self, slot: u32) {
        self.emit_u30(op::SET_SLOT, slot, -2);
    }
    pub fn new_function(&mut self, method: u32) {
        self.emit_u30(op::NEW_FUNCTION, method, 1);
    }
    pub fn new_class(&mut self, class_index: u32) {
        self.emit_u30(op::NEW_CLASS, class_index, 0);
    }
    pub fn construct_super(&mut self, argc: u32) {
        self.emit_u30(op::CONSTRUCT_SUPER, argc, -(argc as i32) - 1);
    }
    pub fn call(&mut self, argc: u32) {
        self.emit_u30(op::CALL, argc, -(argc as i32) - 1);
    }
    pub fn construct(&mut self, argc: u32) {
        self.emit_u30(op::CONSTRUCT, argc, -(argc as i32));
    }
    pub fn call_property(&mut self, mn: u32, argc: u32) {
        self.emit_u30_u30(op::CALL_PROPERTY, mn, argc, -(argc as i32));
    }
    pub fn call_prop_void(&mut self, mn: u32, argc: u32) {
        self.emit_u30_u30(op::CALL_PROP_VOID, mn, argc, -(argc as i32) - 1);
    }
    pub fn call_super_void(&mut self, mn: u32, argc: u32) {
        self.emit_u30_u30(op::CALL_SUPER_VOID, mn, argc, -(argc as i32) - 1);
    }
    pub fn construct_prop(&mut self, mn: u32, argc: u32) {
        self.emit_u30_u30(op::CONSTRUCT_PROP, mn, argc, -(argc as i32));
    }
    pub fn new_array(&mut self, count: u32) {
        self.emit_u30(op::NEW_ARRAY, count, -(count as i32) + 1);
    }
    pub fn new_object(&mut self, count: u32) {
        self.emit_u30(op::NEW_OBJECT, count, 1 - 2 * count as i32);
    }

    pub fn branch(&mut self, opcode: u8, label: Label) {
        let at = self.code.len();
        self.code.push(opcode);
        let delta = match opcode {
            op::IF_TRUE | op::IF_FALSE => -1,
            op::IF_EQ | op::IF_NE | op::IF_LT | op::IF_LE | op::IF_GT | op::IF_GE | op::IF_STRICT_EQ | op::IF_STRICT_NE => -2,
            op::JUMP => 0,
            _ => {
                self.fail(format!("opcode {opcode:#04x} is not a branch"));
                0
            }
        };
        self.apply(delta);
        self.code.extend_from_slice(&[0, 0, 0]);
        self.fixups.push((at + 1, label));
    }

    pub fn jump(&mut self, label: Label) {
        self.branch(op::JUMP, label);
    }
    pub fn if_true(&mut self, label: Label) {
        self.branch(op::IF_TRUE, label);
    }
    pub fn if_false(&mut self, label: Label) {
        self.branch(op::IF_FALSE, label);
    }
    pub fn if_eq(&mut self, label: Label) {
        self.branch(op::IF_EQ, label);
    }
    pub fn if_ne(&mut self, label: Label) {
        self.branch(op::IF_NE, label);
    }
    pub fn if_lt(&mut self, label: Label) {
        self.branch(op::IF_LT, label);
    }
    pub fn if_le(&mut self, label: Label) {
        self.branch(op::IF_LE, label);
    }
    pub fn if_gt(&mut self, label: Label) {
        self.branch(op::IF_GT, label);
    }
    pub fn if_ge(&mut self, label: Label) {
        self.branch(op::IF_GE, label);
    }
    pub fn if_strict_eq(&mut self, label: Label) {
        self.branch(op::IF_STRICT_EQ, label);
    }
    pub fn if_strict_ne(&mut self, label: Label) {
        self.branch(op::IF_STRICT_NE, label);
    }

    pub fn return_void(&mut self) {
        self.code.push(op::RETURN_VOID);
        self.stack = 0;
    }

    pub fn return_value(&mut self) {
        self.code.push(op::RETURN_VALUE);
        self.stack = 0;
    }

    pub fn throw(&mut self) {
        self.code.push(op::THROW);
        self.stack = 0;
    }

    /// Resolves labels and returns the code and its deepest operand stack.
    pub fn finish(mut self) -> Result<Code, String> {
        if let Some(e) = self.error.take() {
            return Err(e);
        }
        for (at, label) in self.fixups {
            let Some(target) = self.labels.get(label).copied().flatten() else {
                return Err(format!("label {label} was never placed"));
            };
            let offset = target as i64 - (at as i64 + 3);
            if !(-8_388_608..=8_388_607).contains(&offset) {
                return Err(format!("branch offset {offset} does not fit in s24"));
            }
            let bytes = (offset as i32).to_le_bytes();
            if let Some(slot) = self.code.get_mut(at..at + 3) {
                slot.copy_from_slice(&bytes[..3]);
            } else {
                return Err("branch fix-up is outside the code".into());
            }
        }
        Ok(Code { bytes: self.code, max_stack: u32::try_from(self.max_stack).unwrap_or(u32::MAX) })
    }
}

fn write_u30(out: &mut Vec<u8>, mut v: u32) {
    loop {
        let mut byte = (v & 0x7F) as u8;
        v >>= 7;
        if v != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if v == 0 {
            break;
        }
    }
}

/// The operand-stack change of every opcode that takes no operand.
fn simple_delta(opcode: u8) -> Option<i32> {
    Some(match opcode {
        op::NOP | op::KILL | op::JUMP | op::POP_SCOPE | op::SWAP | op::CONVERT_S | op::CONVERT_I | op::CONVERT_U | op::CONVERT_D | op::CONVERT_B | op::COERCE_A | op::COERCE_S | op::NEGATE | op::INCREMENT | op::DECREMENT | op::TYPEOF | op::NOT | op::BITNOT | op::INCREMENT_I | op::DECREMENT_I | op::NEGATE_I | op::DEBUG_LINE => 0,
        op::THROW | op::PUSH_SCOPE | op::POP | op::RETURN_VALUE | op::SET_LOCAL_0 | op::SET_LOCAL_1 | op::SET_LOCAL_2 | op::SET_LOCAL_3 => -1,
        op::RETURN_VOID => 0,
        op::PUSH_NULL | op::PUSH_UNDEFINED | op::PUSH_TRUE | op::PUSH_FALSE | op::PUSH_NAN | op::DUP | op::GET_GLOBAL_SCOPE | op::GET_LOCAL_0 | op::GET_LOCAL_1 | op::GET_LOCAL_2 | op::GET_LOCAL_3 => 1,
        op::ADD | op::SUBTRACT | op::MULTIPLY | op::DIVIDE | op::MODULO | op::EQUALS | op::STRICT_EQUALS | op::LESS_THAN | op::LESS_EQUALS | op::GREATER_THAN | op::GREATER_EQUALS | op::IN => -1,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_resolve_forward_and_backward() {
        let mut a = Asm::new();
        let end = a.new_label();
        let top = a.new_label();
        a.place(top);
        a.push_byte(1);
        a.if_false(end);
        a.jump(top);
        a.place(end);
        a.return_void();
        let code = a.finish().expect("valid code");
        assert_eq!(code.max_stack, 1);
        // pushbyte(1) at 0..2; iffalse at 2..6: operand at 3..6, target 10 => offset 10 - 6 = 4.
        assert_eq!(&code.bytes[3..6], &[4, 0, 0]);
        // jump at 6..10: operand at 7..10, target 0 => offset 0 - 10 = -10.
        assert_eq!(&code.bytes[7..10], &[0xF6, 0xFF, 0xFF]);
    }

    #[test]
    fn stack_underflow_is_an_error() {
        let mut a = Asm::new();
        a.pop();
        assert!(a.finish().is_err());
    }

    #[test]
    fn unplaced_label_is_an_error() {
        let mut a = Asm::new();
        let l = a.new_label();
        a.jump(l);
        a.return_void();
        assert!(a.finish().is_err());
    }
}
