//! A structural reader and verifier for ABC files, used by the tests and available to an
//! exporter that wants to check its own output before writing a SWF. It checks the constant
//! pools, every index in the tables and traits, method-body resources, the instruction stream
//! (operand lengths, branch targets, register and pool indices), and computes operand-stack
//! heights over the control-flow graph to confirm `max_stack` and consistent joins.
//!
//! It is a checker, not a player: it does not execute code, and it accepts any ABC the
//! format allows, not only what this crate writes.

use std::collections::{BTreeMap, BTreeSet};

/// One problem found in an ABC file, with the byte offset where it was noticed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    pub offset: usize,
    pub message: String,
}

impl std::fmt::Display for Issue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "at byte {}: {}", self.offset, self.message)
    }
}

/// Reads a variable-length `u30` at `pos`, returning the value and the position after it.
pub fn read_u30(bytes: &[u8], pos: usize) -> Option<(u32, usize)> {
    let mut value = 0u32;
    let mut shift = 0;
    let mut at = pos;
    loop {
        let byte = *bytes.get(at)?;
        at += 1;
        if shift >= 32 {
            return None;
        }
        value |= u32::from(byte & 0x7F) << shift;
        if byte & 0x80 == 0 {
            break;
        }
        shift += 7;
    }
    (value < (1 << 30)).then_some((value, at))
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Reader<'a> {
        Reader { bytes, pos: 0 }
    }

    fn u8(&mut self) -> Result<u8, Issue> {
        let at = self.pos;
        let v = *self.bytes.get(at).ok_or_else(|| Issue { offset: at, message: "unexpected end of ABC".into() })?;
        self.pos += 1;
        Ok(v)
    }

    fn u16(&mut self) -> Result<u16, Issue> {
        let at = self.pos;
        let b = self.bytes.get(at..at + 2).ok_or_else(|| Issue { offset: at, message: "unexpected end of ABC".into() })?;
        self.pos += 2;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Result<u32, Issue> {
        let at = self.pos;
        let b = self.bytes.get(at..at + 4).ok_or_else(|| Issue { offset: at, message: "unexpected end of ABC".into() })?;
        self.pos += 4;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn u30(&mut self) -> Result<u32, Issue> {
        let at = self.pos;
        let (v, next) = read_u30(self.bytes, at).ok_or_else(|| Issue { offset: at, message: "malformed u30".into() })?;
        self.pos = next;
        Ok(v)
    }

    fn f64(&mut self) -> Result<f64, Issue> {
        let at = self.pos;
        let b = self.bytes.get(at..at + 8).ok_or_else(|| Issue { offset: at, message: "unexpected end of ABC".into() })?;
        self.pos += 8;
        let mut a = [0u8; 8];
        a.copy_from_slice(b);
        Ok(f64::from_le_bytes(a))
    }

    fn bytes(&mut self, n: usize) -> Result<&'a [u8], Issue> {
        let at = self.pos;
        let b = self.bytes.get(at..at + n).ok_or_else(|| Issue { offset: at, message: "unexpected end of ABC".into() })?;
        self.pos += n;
        Ok(b)
    }

    fn string(&mut self) -> Result<(), Issue> {
        let n = self.u30()? as usize;
        self.bytes(n)?;
        let end = self.u8()?;
        if end != 0 {
            return Err(Issue { offset: self.pos - 1, message: "string is not zero-terminated".into() });
        }
        Ok(())
    }
}

#[derive(Default)]
struct Pools {
    ints: u32,
    uints: u32,
    doubles: u32,
    strings: u32,
    namespaces: u32,
    ns_sets: u32,
    multinames: u32,
}

#[derive(Default)]
struct Tables {
    methods: u32,
    metadata: u32,
    classes: u32,
    scripts: u32,
}

/// Verifies an ABC file and returns every problem found (empty when it is well-formed).
pub fn verify(abc: &[u8]) -> Vec<Issue> {
    let mut issues = Vec::new();
    let mut r = Reader::new(abc);
    let minor = r.u16().unwrap_or(0);
    let major = r.u16().unwrap_or(0);
    if major != 46 {
        issues.push(Issue { offset: 2, message: format!("ABC major version is {major}, expected 46") });
    }
    if minor > 16 {
        issues.push(Issue { offset: 0, message: format!("ABC minor version is {minor}, expected 16 or less") });
    }
    if r.pos == 0 {
        return issues;
    }
    let pools = match read_pools(&mut r, &mut issues) {
        Ok(p) => p,
        Err(e) => {
            issues.push(e);
            return issues;
        }
    };
    let tables = match read_tables(&mut r, &pools, &mut issues) {
        Ok(t) => t,
        Err(e) => {
            issues.push(e);
            return issues;
        }
    };
    let _ = (pools, tables);
    if r.pos != abc.len() {
        issues.push(Issue { offset: r.pos, message: format!("{} trailing bytes after the ABC", abc.len() - r.pos) });
    }
    issues
}

fn read_pools(r: &mut Reader<'_>, issues: &mut Vec<Issue>) -> Result<Pools, Issue> {
    let mut p = Pools { ints: r.u30()?, ..Pools::default() };
    if p.ints > 0 {
        for _ in 1..p.ints {
            r.u32()?;
        }
    }
    p.uints = r.u30()?;
    if p.uints > 0 {
        for _ in 1..p.uints {
            r.u32()?;
        }
    }
    p.doubles = r.u30()?;
    if p.doubles > 0 {
        for _ in 1..p.doubles {
            r.f64()?;
        }
    }
    p.strings = r.u30()?;
    if p.strings > 0 {
        for _ in 1..p.strings {
            r.string()?;
        }
    }
    p.namespaces = r.u30()?;
    let mut ns_names = Vec::new();
    if p.namespaces > 0 {
        for _ in 1..p.namespaces {
            let kind = r.u8()?;
            let name = r.u30()?;
            if !matches!(kind, 0x05 | 0x08 | 0x16 | 0x17 | 0x18 | 0x19 | 0x1A) {
                issues.push(Issue { offset: r.pos, message: format!("unknown namespace kind {kind:#04x}") });
            }
            ns_names.push(name);
        }
    }
    for name in ns_names {
        if name >= p.strings {
            issues.push(Issue { offset: r.pos, message: format!("namespace name {name} is outside the string pool") });
        }
    }
    p.ns_sets = r.u30()?;
    let mut ns_set_members = Vec::new();
    if p.ns_sets > 0 {
        for _ in 1..p.ns_sets {
            let count = r.u30()?;
            for _ in 0..count {
                ns_set_members.push(r.u30()?);
            }
        }
    }
    for ns in ns_set_members {
        if ns >= p.namespaces {
            issues.push(Issue { offset: r.pos, message: format!("namespace {ns} is outside the namespace pool") });
        }
    }
    p.multinames = r.u30()?;
    if p.multinames > 0 {
        for _ in 1..p.multinames {
            read_multiname(r, &p, issues)?;
        }
    }
    Ok(p)
}

fn read_multiname(r: &mut Reader<'_>, p: &Pools, issues: &mut Vec<Issue>) -> Result<(), Issue> {
    let kind = r.u8()?;
    match kind {
        0x07 | 0x0D => {
            let ns = r.u30()?;
            let name = r.u30()?;
            if ns >= p.namespaces {
                issues.push(Issue { offset: r.pos, message: format!("multiname namespace {ns} is outside the namespace pool") });
            }
            if name >= p.strings {
                issues.push(Issue { offset: r.pos, message: format!("multiname name {name} is outside the string pool") });
            }
        }
        0x09 | 0x0E => {
            let name = r.u30()?;
            let set = r.u30()?;
            if name >= p.strings {
                issues.push(Issue { offset: r.pos, message: format!("multiname name {name} is outside the string pool") });
            }
            if set >= p.ns_sets {
                issues.push(Issue { offset: r.pos, message: format!("multiname namespace set {set} is outside the set pool") });
            }
        }
        0x0F..=0x12 => {
            if kind == 0x0F || kind == 0x10 {
                let name = r.u30()?;
                if name >= p.strings {
                    issues.push(Issue { offset: r.pos, message: format!("multiname name {name} is outside the string pool") });
                }
            }
        }
        0x1B | 0x1C => {
            let set = r.u30()?;
            if set >= p.ns_sets {
                issues.push(Issue { offset: r.pos, message: format!("multiname namespace set {set} is outside the set pool") });
            }
        }
        0x1D => {
            let name = r.u30()?;
            let count = r.u30()?;
            if name >= p.multinames {
                issues.push(Issue { offset: r.pos, message: format!("type name {name} is outside the multiname pool") });
            }
            for _ in 0..count {
                let param = r.u30()?;
                if param >= p.multinames {
                    issues.push(Issue { offset: r.pos, message: format!("type parameter {param} is outside the multiname pool") });
                }
            }
        }
        _ => issues.push(Issue { offset: r.pos, message: format!("unknown multiname kind {kind:#04x}") }),
    }
    Ok(())
}

fn read_tables(r: &mut Reader<'_>, p: &Pools, issues: &mut Vec<Issue>) -> Result<Tables, Issue> {
    let mut t = Tables { methods: r.u30()?, ..Tables::default() };
    for _ in 0..t.methods {
        let param_count = r.u30()?;
        let return_type = r.u30()?;
        if return_type >= p.multinames {
            issues.push(Issue { offset: r.pos, message: format!("return type {return_type} is outside the multiname pool") });
        }
        for _ in 0..param_count {
            let ty = r.u30()?;
            if ty >= p.multinames {
                issues.push(Issue { offset: r.pos, message: format!("parameter type {ty} is outside the multiname pool") });
            }
        }
        let name = r.u30()?;
        if name >= p.strings {
            issues.push(Issue { offset: r.pos, message: format!("method name {name} is outside the string pool") });
        }
        let flags = r.u8()?;
        if flags & 0x08 != 0 {
            let optional_count = r.u30()?;
            if optional_count > param_count {
                issues.push(Issue { offset: r.pos, message: format!("method has {optional_count} optional values for {param_count} parameters") });
            }
            for _ in 0..optional_count {
                let index = r.u30()?;
                let kind = r.u8()?;
                check_value(p, kind, index, r.pos, issues);
            }
        }
        let has_param_names = flags & 0x80 != 0;
        if has_param_names {
            for _ in 0..param_count {
                let n = r.u30()?;
                if n >= p.strings {
                    issues.push(Issue { offset: r.pos, message: format!("parameter name {n} is outside the string pool") });
                }
            }
        }
    }
    t.metadata = r.u30()?;
    for _ in 0..t.metadata {
        let name = r.u30()?;
        if name >= p.strings {
            issues.push(Issue { offset: r.pos, message: format!("metadata name {name} is outside the string pool") });
        }
        let count = r.u30()?;
        for _ in 0..count {
            let key = r.u30()?;
            let value = r.u30()?;
            if key >= p.strings || value >= p.strings {
                issues.push(Issue { offset: r.pos, message: "metadata key or value is outside the string pool".into() });
            }
        }
    }
    t.classes = r.u30()?;
    for _ in 0..t.classes {
        let name = r.u30()?;
        let super_name = r.u30()?;
        if name >= p.multinames || super_name >= p.multinames {
            issues.push(Issue { offset: r.pos, message: "class name or base name is outside the multiname pool".into() });
        }
        let flags = r.u8()?;
        if flags & 0x08 != 0 {
            let ns = r.u30()?;
            if ns >= p.namespaces {
                issues.push(Issue { offset: r.pos, message: format!("protected namespace {ns} is outside the namespace pool") });
            }
        }
        let interfaces = r.u30()?;
        for _ in 0..interfaces {
            let i = r.u30()?;
            if i >= p.multinames {
                issues.push(Issue { offset: r.pos, message: format!("interface {i} is outside the multiname pool") });
            }
        }
        let iinit = r.u30()?;
        if iinit >= t.methods {
            issues.push(Issue { offset: r.pos, message: format!("instance initialiser {iinit} is outside the method table") });
        }
        read_traits(r, p, &t, issues)?;
    }
    for _ in 0..t.classes {
        let cinit = r.u30()?;
        if cinit >= t.methods {
            issues.push(Issue { offset: r.pos, message: format!("class initialiser {cinit} is outside the method table") });
        }
        read_traits(r, p, &t, issues)?;
    }
    t.scripts = r.u30()?;
    for _ in 0..t.scripts {
        let init = r.u30()?;
        if init >= t.methods {
            issues.push(Issue { offset: r.pos, message: format!("script initialiser {init} is outside the method table") });
        }
        read_traits(r, p, &t, issues)?;
    }
    let body_count = r.u30()?;
    let mut seen_bodies = BTreeSet::new();
    for _ in 0..body_count {
        let method = r.u30()?;
        if method >= t.methods {
            issues.push(Issue { offset: r.pos, message: format!("method body {method} is outside the method table") });
        }
        if !seen_bodies.insert(method) {
            issues.push(Issue { offset: r.pos, message: format!("method {method} has two bodies") });
        }
        let max_stack = r.u30()?;
        let local_count = r.u30()?;
        let init_scope = r.u30()?;
        let max_scope = r.u30()?;
        if max_scope < init_scope {
            issues.push(Issue { offset: r.pos, message: format!("method {method}: max scope depth {max_scope} is below its initial depth {init_scope}") });
        }
        if local_count == 0 {
            issues.push(Issue { offset: r.pos, message: format!("method {method}: local_count is 0, so there is no this/global register") });
        }
        let code_len = r.u30()? as usize;
        let code = r.bytes(code_len)?.to_vec();
        let exception_count = r.u30()?;
        let mut exceptions = Vec::new();
        for _ in 0..exception_count {
            let from = r.u30()?;
            let to = r.u30()?;
            let target = r.u30()?;
            let exc_type = r.u30()?;
            let var_name = r.u30()?;
            if from >= to || to as usize > code.len() || target as usize > code.len() {
                issues.push(Issue { offset: r.pos, message: format!("method {method}: exception range {from}..{to} -> {target} is outside the code") });
            }
            if exc_type >= p.multinames || var_name >= p.multinames {
                issues.push(Issue { offset: r.pos, message: format!("method {method}: exception type or name is outside the multiname pool") });
            }
            exceptions.push((from, to, target));
        }
        read_traits(r, p, &t, issues)?;
        verify_code(method, &code, max_stack, local_count, init_scope, max_scope, p, &t, issues);
    }
    // Every method signature that a trait or initialiser points at should have a body in the
    // ABC this crate writes; a missing body is reported because the player would refuse it.
    if seen_bodies.len() != t.methods as usize {
        for m in 0..t.methods {
            if !seen_bodies.contains(&m) {
                issues.push(Issue { offset: r.pos, message: format!("method {m} has no body") });
            }
        }
    }
    Ok(t)
}

fn read_traits(r: &mut Reader<'_>, p: &Pools, t: &Tables, issues: &mut Vec<Issue>) -> Result<(), Issue> {
    let count = r.u30()?;
    for _ in 0..count {
        let name = r.u30()?;
        if name == 0 || name >= p.multinames {
            issues.push(Issue { offset: r.pos, message: format!("trait name {name} is not a valid multiname index") });
        }
        let kind_attr = r.u8()?;
        let kind = kind_attr & 0x0F;
        let attr = kind_attr >> 4;
        match kind {
            0 | 6 => {
                let slot_id = r.u30()?;
                let type_name = r.u30()?;
                if type_name >= p.multinames {
                    issues.push(Issue { offset: r.pos, message: format!("slot type {type_name} is outside the multiname pool") });
                }
                let vindex = r.u30()?;
                if vindex != 0 {
                    let vkind = r.u8()?;
                    check_value(p, vkind, vindex, r.pos, issues);
                }
                if slot_id == 0 {
                    issues.push(Issue { offset: r.pos, message: "slot trait has slot_id 0".into() });
                }
            }
            1..=3 => {
                let _disp = r.u30()?;
                let method = r.u30()?;
                if method >= t.methods {
                    issues.push(Issue { offset: r.pos, message: format!("trait method {method} is outside the method table") });
                }
            }
            4 => {
                let _slot_id = r.u30()?;
                let class = r.u30()?;
                if class >= t.classes {
                    issues.push(Issue { offset: r.pos, message: format!("trait class {class} is outside the class table") });
                }
            }
            5 => {
                let _slot_id = r.u30()?;
                let method = r.u30()?;
                if method >= t.methods {
                    issues.push(Issue { offset: r.pos, message: format!("trait function {method} is outside the method table") });
                }
            }
            _ => issues.push(Issue { offset: r.pos, message: format!("unknown trait kind {kind}") }),
        }
        if attr & 0x04 != 0 {
            let n = r.u30()?;
            for _ in 0..n {
                let m = r.u30()?;
                if m >= t.metadata {
                    issues.push(Issue { offset: r.pos, message: format!("trait metadata {m} is outside the metadata table") });
                }
            }
        }
        if attr & !0x07 != 0 {
            issues.push(Issue { offset: r.pos, message: format!("trait attribute bits {attr:#x} are not defined") });
        }
    }
    Ok(())
}

fn check_value(p: &Pools, kind: u8, index: u32, offset: usize, issues: &mut Vec<Issue>) {
    let (ok, what) = match kind {
        0x00 | 0x0A | 0x0B | 0x0C => (index == 0, "a kind without a value"),
        0x03 => (index < p.ints, "the int pool"),
        0x04 => (index < p.uints, "the uint pool"),
        0x06 => (index < p.doubles, "the double pool"),
        0x01 => (index < p.strings, "the string pool"),
        _ => (false, "a known value kind"),
    };
    if !ok {
        issues.push(Issue { offset, message: format!("constant value kind {kind:#04x} index {index} is not in {what}") });
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Control {
    Next,
    Jump,
    Cond,
    Switch,
    Return,
    Throw,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operands {
    None,
    U8,
    U30,
    U30U30,
    S24,
    Switch,
    Debug,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Effect {
    Fixed(i32, i32),
    Args { extra: i32, pushes: i32 },
    NewArray,
    NewObject,
}

struct Info {
    operands: Operands,
    effect: Effect,
    control: Control,
    /// The multiname operand's position (1 for u30, 1 for u30u30), when it is one.
    multiname: bool,
    /// The operand is a local register.
    local: bool,
    /// The operand is a string-pool index.
    string: bool,
    /// The operand is an int-pool index.
    int: bool,
    /// The operand is a uint-pool index.
    uint: bool,
    /// The operand is a double-pool index.
    double: bool,
    /// The operand is a namespace-pool index.
    namespace: bool,
    /// The operand is a method index.
    method: bool,
    /// The operand is a class index.
    class: bool,
    /// The operand is a slot index.
    slot: bool,
}

impl Info {
    fn plain(effect: Effect) -> Info {
        Info {
            operands: Operands::None,
            effect,
            control: Control::Next,
            multiname: false,
            local: false,
            string: false,
            int: false,
            uint: false,
            double: false,
            namespace: false,
            method: false,
            class: false,
            slot: false,
        }
    }
}
fn info(op: u8) -> Option<Info> {
    use Operands::*;
    let i = match op {
        0x01 => Info::plain(Effect::Fixed(0, 0)),
        0x02 => Info::plain(Effect::Fixed(0, 0)),
        0x03 => Info { control: Control::Throw, ..Info::plain(Effect::Fixed(1, 0)) },
        0x04 => Info { operands: U30, multiname: true, ..Info::plain(Effect::Fixed(1, 1)) },
        0x05 => Info { operands: U30, multiname: true, ..Info::plain(Effect::Fixed(2, 0)) },
        0x06 => Info { operands: U30, string: true, ..Info::plain(Effect::Fixed(0, 0)) },
        0x07 => Info::plain(Effect::Fixed(1, 0)),
        0x08 => Info { operands: U30, local: true, ..Info::plain(Effect::Fixed(0, 0)) },
        0x09 => Info::plain(Effect::Fixed(0, 0)),
        0x0C..=0x0F => Info { operands: S24, control: Control::Cond, ..Info::plain(Effect::Fixed(2, 0)) },
        0x10 => Info { operands: S24, control: Control::Jump, ..Info::plain(Effect::Fixed(0, 0)) },
        0x11 | 0x12 => Info { operands: S24, control: Control::Cond, ..Info::plain(Effect::Fixed(1, 0)) },
        0x13..=0x1A => Info { operands: S24, control: Control::Cond, ..Info::plain(Effect::Fixed(2, 0)) },
        0x1B => Info { operands: Switch, control: Control::Switch, ..Info::plain(Effect::Fixed(1, 0)) },
        0x1C => Info::plain(Effect::Fixed(1, 0)),
        0x1D => Info::plain(Effect::Fixed(0, 0)),
        0x1E => Info::plain(Effect::Fixed(2, 1)),
        0x1F => Info::plain(Effect::Fixed(2, 1)),
        0x20 => Info::plain(Effect::Fixed(0, 1)),
        0x21 => Info::plain(Effect::Fixed(0, 1)),
        0x23 => Info::plain(Effect::Fixed(2, 1)),
        0x24 => Info { operands: U8, ..Info::plain(Effect::Fixed(0, 1)) },
        0x25 => Info { operands: U30, ..Info::plain(Effect::Fixed(0, 1)) },
        0x26..=0x28 => Info::plain(Effect::Fixed(0, 1)),
        0x29 => Info::plain(Effect::Fixed(1, 0)),
        0x2A => Info::plain(Effect::Fixed(1, 2)),
        0x2B => Info::plain(Effect::Fixed(2, 2)),
        0x2C => Info { operands: U30, string: true, ..Info::plain(Effect::Fixed(0, 1)) },
        0x2D => Info { operands: U30, int: true, ..Info::plain(Effect::Fixed(0, 1)) },
        0x2E => Info { operands: U30, uint: true, ..Info::plain(Effect::Fixed(0, 1)) },
        0x2F => Info { operands: U30, double: true, ..Info::plain(Effect::Fixed(0, 1)) },
        0x30 => Info::plain(Effect::Fixed(1, 0)),
        0x31 => Info { operands: U30, namespace: true, ..Info::plain(Effect::Fixed(0, 1)) },
        0x32 => Info { operands: U30U30, ..Info::plain(Effect::Fixed(0, 1)) },
        0x40 => Info { operands: U30, method: true, ..Info::plain(Effect::Fixed(0, 1)) },
        0x41 => Info { operands: U30, ..Info::plain(Effect::Args { extra: 2, pushes: 1 }) },
        0x42 => Info { operands: U30, ..Info::plain(Effect::Args { extra: 1, pushes: 1 }) },
        0x43 => Info { operands: U30U30, ..Info::plain(Effect::Args { extra: 1, pushes: 1 }) },
        0x44 => Info { operands: U30U30, method: true, ..Info::plain(Effect::Args { extra: 1, pushes: 1 }) },
        0x45 => Info { operands: U30U30, multiname: true, ..Info::plain(Effect::Args { extra: 1, pushes: 1 }) },
        0x46 => Info { operands: U30U30, multiname: true, ..Info::plain(Effect::Args { extra: 1, pushes: 1 }) },
        0x47 => Info { control: Control::Return, ..Info::plain(Effect::Fixed(0, 0)) },
        0x48 => Info { control: Control::Return, ..Info::plain(Effect::Fixed(1, 0)) },
        0x49 => Info { operands: U30, ..Info::plain(Effect::Args { extra: 1, pushes: 0 }) },
        0x4A => Info { operands: U30U30, multiname: true, ..Info::plain(Effect::Args { extra: 1, pushes: 1 }) },
        0x4C => Info { operands: U30U30, multiname: true, ..Info::plain(Effect::Args { extra: 1, pushes: 1 }) },
        0x4E => Info { operands: U30U30, multiname: true, ..Info::plain(Effect::Args { extra: 1, pushes: 0 }) },
        0x4F => Info { operands: U30U30, multiname: true, ..Info::plain(Effect::Args { extra: 1, pushes: 0 }) },
        0x50..=0x52 => Info::plain(Effect::Fixed(1, 1)),
        0x53 => Info { operands: U30, ..Info::plain(Effect::Args { extra: 1, pushes: 1 }) },
        0x55 => Info { operands: U30, ..Info::plain(Effect::NewObject) },
        0x56 => Info { operands: U30, ..Info::plain(Effect::NewArray) },
        0x57 => Info::plain(Effect::Fixed(0, 1)),
        0x58 => Info { operands: U30, class: true, ..Info::plain(Effect::Fixed(1, 1)) },
        0x59 => Info { operands: U30, multiname: true, ..Info::plain(Effect::Fixed(1, 1)) },
        0x5A => Info { operands: U30, ..Info::plain(Effect::Fixed(0, 1)) },
        0x5D => Info { operands: U30, multiname: true, ..Info::plain(Effect::Fixed(0, 1)) },
        0x5E => Info { operands: U30, multiname: true, ..Info::plain(Effect::Fixed(0, 1)) },
        0x5F => Info { operands: U30, multiname: true, ..Info::plain(Effect::Fixed(0, 1)) },
        0x60 => Info { operands: U30, multiname: true, ..Info::plain(Effect::Fixed(0, 1)) },
        0x61 => Info { operands: U30, multiname: true, ..Info::plain(Effect::Fixed(2, 0)) },
        0x62 => Info { operands: U30, local: true, ..Info::plain(Effect::Fixed(0, 1)) },
        0x63 => Info { operands: U30, local: true, ..Info::plain(Effect::Fixed(1, 0)) },
        0x64 => Info::plain(Effect::Fixed(0, 1)),
        0x65 => Info { operands: U8, ..Info::plain(Effect::Fixed(0, 1)) },
        0x66 => Info { operands: U30, multiname: true, ..Info::plain(Effect::Fixed(1, 1)) },
        0x67 => Info { operands: U30, ..Info::plain(Effect::Fixed(0, 1)) },
        0x68 => Info { operands: U30, multiname: true, ..Info::plain(Effect::Fixed(2, 0)) },
        0x69 | 0x6B => Info::plain(Effect::Fixed(0, 0)),
        0x6A => Info { operands: U30, multiname: true, ..Info::plain(Effect::Fixed(1, 1)) },
        0x6C => Info { operands: U30, slot: true, ..Info::plain(Effect::Fixed(1, 1)) },
        0x6D => Info { operands: U30, slot: true, ..Info::plain(Effect::Fixed(2, 0)) },
        0x6E => Info { operands: U30, slot: true, ..Info::plain(Effect::Fixed(0, 1)) },
        0x6F => Info { operands: U30, slot: true, ..Info::plain(Effect::Fixed(1, 0)) },
        0x70..=0x78 => Info::plain(Effect::Fixed(1, 1)),
        0x80 => Info { operands: U30, multiname: true, ..Info::plain(Effect::Fixed(1, 1)) },
        0x81..=0x85 => Info::plain(Effect::Fixed(1, 1)),
        0x86 => Info { operands: U30, multiname: true, ..Info::plain(Effect::Fixed(1, 1)) },
        0x87 => Info::plain(Effect::Fixed(2, 1)),
        0x88 | 0x89 => Info::plain(Effect::Fixed(1, 1)),
        0x90 | 0x91 | 0x93 | 0x95 | 0x96 | 0x97 => Info::plain(Effect::Fixed(1, 1)),
        0x92 | 0x94 => Info { operands: U30, local: true, ..Info::plain(Effect::Fixed(0, 0)) },
        0xA0..=0xB0 => Info::plain(Effect::Fixed(2, 1)),
        0xB1 => Info::plain(Effect::Fixed(2, 1)),
        0xB2 => Info { operands: U30, multiname: true, ..Info::plain(Effect::Fixed(1, 1)) },
        0xB3 => Info::plain(Effect::Fixed(2, 1)),
        0xB4 => Info::plain(Effect::Fixed(2, 1)),
        0xC0 | 0xC1 | 0xC4 => Info::plain(Effect::Fixed(1, 1)),
        0xC2 | 0xC3 => Info { operands: U30, local: true, ..Info::plain(Effect::Fixed(0, 0)) },
        0xC5..=0xC7 => Info::plain(Effect::Fixed(2, 1)),
        0xD0..=0xD3 => Info::plain(Effect::Fixed(0, 1)),
        0xD4..=0xD7 => Info::plain(Effect::Fixed(1, 0)),
        0xEF => Info { operands: Debug, ..Info::plain(Effect::Fixed(0, 0)) },
        0xF0 => Info { operands: U30, ..Info::plain(Effect::Fixed(0, 0)) },
        0xF1 => Info { operands: U30, string: true, ..Info::plain(Effect::Fixed(0, 0)) },
        0xF2 | 0xF3 => Info { operands: U30, ..Info::plain(Effect::Fixed(0, 0)) },
        _ => return std::option::Option::None,
    };
    Some(i)
}

#[allow(clippy::too_many_arguments)]
fn verify_code(method: u32, code: &[u8], max_stack: u32, local_count: u32, init_scope: u32, max_scope: u32, p: &Pools, t: &Tables, issues: &mut Vec<Issue>) {
    if code.is_empty() {
        issues.push(Issue { offset: 0, message: format!("method {method}: the code is empty") });
        return;
    }
    type InstrEntry = (usize, i32, i32, Control, Vec<usize>, bool);
    let mut instrs: BTreeMap<usize, InstrEntry> = BTreeMap::new();
    let mut pc = 0usize;
    let mut scope = i64::from(init_scope);
    let mut max_seen_scope = scope;
    while pc < code.len() {
        let start = pc;
        let op = code[pc];
        pc += 1;
        let Some(info) = info(op) else {
            issues.push(Issue { offset: start, message: format!("method {method}: unknown opcode {op:#04x}") });
            return;
        };
        let mut multiname = None;
        let mut local = None;
        let mut string = None;
        let mut int = None;
        let mut uint = None;
        let mut double = None;
        let mut namespace = None;
        let mut meth = None;
        let mut class = None;
        let mut slot = None;
        let mut branch = None;
        let mut switch_offsets: Option<(i32, Vec<i32>)> = None;
        let mut argc = 0u32;
        let mut debug_reg = None;
        let mut debug_string = None;
        match info.operands {
            Operands::None => {}
            Operands::U8 => {
                let at = pc;
                let Some(&v) = code.get(pc) else {
                    issues.push(Issue { offset: start, message: format!("method {method}: truncated instruction") });
                    return;
                };
                pc += 1;
                if info.local {
                    local = Some(u32::from(v));
                }
                if op == 0xEF {
                    debug_reg = Some(v);
                }
                if info.string {
                    string = Some(u32::from(v));
                }
                let _ = at;
            }
            Operands::U30 => {
                let at = pc;
                let Some((v, next)) = read_u30(code, pc) else {
                    issues.push(Issue { offset: start, message: format!("method {method}: malformed u30 operand") });
                    return;
                };
                pc = next;
                if info.multiname {
                    multiname = Some(v);
                }
                if info.local {
                    local = Some(v);
                }
                if info.string {
                    string = Some(v);
                }
                if info.int {
                    int = Some(v);
                }
                if info.uint {
                    uint = Some(v);
                }
                if info.double {
                    double = Some(v);
                }
                if info.namespace {
                    namespace = Some(v);
                }
                if info.method {
                    meth = Some(v);
                }
                if info.class {
                    class = Some(v);
                }
                if info.slot {
                    slot = Some(v);
                }
                if matches!(op, 0x41 | 0x42 | 0x49 | 0x53 | 0x55 | 0x56) {
                    argc = v;
                }
                if op == 0xEF {
                    // handled by Debug below; U30 is not used for debug
                }
                let _ = at;
            }
            Operands::U30U30 => {
                let Some((a, next)) = read_u30(code, pc) else {
                    issues.push(Issue { offset: start, message: format!("method {method}: malformed u30 operand") });
                    return;
                };
                pc = next;
                let Some((b, next)) = read_u30(code, pc) else {
                    issues.push(Issue { offset: start, message: format!("method {method}: malformed u30 operand") });
                    return;
                };
                pc = next;
                if info.multiname {
                    multiname = Some(a);
                }
                if info.method {
                    meth = Some(b);
                }
                if op == 0x44 {
                    // callstatic: method index first, then argc.
                    meth = Some(a);
                }
                if matches!(op, 0x41 | 0x42 | 0x49 | 0x53 | 0x55 | 0x56 | 0x43 | 0x44 | 0x45 | 0x46 | 0x4A | 0x4C | 0x4E | 0x4F) {
                    argc = b;
                }
            }
            Operands::S24 => {
                let Some(b) = code.get(pc..pc + 3) else {
                    issues.push(Issue { offset: start, message: format!("method {method}: truncated branch") });
                    return;
                };
                let raw = i32::from_le_bytes([b[0], b[1], b[2], if b[2] & 0x80 != 0 { 0xFF } else { 0 }]);
                pc += 3;
                branch = Some((pc as i64 + i64::from(raw)) as i32);
            }
            Operands::Switch => {
                let Some(b) = code.get(pc..pc + 3) else {
                    issues.push(Issue { offset: start, message: format!("method {method}: truncated lookupswitch") });
                    return;
                };
                let raw = i32::from_le_bytes([b[0], b[1], b[2], if b[2] & 0x80 != 0 { 0xFF } else { 0 }]);
                pc += 3;
                let Some((count, next)) = read_u30(code, pc) else {
                    issues.push(Issue { offset: start, message: format!("method {method}: malformed lookupswitch") });
                    return;
                };
                pc = next;
                let mut offsets = Vec::new();
                for _ in 0..=count {
                    let Some(b) = code.get(pc..pc + 3) else {
                        issues.push(Issue { offset: start, message: format!("method {method}: truncated lookupswitch") });
                        return;
                    };
                    let raw = i32::from_le_bytes([b[0], b[1], b[2], if b[2] & 0x80 != 0 { 0xFF } else { 0 }]);
                    pc += 3;
                    offsets.push(raw);
                }
                switch_offsets = Some((raw, offsets));
            }
            Operands::Debug => {
                let ty = code.get(pc).copied().unwrap_or(0);
                pc += 1;
                let Some((s, next)) = read_u30(code, pc) else {
                    issues.push(Issue { offset: start, message: format!("method {method}: malformed debug info") });
                    return;
                };
                pc = next;
                debug_string = Some(s);
                let reg = code.get(pc).copied().unwrap_or(0);
                pc += 1;
                debug_reg = Some(reg);
                let Some((_, next)) = read_u30(code, pc) else {
                    issues.push(Issue { offset: start, message: format!("method {method}: malformed debug info") });
                    return;
                };
                pc = next;
                let _ = ty;
            }
        }
        // Check operand indices.
        if let Some(mn) = multiname
            && mn >= p.multinames
        {
            issues.push(Issue { offset: start, message: format!("method {method}: multiname {mn} is outside the pool") });
        }
        if let Some(s) = string.or(debug_string)
            && s >= p.strings
        {
            issues.push(Issue { offset: start, message: format!("method {method}: string {s} is outside the pool") });
        }
        if let Some(i) = int
            && i >= p.ints
        {
            issues.push(Issue { offset: start, message: format!("method {method}: int {i} is outside the pool") });
        }
        if let Some(u) = uint
            && u >= p.uints
        {
            issues.push(Issue { offset: start, message: format!("method {method}: uint {u} is outside the pool") });
        }
        if let Some(d) = double
            && d >= p.doubles
        {
            issues.push(Issue { offset: start, message: format!("method {method}: double {d} is outside the pool") });
        }
        if let Some(ns) = namespace
            && ns >= p.namespaces
        {
            issues.push(Issue { offset: start, message: format!("method {method}: namespace {ns} is outside the pool") });
        }
        if let Some(m) = meth
            && m >= t.methods
        {
            issues.push(Issue { offset: start, message: format!("method {method}: method {m} is outside the table") });
        }
        if let Some(c) = class
            && c >= t.classes
        {
            issues.push(Issue { offset: start, message: format!("method {method}: class {c} is outside the table") });
        }
        if let Some(s) = slot
            && s == 0
        {
            issues.push(Issue { offset: start, message: format!("method {method}: slot 0 is reserved") });
        }
        if let Some(r) = local.or(debug_reg.map(u32::from))
            && r >= local_count
        {
            issues.push(Issue { offset: start, message: format!("method {method}: register {r} is outside local_count {local_count}") });
        }
        // Operand stack effect.
        let (pops, pushes) = match info.effect {
            Effect::Fixed(pops, pushes) => (pops, pushes),
            Effect::Args { extra, pushes } => (extra + argc as i32, pushes),
            Effect::NewArray => (argc as i32, 1),
            Effect::NewObject => (2 * argc as i32, 1),
        };
        // Scope tracking (linear; our code pushes once at the start).
        if op == 0x30 {
            scope += 1;
            max_seen_scope = max_seen_scope.max(scope);
        } else if op == 0x1D {
            scope -= 1;
            if scope < i64::from(init_scope) {
                issues.push(Issue { offset: start, message: format!("method {method}: popscope below the initial scope depth") });
            }
        }
        // Successors.
        let mut targets = Vec::new();
        let mut falls_through = true;
        match info.control {
            Control::Next => {}
            Control::Jump => {
                falls_through = false;
                if let Some(t) = branch {
                    targets.push(t);
                }
            }
            Control::Cond => {
                if let Some(t) = branch {
                    targets.push(t);
                }
            }
            Control::Switch => {
                falls_through = false;
                if let Some((default, cases)) = switch_offsets {
                    targets.push((start as i64 + i64::from(default)) as i32);
                    for off in cases {
                        targets.push((start as i64 + i64::from(off)) as i32);
                    }
                }
            }
            Control::Return | Control::Throw => falls_through = false,
        }
        let mut abs_targets = Vec::new();
        for t in targets {
            if t < 0 || t as usize >= code.len() {
                issues.push(Issue { offset: start, message: format!("method {method}: branch target {t} is outside the code") });
            } else {
                abs_targets.push(t as usize);
            }
        }
        instrs.insert(start, (pc - start, pops, pushes, info.control, abs_targets, falls_through));
    }
    if max_seen_scope > i64::from(max_scope) {
        issues.push(Issue { offset: 0, message: format!("method {method}: scope depth {max_seen_scope} exceeds max_scope_depth {max_scope}") });
    }
    // Every branch target must be an instruction boundary.
    for (&start, (_, _, _, _, targets, _)) in &instrs {
        for &t in targets {
            if !instrs.contains_key(&t) {
                issues.push(Issue { offset: start, message: format!("method {method}: branch target {t} is not an instruction boundary") });
            }
        }
    }
    // Stack heights over the control-flow graph.
    let mut heights: BTreeMap<usize, i32> = BTreeMap::new();
    let mut work = vec![0usize];
    heights.insert(0, 0);
    let mut deepest = 0i32;
    while let Some(pc) = work.pop() {
        let Some(&(_, pops, pushes, control, ref targets, falls_through)) = instrs.get(&pc) else {
            continue;
        };
        let Some(&h) = heights.get(&pc) else { continue };
        if h < pops {
            issues.push(Issue { offset: pc, message: format!("method {method}: operand stack underflows ({h} < {pops})") });
            continue;
        }
        let after = h - pops + pushes;
        deepest = deepest.max(after);
        let mut nexts = targets.clone();
        if falls_through {
            nexts.push(pc + instrs.get(&pc).map_or(0, |i| i.0));
        }
        for t in nexts {
            if t >= code.len() {
                issues.push(Issue { offset: pc, message: format!("method {method}: execution falls off the end") });
                continue;
            }
            if !instrs.contains_key(&t) {
                continue;
            }
            match heights.get(&t) {
                None => {
                    heights.insert(t, after);
                    work.push(t);
                }
                Some(&old) if old != after => {
                    issues.push(Issue { offset: t, message: format!("method {method}: stack height {after} at a join that expects {old}") });
                }
                Some(_) => {}
            }
        }
        if matches!(control, Control::Return | Control::Throw) && h != pops {
            issues.push(Issue { offset: pc, message: format!("method {method}: return with {} value(s) left on the stack", h - pops) });
        }
    }
    if deepest > max_stack as i32 {
        issues.push(Issue { offset: 0, message: format!("method {method}: needs stack {deepest}, max_stack is {max_stack}") });
    }
    if heights.len() < instrs.len() {
        // Unreachable instructions are allowed (a compiler may leave dead code), so this is
        // not an issue; the stack pass simply never visits them.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn u30_rejects_five_byte_overflow() {
        assert!(read_u30(&[0xFF, 0xFF, 0xFF, 0xFF, 0xFF], 0).is_none());
    }

    #[test]
    fn empty_input_is_reported_not_panicked() {
        let issues = verify(&[]);
        assert!(!issues.is_empty());
    }
}
