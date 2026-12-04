//! A clean-room AVM2 (`DoABC`) writer and a lowering of AniCraft's ActionScript 3.0 script IR
//! to verifier-clean bytecode (AVM2 Overview, May 2007; SWF File Format Specification).
//!
//! The model is a [`Movie`] of [`Timeline`]s. The main timeline has character id 0; a symbol
//! timeline carries its SWF character id. Each timeline becomes a subclass of
//! `flash.display.MovieClip` with the timeline's functions and frame scripts as methods, its
//! frame scripts registered through `addFrameScript` in the constructor, and its variables as
//! dynamic properties of the instance. [`Movie::compile`] returns the ABC bytes, the `DoABC`
//! and `SymbolClass` tag bodies, and honest diagnostics for anything the subset cannot express.
//!
//! Everything is derived from the public format documentation. No compiler's code was read.

pub mod abc;
pub mod asm;
mod codegen;
pub mod verify;

use abc::{Abc, ClassInfo, CpoolValue, InstanceInfo, MethodBody, ScriptInfo, Trait, TraitKind};
use anicraft_actions::as3::ir::{FuncRef, Function, S, Stmt, Ty, Value};
use anicraft_actions::as3::Decls;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

/// One thing the AVM2 backend could not compile, at the script line it came from. The script
/// IR carries lines but not columns, so `column` is 0 when it is unknown (which is honest:
/// the exporter does not invent a position).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub line: u32,
    pub column: u32,
    pub message: String,
}

impl Diagnostic {
    pub fn at(line: u32, message: impl Into<String>) -> Diagnostic {
        Diagnostic { line, column: 0, message: message.into() }
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line > 0 {
            write!(f, "line {}", self.line)?;
            if self.column > 0 {
                write!(f, ", column {}", self.column)?;
            }
            write!(f, ": {}", self.message)
        } else {
            f.write_str(&self.message)
        }
    }
}

impl std::error::Error for Diagnostic {}

/// One compiled frame script. Several scripts may share a frame (one per layer); they run in
/// the order they appear here, which is the order the player runs them in.
#[derive(Clone, Debug)]
pub struct FrameScript {
    /// The 0-based frame the script runs on (as `addFrameScript` counts).
    pub frame: u32,
    pub body: Vec<Stmt>,
    /// Functions written in place inside it (listeners).
    pub inner: Vec<Arc<Function>>,
    /// The source line the script starts on, for diagnostics.
    pub line: u32,
}

/// A timeline to compile: the main timeline (`character_id` 0) or a symbol timeline.
#[derive(Clone, Debug)]
pub struct Timeline {
    /// The class name the SWF's `SymbolClass` binds the character to (`MainTimeline` for the
    /// root, or the symbol's linkage class).
    pub class_name: String,
    /// The SWF character id; 0 is the main timeline.
    pub character_id: u16,
    /// The timeline's frame scripts, in frame order (top layer first within a frame).
    pub scripts: Vec<FrameScript>,
    /// The variables and functions its frame scripts declare.
    pub decls: Decls,
}

impl Timeline {
    pub fn new(class_name: impl Into<String>, character_id: u16, decls: Decls) -> Timeline {
        Timeline { class_name: class_name.into(), character_id, scripts: Vec::new(), decls }
    }
}

/// A movie to compile.
#[derive(Clone, Debug, Default)]
pub struct Movie {
    /// The `DoABC` block name (empty is what most tools write).
    pub name: String,
    pub timelines: Vec<Timeline>,
}

/// The result of [`Movie::compile`].
#[derive(Clone, Debug, Default)]
pub struct Output {
    /// The ABC file bytes (empty when a diagnostic stopped the export).
    pub abc: Vec<u8>,
    /// A complete `DoABC` tag (82) around [`Output::abc`], with [`Movie::name`].
    pub do_abc: Vec<u8>,
    /// A complete `SymbolClass` tag (76), mapping every character to its class name.
    pub symbol_class: Vec<u8>,
    /// The `SymbolClass` entries, for a caller that builds its own tag.
    pub symbol_class_entries: Vec<(u16, String)>,
    /// Everything that could not be compiled, with the line it came from.
    pub diagnostics: Vec<Diagnostic>,
    /// Frame scripts that lowered successfully.
    pub scripts_compiled: usize,
    /// Frame scripts that did not (their timeline's ABC is not emitted).
    pub scripts_unsupported: usize,
}

impl Output {
    /// Whether the ABC and tags were produced (no diagnostic stopped the export).
    pub fn ok(&self) -> bool {
        self.diagnostics.is_empty()
    }
}

/// A listener's closure: which function it is, the method that implements it, and the dynamic
/// property on the instance that keeps the one closure object `removeEventListener` needs.
#[derive(Clone, Debug)]
pub(crate) struct ListenerPlan {
    pub function: usize,
    pub method_name: String,
    pub property_name: String,
}

/// Names a `MovieClip` member cannot take: our generated code calls these, and the IR reads and
/// writes them as built-in properties, so a timeline variable or function of the same name
/// would be shadowed (or would shadow the built-in) instead of behaving as the player does.
const RESERVED_NAMES: &[&str] = &[
    "addFrameScript",
    "addEventListener",
    "removeEventListener",
    "stop",
    "play",
    "gotoAndPlay",
    "gotoAndStop",
    "nextFrame",
    "prevFrame",
    "nextScene",
    "prevScene",
    "trace",
    "Math",
    "x",
    "y",
    "alpha",
    "visible",
    "rotation",
    "scaleX",
    "scaleY",
    "currentFrame",
    "totalFrames",
    "currentLabel",
    "mouseX",
    "mouseY",
    "name",
    "text",
    "length",
    "stage",
    "root",
    "parent",
];

/// The scope depths of the generated methods. A script initialiser starts with the global
/// scope in reach (`init_scope_depth` 1), pushes the global object, then the scope of every
/// class in `MovieClip`'s inheritance chain, and reaches 9. `newclass` captures that chain, so
/// the class initialiser runs at 9, instance methods at 10 (the class chain plus the instance
/// itself), and every method pushes `this` once more, which is the `max_scope_depth` it
/// declares. This is the pattern Flash CS3 and later write (the values line up with the base
/// chain below); the AVM2 Overview only requires that the code stay within the declared range.
const SCRIPT_INIT_SCOPE: u32 = 1;
const SCRIPT_MAX_SCOPE: u32 = 9;
const CLASS_INIT_SCOPE: u32 = 9;
const CLASS_INIT_MAX_SCOPE: u32 = 10;
const METHOD_SCOPE: u32 = 10;
const METHOD_MAX_SCOPE: u32 = 11;

/// The inheritance chain of `flash.display.MovieClip`, outermost first. The script initialiser
/// pushes each base class's scope before `newclass`, exactly as Flash's compiler does, so that
/// the class and its methods see inherited members through their scope chain.
const MOVIECLIP_CHAIN: &[(&str, &str)] = &[
    ("", "Object"),
    ("flash.events", "EventDispatcher"),
    ("flash.display", "DisplayObject"),
    ("flash.display", "InteractiveObject"),
    ("flash.display", "DisplayObjectContainer"),
    ("flash.display", "Sprite"),
    ("flash.display", "MovieClip"),
];

impl Movie {
    pub fn new(name: impl Into<String>) -> Movie {
        Movie { name: name.into(), timelines: Vec::new() }
    }

    /// Compiles every timeline. A diagnostic anywhere stops the ABC and tags from being
    /// emitted (an ABC with a missing frame script would silently behave differently), but the
    /// counts still say how much lowered.
    pub fn compile(&self) -> Output {
        let mut abc = Abc::new();
        let mut diagnostics = Vec::new();
        let mut scripts_compiled = 0usize;
        let mut scripts_unsupported = 0usize;
        let mut entries: Vec<(u16, String)> = Vec::new();
        let mut ids = BTreeSet::new();
        let mut classes = BTreeSet::new();
        for t in &self.timelines {
            if !ids.insert(t.character_id) {
                diagnostics.push(Diagnostic::at(0, format!("two timelines use character id {}", t.character_id)));
            }
            if !classes.insert(t.class_name.clone()) {
                diagnostics.push(Diagnostic::at(0, format!("two timelines use the class name `{}`", t.class_name)));
            }
            match build_timeline(&mut abc, t) {
                Ok(()) => {
                    scripts_compiled += t.scripts.len();
                    entries.push((t.character_id, t.class_name.clone()));
                }
                Err(ds) => {
                    scripts_unsupported += t.scripts.len();
                    diagnostics.extend(ds);
                }
            }
        }
        if !diagnostics.is_empty() {
            return Output {
                diagnostics,
                scripts_compiled,
                scripts_unsupported,
                ..Output::default()
            };
        }
        let bytes = abc.write();
        let do_abc = abc::do_abc_tag(&self.name, &bytes);
        let symbol_class = abc::symbol_class_tag(&entries);
        Output {
            abc: bytes,
            do_abc,
            symbol_class,
            symbol_class_entries: entries,
            diagnostics,
            scripts_compiled,
            scripts_unsupported,
        }
    }
}

fn build_timeline(abc: &mut Abc, t: &Timeline) -> Result<(), Vec<Diagnostic>> {
    let mut diags = Vec::new();
    if !valid_qualified_name(&t.class_name) {
        diags.push(Diagnostic::at(0, format!("`{}` is not a valid class name", t.class_name)));
        return Err(diags);
    }
    let mut names = NameAllocator::new();
    for n in RESERVED_NAMES {
        names.reserve(n);
    }
    let mut timeline_functions: Vec<(String, Arc<Function>)> = Vec::new();
    for (name, f) in &t.decls.functions {
        names.reserve(name);
        if !valid_identifier(name) {
            diags.push(Diagnostic::at(f.line, format!("`{name}` is not a valid function name")));
        } else if RESERVED_NAMES.contains(&name.as_str()) {
            diags.push(Diagnostic::at(f.line, format!("`{name}` is a built-in MovieClip member and can't be a timeline function")));
        } else if t.decls.vars.contains_key(name) {
            diags.push(Diagnostic::at(f.line, format!("`{name}` is both a variable and a function of this timeline")));
        } else {
            timeline_functions.push((name.clone(), f.clone()));
        }
    }
    for name in t.decls.vars.keys() {
        names.reserve(name);
        if !valid_identifier(name) {
            diags.push(Diagnostic::at(0, format!("`{name}` is not a valid variable name")));
        } else if RESERVED_NAMES.contains(&name.as_str()) {
            diags.push(Diagnostic::at(0, format!("`{name}` is a built-in MovieClip member and can't be a timeline variable")));
        }
    }
    if !diags.is_empty() {
        return Err(diags);
    }

    // Listeners: every function used by addEventListener/removeEventListener gets a stable
    // closure property on the instance and a method on the class.
    let mut listeners: BTreeMap<usize, ListenerPlan> = BTreeMap::new();
    let mut inline_functions: Vec<(String, Arc<Function>)> = Vec::new();
    let mut scan = ScanCtx { decls: &t.decls, names: &mut names, listeners: &mut listeners, inline_functions: &mut inline_functions, work: Vec::new(), diags: &mut diags };
    let mut scanned: BTreeSet<usize> = BTreeSet::new();
    for s in &t.scripts {
        scan.body(&s.body, &s.inner);
    }
    for (_, f) in &timeline_functions {
        if scanned.insert(codegen::ptr_of(f)) {
            scan.body(&f.body, &f.inner);
        }
    }
    while let Some(f) = scan.work.pop() {
        if scanned.insert(codegen::ptr_of(&f)) {
            scan.body(&f.body, &f.inner);
        }
    }
    if !diags.is_empty() {
        return Err(diags);
    }

    let mut functions: Vec<(String, Arc<Function>)> = timeline_functions;
    functions.extend(inline_functions);
    let mut listener_plans: Vec<ListenerPlan> = listeners.into_values().collect();
    listener_plans.sort_by(|a, b| a.property_name.cmp(&b.property_name));

    // Frame scripts: one method each, plus one dispatcher per frame registered with
    // addFrameScript (several scripts can share a frame, one per layer).
    let mut ordered: Vec<&FrameScript> = t.scripts.iter().collect();
    ordered.sort_by_key(|s| s.frame);
    let mut script_methods: Vec<(String, &FrameScript)> = Vec::new();
    for s in &ordered {
        let name = names.alloc("script");
        script_methods.push((name, s));
    }
    let mut groups: BTreeMap<u32, Vec<String>> = BTreeMap::new();
    for (name, s) in &script_methods {
        groups.entry(s.frame).or_default().push(name.clone());
    }
    let mut frames: Vec<(u32, String)> = Vec::new();
    for frame in groups.keys() {
        frames.push((*frame, names.alloc("frame")));
    }

    let class_qname = abc.qname_class(&t.class_name);
    let movieclip = abc.qname_package("flash.display", "MovieClip");
    let chain: Vec<u32> = MOVIECLIP_CHAIN.iter().map(|(package, name)| abc.qname_package(package, name)).collect();

    // The constructor, class initialiser, function methods, script methods and dispatchers.
    let mut traits: Vec<(String, u32)> = Vec::new();
    let iinit = add_void_method(abc, "constructor");
    match codegen::lower_init(abc, &t.decls, &listener_plans, &frames) {
        Ok(code) => {
            abc.add_body(body(iinit, code, 1, METHOD_SCOPE, METHOD_MAX_SCOPE));
        }
        Err(d) => diags.push(d),
    }
    let cinit = add_void_method(abc, "class_init");
    match codegen::lower_empty_init() {
        Ok(code) => {
            abc.add_body(body(cinit, code, 1, CLASS_INIT_SCOPE, CLASS_INIT_MAX_SCOPE));
        }
        Err(d) => diags.push(d),
    }
    for (name, f) in &functions {
        let method = match add_function_method(abc, name, f) {
            Ok(m) => m,
            Err(d) => {
                diags.push(d);
                continue;
            }
        };
        let is_listener = listeners_contain(&listener_plans, f);
        match codegen::lower_function(abc, &t.decls, &listener_plans, f, is_listener) {
            Ok(code) => {
                abc.add_body(body(method, code, 1 + f.locals.len() as u32, METHOD_SCOPE, METHOD_MAX_SCOPE));
            }
            Err(d) => diags.push(d),
        }
        traits.push((name.clone(), method));
    }
    for (name, s) in &script_methods {
        let method = add_void_method(abc, name);
        match codegen::lower_frame(abc, &t.decls, &listener_plans, &s.body, &s.inner, s.line) {
            Ok(code) => {
                abc.add_body(body(method, code, 1, METHOD_SCOPE, METHOD_MAX_SCOPE));
            }
            Err(d) => diags.push(d),
        }
        traits.push((name.clone(), method));
    }
    for (frame, name) in &frames {
        let method = add_void_method(abc, name);
        let scripts = groups.get(frame).map(Vec::as_slice).unwrap_or(&[]);
        match codegen::lower_dispatcher(abc, scripts) {
            Ok(code) => {
                abc.add_body(body(method, code, 1, METHOD_SCOPE, METHOD_MAX_SCOPE));
            }
            Err(d) => diags.push(d),
        }
        traits.push((name.clone(), method));
    }

    let instance_traits = traits
        .iter()
        .map(|(name, method)| method_trait(abc, name, *method))
        .collect();
    let instance_index = abc.add_instance(InstanceInfo {
        name: class_qname,
        super_name: movieclip,
        flags: 0,
        protected_ns: None,
        interfaces: Vec::new(),
        iinit,
        traits: instance_traits,
    });
    abc.add_class(ClassInfo { cinit, traits: Vec::new() });

    let script_init = add_void_method(abc, "script_init");
    match codegen::lower_script_init(instance_index, class_qname, &chain) {
        Ok(code) => {
            abc.add_body(body(script_init, code, 1, SCRIPT_INIT_SCOPE, SCRIPT_MAX_SCOPE));
        }
        Err(d) => diags.push(d),
    }
    abc.add_script(ScriptInfo {
        init: script_init,
        traits: vec![Trait {
            name: class_qname,
            kind: TraitKind::Class { slot_id: 1, class_index: instance_index },
            metadata: Vec::new(),
        }],
    });

    if diags.is_empty() { Ok(()) } else { Err(diags) }
}

fn body(method: u32, code: asm::Code, local_count: u32, init_scope_depth: u32, max_scope_depth: u32) -> MethodBody {
    MethodBody {
        method,
        max_stack: code.max_stack,
        local_count,
        init_scope_depth,
        max_scope_depth,
        code: code.bytes,
        exceptions: Vec::new(),
        traits: Vec::new(),
    }
}

fn add_void_method(abc: &mut Abc, name: &str) -> u32 {
    let void = abc.qname_public("void");
    abc.add_method(name, Vec::new(), void, Vec::new(), Vec::new())
}

fn add_function_method(abc: &mut Abc, name: &str, f: &Function) -> Result<u32, Diagnostic> {
    let param_types = f.params.iter().map(|p| type_multiname(abc, p.t)).collect();
    let return_type = match f.ret {
        None => abc.qname_public("void"),
        Some(t) => type_multiname(abc, t),
    };
    let options = optional_values(abc, f)?;
    Ok(abc.add_method(name, param_types, return_type, options, Vec::new()))
}

fn type_multiname(abc: &mut Abc, ty: Ty) -> u32 {
    match ty {
        Ty::Any => abc.star(),
        Ty::Number => abc.qname_public("Number"),
        Ty::Int => abc.qname_public("int"),
        Ty::Uint => abc.qname_public("uint"),
        Ty::Boolean => abc.qname_public("Boolean"),
        Ty::String => abc.qname_public("String"),
    }
}

fn optional_values(abc: &mut Abc, f: &Function) -> Result<Vec<CpoolValue>, Diagnostic> {
    let mut first = f.params.len();
    for (i, p) in f.params.iter().enumerate() {
        if p.d.is_some() {
            first = first.min(i);
        }
    }
    if first == f.params.len() {
        return Ok(Vec::new());
    }
    for p in f.params.iter().skip(first) {
        if p.d.is_none() {
            return Err(Diagnostic::at(f.line, "a parameter without a default follows one with a default"));
        }
    }
    let mut out = Vec::new();
    for p in f.params.iter().skip(first) {
        if let Some(v) = &p.d {
            out.push(cpool_value(abc, v));
        }
    }
    Ok(out)
}

fn cpool_value(abc: &mut Abc, v: &Value) -> CpoolValue {
    match v {
        Value::Undefined => CpoolValue::UNDEFINED,
        Value::Null => CpoolValue::NULL,
        Value::Bool(true) => CpoolValue::TRUE,
        Value::Bool(false) => CpoolValue::FALSE,
        Value::Num(n) => CpoolValue { kind: 0x06, index: abc.intern_double(*n) },
        Value::Str(s) => CpoolValue { kind: 0x01, index: abc.intern_string(s) },
    }
}

fn method_trait(abc: &mut Abc, name: &str, method: u32) -> Trait {
    Trait {
        name: abc.qname_public(name),
        kind: TraitKind::Method { disp_id: 0, method },
        metadata: Vec::new(),
    }
}

fn listeners_contain(listeners: &[ListenerPlan], f: &Arc<Function>) -> bool {
    let ptr = codegen::ptr_of(f);
    listeners.iter().any(|l| l.function == ptr)
}

struct ScanCtx<'a> {
    decls: &'a Decls,
    names: &'a mut NameAllocator,
    listeners: &'a mut BTreeMap<usize, ListenerPlan>,
    inline_functions: &'a mut Vec<(String, Arc<Function>)>,
    work: Vec<Arc<Function>>,
    diags: &'a mut Vec<Diagnostic>,
}

impl ScanCtx<'_> {
    fn body(&mut self, body: &[Stmt], inner: &[Arc<Function>]) {
        for st in body {
            match &st.s {
                S::If { a, b, .. } => {
                    self.body(a, inner);
                    self.body(b, inner);
                }
                S::Loop { body, .. } => {
                    self.body(body, inner);
                }
                S::Listen { f, .. } => {
                    let func = match f {
                        FuncRef::Named(n) => self.decls.functions.get(n).cloned(),
                        FuncRef::Inline(i) => inner.get(usize::from(*i)).cloned(),
                    };
                    let Some(func) = func else {
                        self.diags.push(Diagnostic::at(st.l, "the listener's function is missing"));
                        continue;
                    };
                    let ptr = codegen::ptr_of(&func);
                    self.listeners.entry(ptr).or_insert_with(|| {
                        let method_name = match f {
                            FuncRef::Named(n) => n.clone(),
                            FuncRef::Inline(_) => {
                                let name = self.names.alloc("listener");
                                self.inline_functions.push((name.clone(), func.clone()));
                                name
                            }
                        };
                        let property_name = self.names.alloc("listener_prop");
                        ListenerPlan { function: ptr, method_name, property_name }
                    });
                    self.work.push(func);
                }
                _ => {}
            }
        }
    }
}

struct NameAllocator {
    used: BTreeSet<String>,
    next: u32,
}

impl NameAllocator {
    fn new() -> NameAllocator {
        NameAllocator { used: BTreeSet::new(), next: 0 }
    }

    fn reserve(&mut self, name: &str) {
        self.used.insert(name.to_string());
    }

    fn alloc(&mut self, kind: &str) -> String {
        loop {
            let name = format!("__anicraft_{kind}_{}", self.next);
            self.next = self.next.saturating_add(1);
            if self.used.insert(name.clone()) {
                return name;
            }
        }
    }
}

fn valid_qualified_name(s: &str) -> bool {
    !s.is_empty() && s.split('.').all(valid_identifier)
}

fn valid_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' || c == '$' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}
