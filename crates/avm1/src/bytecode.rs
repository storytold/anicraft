//! SWF v19 AVM1 action record encoder.

use std::collections::HashMap;

// SWF v19 AVM1 action codes (0x00..=0x7F have no payload; 0x80..=0xFF have a u16 little-endian length).
pub const OP_END: u8 = 0x00;
pub const OP_NEXT_FRAME: u8 = 0x04;
pub const OP_PREV_FRAME: u8 = 0x05;
pub const OP_PLAY: u8 = 0x06;
pub const OP_STOP: u8 = 0x07;
pub const OP_TOGGLE_QUALITY: u8 = 0x08;
pub const OP_STOP_SOUNDS: u8 = 0x09;
pub const OP_SUBTRACT: u8 = 0x0B;
pub const OP_MULTIPLY: u8 = 0x0C;
pub const OP_DIVIDE: u8 = 0x0D;
pub const OP_NOT: u8 = 0x12;
pub const OP_POP: u8 = 0x17;
pub const OP_TO_INTEGER: u8 = 0x18;
pub const OP_GET_VARIABLE: u8 = 0x1C;
pub const OP_SET_VARIABLE: u8 = 0x1D;
pub const OP_GET_PROPERTY: u8 = 0x22;
pub const OP_SET_PROPERTY: u8 = 0x23;
pub const OP_CLONE_SPRITE: u8 = 0x24;
pub const OP_REMOVE_SPRITE: u8 = 0x25;
pub const OP_TRACE: u8 = 0x26;
pub const OP_START_DRAG: u8 = 0x27;
pub const OP_END_DRAG: u8 = 0x28;
pub const OP_RANDOM_NUMBER: u8 = 0x30;
pub const OP_CHAR_TO_ASCII: u8 = 0x32;
pub const OP_ASCII_TO_CHAR: u8 = 0x33;
pub const OP_GET_TIME: u8 = 0x34;
pub const OP_DEFINE_LOCAL: u8 = 0x3C;
pub const OP_CALL_FUNCTION: u8 = 0x3D;
pub const OP_RETURN: u8 = 0x3E;
pub const OP_MODULO: u8 = 0x3F;
pub const OP_NEW_OBJECT: u8 = 0x40;
pub const OP_DEFINE_LOCAL2: u8 = 0x41;
pub const OP_INIT_ARRAY: u8 = 0x42;
pub const OP_INIT_OBJECT: u8 = 0x43;
pub const OP_TYPEOF: u8 = 0x44;
pub const OP_ENUMERATE: u8 = 0x46;
pub const OP_ADD2: u8 = 0x47;
pub const OP_LESS2: u8 = 0x48;
pub const OP_EQUALS2: u8 = 0x49;
pub const OP_TO_NUMBER: u8 = 0x4A;
pub const OP_TO_STRING: u8 = 0x4B;
pub const OP_PUSH_DUPLICATE: u8 = 0x4C;
pub const OP_STACK_SWAP: u8 = 0x4D;
pub const OP_GET_MEMBER: u8 = 0x4E;
pub const OP_SET_MEMBER: u8 = 0x4F;
pub const OP_INCREMENT: u8 = 0x50;
pub const OP_DECREMENT: u8 = 0x51;
pub const OP_CALL_METHOD: u8 = 0x52;
pub const OP_NEW_METHOD: u8 = 0x53;
pub const OP_INSTANCE_OF: u8 = 0x54;
pub const OP_ENUMERATE2: u8 = 0x55;
pub const OP_BIT_AND: u8 = 0x60;
pub const OP_BIT_OR: u8 = 0x61;
pub const OP_BIT_XOR: u8 = 0x62;
pub const OP_BIT_LSHIFT: u8 = 0x63;
pub const OP_BIT_RSHIFT: u8 = 0x64;
pub const OP_BIT_URSHIFT: u8 = 0x65;
pub const OP_STRICT_EQUALS: u8 = 0x66;
pub const OP_GREATER: u8 = 0x67;
pub const OP_EXTENDS: u8 = 0x69;
pub const OP_DELETE: u8 = 0x3A;
pub const OP_DELETE2: u8 = 0x3B;
pub const OP_THROW: u8 = 0x2A;

pub const OP_GOTO_FRAME: u8 = 0x81;
pub const OP_CONSTANT_POOL: u8 = 0x88;
pub const OP_GOTO_LABEL: u8 = 0x8C;
pub const OP_DEFINE_FUNCTION2: u8 = 0x8E;
pub const OP_PUSH: u8 = 0x96;
pub const OP_JUMP: u8 = 0x99;
pub const OP_GET_URL2: u8 = 0x9A;
pub const OP_DEFINE_FUNCTION: u8 = 0x9B;
pub const OP_IF: u8 = 0x9D;
pub const OP_GOTO_FRAME2: u8 = 0x9F;

/// A placeholder for a 16-bit relative branch offset (in `ActionJump` / `ActionIf`).
#[derive(Clone, Copy, Debug)]
pub struct BranchPatch {
    /// Byte index of the `i16` offset field inside `Emitter::buf`.
    offset_pos: usize,
    /// Byte index immediately after the jump instruction (the base of the relative offset).
    after_instr: usize,
}

/// Builds an AVM1 bytecode sequence with a deduplicated string constant pool.
#[derive(Default)]
pub struct Emitter {
    pool: Vec<String>,
    pool_idx: HashMap<String, u16>,
    buf: Vec<u8>,
}

impl Emitter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Current byte position in the instruction body (excluding the final constant pool prefix).
    pub fn pos(&self) -> usize {
        self.buf.len()
    }

    pub fn intern(&mut self, s: &str) -> u16 {
        if let Some(&idx) = self.pool_idx.get(s) {
            return idx;
        }
        let idx = self.pool.len() as u16;
        let owned = s.to_string();
        self.pool.push(owned.clone());
        self.pool_idx.insert(owned, idx);
        idx
    }

    /// Emit a single-byte opcode (`< 0x80`).
    pub fn op(&mut self, code: u8) {
        debug_assert!(code < 0x80);
        self.buf.push(code);
    }

    /// Emit a sized action record (`>= 0x80`) with a `u16` little-endian length prefix.
    pub fn action(&mut self, code: u8, payload: &[u8]) {
        debug_assert!(code >= 0x80);
        self.buf.push(code);
        self.buf.extend_from_slice(&(payload.len() as u16).to_le_bytes());
        self.buf.extend_from_slice(payload);
    }

    pub fn push_str(&mut self, s: &str) {
        if self.pool.len() < 65000 {
            let idx = self.intern(s);
            if idx < 256 {
                self.action(OP_PUSH, &[8, idx as u8]); // Constant8
            } else {
                let le = idx.to_le_bytes();
                self.action(OP_PUSH, &[9, le[0], le[1]]); // Constant16
            }
        } else {
            let mut payload = Vec::with_capacity(s.len() + 2);
            payload.push(0); // String literal
            for &b in s.as_bytes() {
                if b != 0 {
                    payload.push(b);
                }
            }
            payload.push(0);
            self.action(OP_PUSH, &payload);
        }
    }

    pub fn push_null(&mut self) {
        self.action(OP_PUSH, &[2]);
    }

    pub fn push_undefined(&mut self) {
        self.action(OP_PUSH, &[3]);
    }

    pub fn push_bool(&mut self, v: bool) {
        self.action(OP_PUSH, &[5, u8::from(v)]);
    }

    pub fn push_i32(&mut self, v: i32) {
        let mut payload = [0u8; 5];
        payload[0] = 7; // Integer
        payload[1..5].copy_from_slice(&v.to_le_bytes());
        self.action(OP_PUSH, &payload);
    }

    pub fn push_f64(&mut self, v: f64) {
        // SWF v19 ActionPush Double (type 6): two 32-bit little-endian words, high word FIRST!
        let bits = v.to_bits();
        let hi = (bits >> 32) as u32;
        let lo = (bits & 0xFFFF_FFFF) as u32;
        let mut payload = [0u8; 9];
        payload[0] = 6;
        payload[1..5].copy_from_slice(&hi.to_le_bytes());
        payload[5..9].copy_from_slice(&lo.to_le_bytes());
        self.action(OP_PUSH, &payload);
    }

    pub fn push_number(&mut self, v: f64) {
        if v.fract() == 0.0 && v >= f64::from(i32::MIN) && v <= f64::from(i32::MAX) && !(v == 0.0 && v.is_sign_negative()) {
            self.push_i32(v as i32);
        } else {
            self.push_f64(v);
        }
    }

    pub fn goto_frame(&mut self, frame_zero_based: u16) {
        self.action(OP_GOTO_FRAME, &frame_zero_based.to_le_bytes());
    }

    pub fn goto_label(&mut self, label: &str) {
        let mut payload = Vec::with_capacity(label.len() + 1);
        for &b in label.as_bytes() {
            if b != 0 {
                payload.push(b);
            }
        }
        payload.push(0);
        self.action(OP_GOTO_LABEL, &payload);
    }

    pub fn goto_frame2(&mut self, play: bool) {
        let flags = u8::from(play); // bit 0 = PlayFlag, bit 1 = SceneBiasFlag = 0
        self.action(OP_GOTO_FRAME2, &[flags]);
    }

    /// Emit an `ActionJump` (0x99) with a placeholder offset; patch later with [`patch_branch`].
    pub fn emit_jump(&mut self) -> BranchPatch {
        self.emit_branch(OP_JUMP)
    }

    /// Emit an `ActionIf` (0x9D) with a placeholder offset; patch later with [`patch_branch`].
    pub fn emit_if(&mut self) -> BranchPatch {
        self.emit_branch(OP_IF)
    }

    fn emit_branch(&mut self, opcode: u8) -> BranchPatch {
        self.buf.push(opcode);
        self.buf.extend_from_slice(&2u16.to_le_bytes());
        let offset_pos = self.buf.len();
        self.buf.extend_from_slice(&0i16.to_le_bytes());
        let after_instr = self.buf.len();
        BranchPatch { offset_pos, after_instr }
    }

    /// Emit an unconditional jump backward to an already-known byte position `target`.
    pub fn emit_jump_to(&mut self, target: usize) {
        let patch = self.emit_jump();
        self.patch_branch_to(patch, target);
    }

    /// Patch `patch` to jump to the current emission position.
    pub fn patch_branch(&mut self, patch: BranchPatch) {
        let target = self.buf.len();
        self.patch_branch_to(patch, target);
    }

    /// Patch `patch` to jump to `target`.
    pub fn patch_branch_to(&mut self, patch: BranchPatch, target: usize) {
        let delta = (target as isize) - (patch.after_instr as isize);
        let rel = delta.clamp(i16::MIN as isize, i16::MAX as isize) as i16;
        self.buf[patch.offset_pos..patch.offset_pos + 2].copy_from_slice(&rel.to_le_bytes());
    }

    /// Emit `ActionDefineFunction` (0x9B) with `name`, `params`, and pre-compiled `body`.
    pub fn define_function(&mut self, name: &str, params: &[String], body: &[u8]) {
        let mut header = Vec::new();
        write_cstr(&mut header, name);
        header.extend_from_slice(&(params.len() as u16).to_le_bytes());
        for p in params {
            write_cstr(&mut header, p);
        }
        header.extend_from_slice(&(body.len() as u16).to_le_bytes());
        self.action(OP_DEFINE_FUNCTION, &header);
        self.buf.extend_from_slice(body);
    }

    /// Take the emitted instruction bytes while leaving the constant pool intact.
    pub fn take_buf(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.buf)
    }

    /// Finish a top-level AVM1 action stream: prepend `ActionConstantPool` (if non-empty) and
    /// append `OP_END` (`0x00`).
    pub fn finish(self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.buf.len() + 64);
        if !self.pool.is_empty() {
            let mut pool_payload = Vec::new();
            pool_payload.extend_from_slice(&(self.pool.len() as u16).to_le_bytes());
            for s in &self.pool {
                write_cstr(&mut pool_payload, s);
            }
            if pool_payload.len() <= u16::MAX as usize {
                out.push(OP_CONSTANT_POOL);
                out.extend_from_slice(&(pool_payload.len() as u16).to_le_bytes());
                out.extend_from_slice(&pool_payload);
            }
        }
        out.extend_from_slice(&self.buf);
        out.push(OP_END);
        out
    }

    /// Access the constant pool (used so nested function bodies share the outer constant pool).
    pub fn share_pool_from(&mut self, other: &Emitter) {
        self.pool = other.pool.clone();
        self.pool_idx = other.pool_idx.clone();
    }

    /// Merge newly interned constants back from a child emitter into `self`.
    pub fn merge_pool_from(&mut self, child: Emitter) {
        self.pool = child.pool;
        self.pool_idx = child.pool_idx;
    }
}

fn write_cstr(out: &mut Vec<u8>, s: &str) {
    for &b in s.as_bytes() {
        if b != 0 {
            out.push(b);
        }
    }
    out.push(0);
}
