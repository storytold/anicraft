//! The ABC container: constant pools, namespaces and multinames, method signatures,
//! instances, classes, scripts, traits and method bodies, written as the `DoABC` tag's
//! payload (AVM2 Overview, chapter 4). Clean-room: the layout comes from Adobe's public
//! *ActionScript Virtual Machine 2 Overview* (May 2007) and the SWF File Format
//! Specification; no compiler's code was read.
//!
//! The writer interns every pool entry, so callers may ask for the same string, integer or
//! QName as often as they like. Index 0 is the reserved entry of each pool (`*`, the empty
//! string, the any-namespace); real entries start at 1.

use std::collections::HashMap;

/// ABC minor version written (Flash Player 10 era; what Flash CS3 and later write).
pub const ABC_MINOR: u16 = 16;
/// ABC major version written.
pub const ABC_MAJOR: u16 = 46;

/// A namespace's kind, from AVM2 Overview §4.4.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum NsKind {
    Namespace = 0x08,
    Package = 0x16,
    PackageInternal = 0x17,
    Protected = 0x18,
    Explicit = 0x19,
    StaticProtected = 0x1A,
    Private = 0x05,
}

/// A multiname, from AVM2 Overview §4.5. Only the forms the writer needs are modelled.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Multiname {
    QName { ns: u32, name: u32 },
    QNameA { ns: u32, name: u32 },
    Multiname { name: u32, ns_set: u32 },
    MultinameL { ns_set: u32 },
    TypeName { name: u32, params: Vec<u32> },
}

/// A value in the constant pool, as a trait slot's or a parameter's default names it
/// (AVM2 Overview §4.3): the kind byte plus a pool index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CpoolValue {
    pub kind: u8,
    pub index: u32,
}

impl CpoolValue {
    pub const UNDEFINED: CpoolValue = CpoolValue { kind: 0x00, index: 0 };
    pub const NULL: CpoolValue = CpoolValue { kind: 0x0C, index: 0 };
    pub const TRUE: CpoolValue = CpoolValue { kind: 0x0B, index: 0 };
    pub const FALSE: CpoolValue = CpoolValue { kind: 0x0A, index: 0 };
}

/// A method signature (`method_info`).
#[derive(Clone, Debug)]
pub struct MethodInfo {
    pub name: u32,
    pub return_type: u32,
    pub param_types: Vec<u32>,
    pub options: Vec<CpoolValue>,
    pub param_names: Vec<u32>,
}

/// The kind of a trait, with its payload (`trait_info`, AVM2 Overview §4.6).
#[derive(Clone, Debug)]
pub enum TraitKind {
    Slot { slot_id: u32, type_name: u32, value: Option<CpoolValue> },
    Method { disp_id: u32, method: u32 },
    Getter { disp_id: u32, method: u32 },
    Setter { disp_id: u32, method: u32 },
    Class { slot_id: u32, class_index: u32 },
    Function { slot_id: u32, method: u32 },
    Const { slot_id: u32, type_name: u32, value: Option<CpoolValue> },
}

/// One trait of an instance, class, script or method body.
#[derive(Clone, Debug)]
pub struct Trait {
    pub name: u32,
    pub kind: TraitKind,
    pub metadata: Vec<u32>,
}

/// An instance definition (the runtime side of a class).
#[derive(Clone, Debug)]
pub struct InstanceInfo {
    pub name: u32,
    pub super_name: u32,
    pub flags: u8,
    pub protected_ns: Option<u32>,
    pub interfaces: Vec<u32>,
    pub iinit: u32,
    pub traits: Vec<Trait>,
}

/// A class definition (the static side of a class).
#[derive(Clone, Debug)]
pub struct ClassInfo {
    pub cinit: u32,
    pub traits: Vec<Trait>,
}

/// A script: its initialiser and the traits it defines in the global scope.
#[derive(Clone, Debug)]
pub struct ScriptInfo {
    pub init: u32,
    pub traits: Vec<Trait>,
}

/// An exception handler range (`exception_info`, AVM2 Overview §4.11).
#[derive(Clone, Copy, Debug)]
pub struct ExceptionInfo {
    pub from: u32,
    pub to: u32,
    pub target: u32,
    pub exc_type: u32,
    pub var_name: u32,
}

/// The bytecode and resource declarations of one method.
#[derive(Clone, Debug)]
pub struct MethodBody {
    pub method: u32,
    pub max_stack: u32,
    pub local_count: u32,
    pub init_scope_depth: u32,
    pub max_scope_depth: u32,
    pub code: Vec<u8>,
    pub exceptions: Vec<ExceptionInfo>,
    pub traits: Vec<Trait>,
}

/// The ABC writer: pools, then the tables that reference them.
#[derive(Debug, Default)]
pub struct Abc {
    ints: Vec<i32>,
    uints: Vec<u32>,
    doubles: Vec<f64>,
    strings: Vec<String>,
    namespaces: Vec<(NsKind, u32)>,
    ns_sets: Vec<Vec<u32>>,
    multinames: Vec<Multiname>,
    int_index: HashMap<i32, u32>,
    uint_index: HashMap<u32, u32>,
    double_index: HashMap<u64, u32>,
    string_index: HashMap<String, u32>,
    namespace_index: HashMap<(NsKind, u32), u32>,
    ns_set_index: HashMap<Vec<u32>, u32>,
    multiname_index: HashMap<Multiname, u32>,
    pub methods: Vec<MethodInfo>,
    pub metadata: Vec<(u32, Vec<(u32, u32)>)>,
    pub instances: Vec<InstanceInfo>,
    pub classes: Vec<ClassInfo>,
    pub scripts: Vec<ScriptInfo>,
    pub bodies: Vec<MethodBody>,
}

impl Abc {
    /// An empty ABC with the reserved entry of every pool in place.
    pub fn new() -> Abc {
        let mut a = Abc::default();
        a.ints.push(0);
        a.uints.push(0);
        a.doubles.push(0.0);
        a.strings.push(String::new());
        a.string_index.insert(String::new(), 0);
        a.namespaces.push((NsKind::Namespace, 0));
        a.ns_sets.push(Vec::new());
        a.multinames.push(Multiname::QName { ns: 0, name: 0 });
        a.multiname_index.insert(Multiname::QName { ns: 0, name: 0 }, 0);
        a
    }

    /// The reserved multiname `*` (any type / any name).
    pub fn star(&self) -> u32 {
        0
    }

    pub fn intern_int(&mut self, v: i32) -> u32 {
        if let Some(&i) = self.int_index.get(&v) {
            return i;
        }
        let i = self.ints.len() as u32;
        self.ints.push(v);
        self.int_index.insert(v, i);
        i
    }

    pub fn intern_uint(&mut self, v: u32) -> u32 {
        if let Some(&i) = self.uint_index.get(&v) {
            return i;
        }
        let i = self.uints.len() as u32;
        self.uints.push(v);
        self.uint_index.insert(v, i);
        i
    }

    pub fn intern_double(&mut self, v: f64) -> u32 {
        let bits = v.to_bits();
        if let Some(&i) = self.double_index.get(&bits) {
            return i;
        }
        let i = self.doubles.len() as u32;
        self.doubles.push(v);
        self.double_index.insert(bits, i);
        i
    }

    pub fn intern_string(&mut self, s: &str) -> u32 {
        if let Some(&i) = self.string_index.get(s) {
            return i;
        }
        let i = self.strings.len() as u32;
        self.strings.push(s.to_string());
        self.string_index.insert(s.to_string(), i);
        i
    }

    /// A namespace of `kind` with `name` (interned).
    pub fn namespace(&mut self, kind: NsKind, name: &str) -> u32 {
        let name = self.intern_string(name);
        if let Some(&i) = self.namespace_index.get(&(kind, name)) {
            return i;
        }
        let i = self.namespaces.len() as u32;
        self.namespaces.push((kind, name));
        self.namespace_index.insert((kind, name), i);
        i
    }

    /// The public namespace of the unnamed package.
    pub fn public_namespace(&mut self) -> u32 {
        self.namespace(NsKind::Package, "")
    }

    /// The public namespace of `package` (dotted, `""` for the unnamed package).
    pub fn package_namespace(&mut self, package: &str) -> u32 {
        self.namespace(NsKind::Package, package)
    }

    /// The QName `name` in `ns`.
    pub fn qname(&mut self, ns: u32, name: &str) -> u32 {
        let name = self.intern_string(name);
        self.multiname(Multiname::QName { ns, name })
    }

    /// The QName `name` in the unnamed package.
    pub fn qname_public(&mut self, name: &str) -> u32 {
        let ns = self.public_namespace();
        self.qname(ns, name)
    }

    /// The QName `name` in `package` (`""` for the unnamed package).
    pub fn qname_package(&mut self, package: &str, name: &str) -> u32 {
        let ns = self.package_namespace(package);
        self.qname(ns, name)
    }

    /// The QName of a fully qualified class name (`com.example.Hero` or `MainTimeline`).
    pub fn qname_class(&mut self, class_name: &str) -> u32 {
        match class_name.rsplit_once('.') {
            Some((package, name)) => self.qname_package(package, name),
            None => self.qname_public(class_name),
        }
    }

    pub fn multiname(&mut self, m: Multiname) -> u32 {
        if let Some(&i) = self.multiname_index.get(&m) {
            return i;
        }
        let i = self.multinames.len() as u32;
        self.multinames.push(m.clone());
        self.multiname_index.insert(m, i);
        i
    }

    /// A `MultinameL` over one namespace (used for dynamic property access).
    pub fn multiname_l(&mut self, ns: u32) -> u32 {
        let ns_set = match self.ns_set_index.get(&vec![ns]) {
            Some(&i) => i,
            None => {
                let i = self.ns_sets.len() as u32;
                self.ns_sets.push(vec![ns]);
                self.ns_set_index.insert(vec![ns], i);
                i
            }
        };
        self.multiname(Multiname::MultinameL { ns_set })
    }

    /// Adds a method signature and returns its index.
    pub fn add_method(&mut self, name: &str, param_types: Vec<u32>, return_type: u32, options: Vec<CpoolValue>, param_names: Vec<u32>) -> u32 {
        let name = self.intern_string(name);
        let i = self.methods.len() as u32;
        self.methods.push(MethodInfo { name, return_type, param_types, options, param_names });
        i
    }

    /// Adds a metadata entry and returns its index.
    pub fn add_metadata(&mut self, name: &str, items: Vec<(String, String)>) -> u32 {
        let name = self.intern_string(name);
        let items = items.iter().map(|(k, v)| (self.intern_string(k), self.intern_string(v))).collect();
        let i = self.metadata.len() as u32;
        self.metadata.push((name, items));
        i
    }

    pub fn add_instance(&mut self, instance: InstanceInfo) -> u32 {
        let i = self.instances.len() as u32;
        self.instances.push(instance);
        i
    }

    pub fn add_class(&mut self, class: ClassInfo) -> u32 {
        let i = self.classes.len() as u32;
        self.classes.push(class);
        i
    }

    pub fn add_script(&mut self, script: ScriptInfo) -> u32 {
        let i = self.scripts.len() as u32;
        self.scripts.push(script);
        i
    }

    pub fn add_body(&mut self, body: MethodBody) -> u32 {
        let i = self.bodies.len() as u32;
        self.bodies.push(body);
        i
    }

    /// Serializes the ABC file.
    pub fn write(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&ABC_MINOR.to_le_bytes());
        out.extend_from_slice(&ABC_MAJOR.to_le_bytes());
        self.write_pools(&mut out);
        write_u30(&mut out, self.methods.len() as u32);
        for m in &self.methods {
            write_method(&mut out, m);
        }
        write_u30(&mut out, self.metadata.len() as u32);
        for (name, items) in &self.metadata {
            write_u30(&mut out, *name);
            write_u30(&mut out, items.len() as u32);
            for (key, value) in items {
                write_u30(&mut out, *key);
                write_u30(&mut out, *value);
            }
        }
        write_u30(&mut out, self.instances.len() as u32);
        for i in &self.instances {
            write_instance(&mut out, i);
        }
        for c in &self.classes {
            write_u30(&mut out, c.cinit);
            write_traits(&mut out, &c.traits);
        }
        write_u30(&mut out, self.scripts.len() as u32);
        for s in &self.scripts {
            write_u30(&mut out, s.init);
            write_traits(&mut out, &s.traits);
        }
        write_u30(&mut out, self.bodies.len() as u32);
        for b in &self.bodies {
            write_body(&mut out, b);
        }
        out
    }

    fn write_pools(&self, out: &mut Vec<u8>) {
        write_u30(out, self.ints.len() as u32);
        for v in &self.ints[1..] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        write_u30(out, self.uints.len() as u32);
        for v in &self.uints[1..] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        write_u30(out, self.doubles.len() as u32);
        for v in &self.doubles[1..] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        write_u30(out, self.strings.len() as u32);
        for s in &self.strings[1..] {
            write_string(out, s);
        }
        write_u30(out, self.namespaces.len() as u32);
        for (kind, name) in &self.namespaces[1..] {
            out.push(*kind as u8);
            write_u30(out, *name);
        }
        write_u30(out, self.ns_sets.len() as u32);
        for set in &self.ns_sets[1..] {
            write_u30(out, set.len() as u32);
            for ns in set {
                write_u30(out, *ns);
            }
        }
        write_u30(out, self.multinames.len() as u32);
        for m in &self.multinames[1..] {
            write_multiname(out, m);
        }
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

fn write_string(out: &mut Vec<u8>, s: &str) {
    write_u30(out, s.len() as u32);
    out.extend_from_slice(s.as_bytes());
    out.push(0);
}

fn write_multiname(out: &mut Vec<u8>, m: &Multiname) {
    match m {
        Multiname::QName { ns, name } => {
            out.push(0x07);
            write_u30(out, *ns);
            write_u30(out, *name);
        }
        Multiname::QNameA { ns, name } => {
            out.push(0x0D);
            write_u30(out, *ns);
            write_u30(out, *name);
        }
        Multiname::Multiname { name, ns_set } => {
            out.push(0x09);
            write_u30(out, *name);
            write_u30(out, *ns_set);
        }
        Multiname::MultinameL { ns_set } => {
            out.push(0x1B);
            write_u30(out, *ns_set);
        }
        Multiname::TypeName { name, params } => {
            out.push(0x1D);
            write_u30(out, *name);
            write_u30(out, params.len() as u32);
            for p in params {
                write_u30(out, *p);
            }
        }
    }
}

fn write_method(out: &mut Vec<u8>, m: &MethodInfo) {
    write_u30(out, m.param_types.len() as u32);
    write_u30(out, m.return_type);
    for t in &m.param_types {
        write_u30(out, *t);
    }
    write_u30(out, m.name);
    let mut flags = 0u8;
    if !m.options.is_empty() {
        flags |= 0x08; // HAS_OPTIONAL
    }
    if !m.param_names.is_empty() {
        flags |= 0x80; // HAS_PARAM_NAMES
    }
    out.push(flags);
    if !m.options.is_empty() {
        write_u30(out, m.options.len() as u32);
        for o in &m.options {
            write_u30(out, o.index);
            out.push(o.kind);
        }
    }
    if !m.param_names.is_empty() {
        for n in &m.param_names {
            write_u30(out, *n);
        }
    }
}

fn write_traits(out: &mut Vec<u8>, traits: &[Trait]) {
    write_u30(out, traits.len() as u32);
    for t in traits {
        write_u30(out, t.name);
        let (kind, attr) = match &t.kind {
            TraitKind::Slot { .. } => (0u8, 0u8),
            TraitKind::Method { .. } => (1, 0),
            TraitKind::Getter { .. } => (2, 0),
            TraitKind::Setter { .. } => (3, 0),
            TraitKind::Class { .. } => (4, 0),
            TraitKind::Function { .. } => (5, 0),
            TraitKind::Const { .. } => (6, 0),
        };
        let attr = if t.metadata.is_empty() { attr } else { attr | 0x04 };
        out.push(kind | (attr << 4));
        match &t.kind {
            TraitKind::Slot { slot_id, type_name, value } | TraitKind::Const { slot_id, type_name, value } => {
                write_u30(out, *slot_id);
                write_u30(out, *type_name);
                match value {
                    Some(v) => {
                        write_u30(out, v.index);
                        out.push(v.kind);
                    }
                    None => write_u30(out, 0),
                }
            }
            TraitKind::Method { disp_id, method } | TraitKind::Getter { disp_id, method } | TraitKind::Setter { disp_id, method } => {
                write_u30(out, *disp_id);
                write_u30(out, *method);
            }
            TraitKind::Class { slot_id, class_index } => {
                write_u30(out, *slot_id);
                write_u30(out, *class_index);
            }
            TraitKind::Function { slot_id, method } => {
                write_u30(out, *slot_id);
                write_u30(out, *method);
            }
        }
        if !t.metadata.is_empty() {
            write_u30(out, t.metadata.len() as u32);
            for m in &t.metadata {
                write_u30(out, *m);
            }
        }
    }
}

fn write_instance(out: &mut Vec<u8>, i: &InstanceInfo) {
    write_u30(out, i.name);
    write_u30(out, i.super_name);
    let mut flags = i.flags;
    if i.protected_ns.is_some() {
        flags |= 0x08;
    }
    out.push(flags);
    if let Some(ns) = i.protected_ns {
        write_u30(out, ns);
    }
    write_u30(out, i.interfaces.len() as u32);
    for ns in &i.interfaces {
        write_u30(out, *ns);
    }
    write_u30(out, i.iinit);
    write_traits(out, &i.traits);
}

fn write_body(out: &mut Vec<u8>, b: &MethodBody) {
    write_u30(out, b.method);
    write_u30(out, b.max_stack);
    write_u30(out, b.local_count);
    write_u30(out, b.init_scope_depth);
    write_u30(out, b.max_scope_depth);
    write_u30(out, b.code.len() as u32);
    out.extend_from_slice(&b.code);
    write_u30(out, b.exceptions.len() as u32);
    for e in &b.exceptions {
        write_u30(out, e.from);
        write_u30(out, e.to);
        write_u30(out, e.target);
        write_u30(out, e.exc_type);
        write_u30(out, e.var_name);
    }
    write_traits(out, &b.traits);
}

/// A SWF tag: the 10-bit code and length, long form when the body is 63 bytes or more.
pub fn tag(code: u16, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 6);
    if body.len() < 0x3F {
        out.extend_from_slice(&((code << 6) | body.len() as u16).to_le_bytes());
    } else {
        out.extend_from_slice(&((code << 6) | 0x3F).to_le_bytes());
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    }
    out.extend_from_slice(body);
    out
}

/// The body of a `DoABC` tag (82): flags 0, the block name, then the ABC bytes.
pub fn do_abc_body(name: &str, abc: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(abc.len() + name.len() + 6);
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(name.as_bytes());
    out.push(0);
    out.extend_from_slice(abc);
    out
}

/// A complete `DoABC` tag (82).
pub fn do_abc_tag(name: &str, abc: &[u8]) -> Vec<u8> {
    tag(82, &do_abc_body(name, abc))
}

/// A `SymbolClass` tag (76): character id → fully qualified class name. Character 0 is the
/// main timeline.
pub fn symbol_class_tag(entries: &[(u16, String)]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    for (id, name) in entries {
        body.extend_from_slice(&id.to_le_bytes());
        body.extend_from_slice(name.as_bytes());
        body.push(0);
    }
    tag(76, &body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pools_reserve_index_zero_and_intern() {
        let mut a = Abc::new();
        assert_eq!(a.intern_string(""), 0);
        assert_eq!(a.intern_string("hello"), 1);
        assert_eq!(a.intern_string("hello"), 1);
        assert_eq!(a.star(), 0);
        let public = a.public_namespace();
        assert_ne!(public, 0);
        let q = a.qname_public("trace");
        assert_ne!(q, 0);
        assert_eq!(a.qname_public("trace"), q);
        assert_eq!(a.intern_int(7), 1);
        assert_eq!(a.intern_int(7), 1);
        assert_eq!(a.intern_double(1.5), 1);
        assert_eq!(a.intern_double(1.5), 1);
    }

    #[test]
    fn u30_round_trips_through_the_reader() {
        for v in [0u32, 1, 0x7F, 0x80, 0x3FFF, 0x4000, 0x1F_FFFF, 0x3FFF_FFFF] {
            let mut out = Vec::new();
            write_u30(&mut out, v);
            let (got, n) = crate::verify::read_u30(&out, 0).expect("valid u30");
            assert_eq!(got, v);
            assert_eq!(n, out.len());
        }
    }

    #[test]
    fn tags_have_the_right_header() {
        let short = tag(82, &[1, 2, 3]);
        assert_eq!(u16::from_le_bytes([short[0], short[1]]), (82 << 6) | 3);
        let long = tag(82, &[0; 63]);
        assert_eq!(u16::from_le_bytes([long[0], long[1]]), (82 << 6) | 0x3F);
        assert_eq!(u32::from_le_bytes([long[2], long[3], long[4], long[5]]), 63);
    }

    #[test]
    fn symbol_class_tag_lists_names() {
        let t = symbol_class_tag(&[(0, "MainTimeline".into())]);
        assert_eq!(u16::from_le_bytes([t[0], t[1]]) >> 6, 76);
        assert_eq!(u16::from_le_bytes([t[2], t[3]]), 1);
        assert_eq!(u16::from_le_bytes([t[4], t[5]]), 0);
        assert_eq!(&t[6..t.len() - 1], b"MainTimeline");
        assert_eq!(t[t.len() - 1], 0);
    }
}
