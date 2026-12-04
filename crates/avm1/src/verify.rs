//! Structural SWF v19 AVM1 bytecode verifier.

use std::collections::HashSet;

use crate::bytecode::{OP_END, OP_IF, OP_JUMP};

/// Walk an AVM1 action byte stream and verify:
/// 1. No truncated action headers or payloads.
/// 2. Terminated by `0x00` (`ActionEndFlag`).
/// 3. Every `ActionJump` / `ActionIf` target lands on a valid instruction boundary inside the stream.
pub fn verify(bytes: &[u8]) -> Vec<String> {
    let mut issues = Vec::new();
    if bytes.is_empty() {
        issues.push("empty AVM1 action stream (missing 0x00 end marker)".into());
        return issues;
    }
    let mut boundaries = HashSet::new();
    let mut jumps: Vec<(usize, i16, usize)> = Vec::new();
    let mut pos = 0usize;
    let mut saw_end = false;

    while pos < bytes.len() {
        boundaries.insert(pos);
        let op = bytes[pos];
        pos += 1;
        if op == OP_END {
            saw_end = true;
            break;
        }
        if op >= 0x80 {
            if pos + 2 > bytes.len() {
                issues.push(format!("truncated length for opcode {op:#x} at byte {}", pos - 1));
                break;
            }
            let len = usize::from(u16::from_le_bytes([bytes[pos], bytes[pos + 1]]));
            pos += 2;
            if pos + len > bytes.len() {
                issues.push(format!("truncated payload ({len} bytes) for opcode {op:#x} at byte {}", pos - 3));
                break;
            }
            if (op == OP_JUMP || op == OP_IF) && len == 2 {
                let rel = i16::from_le_bytes([bytes[pos], bytes[pos + 1]]);
                jumps.push((pos - 3, rel, pos + len));
            }
            pos += len;
        }
    }
    boundaries.insert(pos);

    if !saw_end {
        issues.push("AVM1 action stream did not end with 0x00".into());
    }

    for (at, rel, after) in jumps {
        let target = (after as isize) + (rel as isize);
        if target < 0 || (target as usize) > bytes.len() || !boundaries.contains(&(target as usize)) {
            issues.push(format!("branch at byte {at} (offset {rel}) lands at invalid target {target}"));
        }
    }
    issues
}
