//! Lowering the script IR to AVM2 bytecode: expressions, statements, functions and frame
//! scripts. A method's register 0 is `this` (the timeline), parameters follow it and then the
//! function's own variables. Timeline variables are dynamic properties of `this`; timeline
//! functions, frame scripts and listener bodies are methods of the generated `MovieClip`
//! subclass. Listener closures are stored once in dynamic properties so `removeEventListener`
//! receives the same closure object it was given.

use crate::abc::Abc;
use crate::asm::{op, Asm, Code};
use crate::{Diagnostic, ListenerPlan};
use anicraft_actions::as3::ir::*;
use anicraft_actions::as3::Decls;
use anicraft_actions::{Property, Seg};
use std::collections::BTreeMap;
use std::sync::Arc;

/// What a body may name: the timeline's variables and functions, the listener properties, the
/// enclosing function's inline functions, its event parameter and its own local types.
pub(crate) struct Env<'a> {
    pub vars: &'a BTreeMap<String, Ty>,
    pub functions: &'a BTreeMap<String, Arc<Function>>,
    pub listeners: &'a [ListenerPlan],
    pub inner: &'a [Arc<Function>],
    pub event_local: Option<u32>,
    pub local_types: &'a [Ty],
    pub ret: Option<Ty>,
}

fn diag(line: u32, message: impl Into<String>) -> Diagnostic {
    Diagnostic { line, column: 0, message: message.into() }
}

pub(crate) fn ptr_of(f: &Arc<Function>) -> usize {
    Arc::as_ptr(f) as usize
}

fn listener_property(listeners: &[ListenerPlan], ptr: usize) -> Option<&str> {
    listeners.iter().find(|l| l.function == ptr).map(|l| l.property_name.as_str())
}

/// The event parameter's register, if the body may read the event.
fn event_local(f: &Function, is_listener: bool) -> Option<u32> {
    f.params
        .iter()
        .position(|p| p.ev)
        .map(|i| 1 + i as u32)
        .or_else(|| (is_listener && !f.params.is_empty()).then_some(1))
}

/// Lowers a timeline function or an inline listener (a method of the generated class).
pub(crate) fn lower_function(
    abc: &mut Abc,
    decls: &Decls,
    listeners: &[ListenerPlan],
    f: &Function,
    is_listener: bool,
) -> Result<Code, Diagnostic> {
    if f.params.len() > f.locals.len() {
        return Err(diag(f.line, "the function has more parameters than local slots"));
    }
    let mut asm = Asm::new();
    asm.get_local(0);
    asm.push_scope();
    for (i, ty) in f.locals.iter().enumerate().skip(f.params.len()) {
        push_default(&mut asm, *ty);
        asm.set_local(1 + i as u32);
    }
    let env = Env {
        vars: &decls.vars,
        functions: &decls.functions,
        listeners,
        inner: &f.inner,
        event_local: event_local(f, is_listener),
        local_types: &f.locals,
        ret: f.ret,
    };
    let mut loops = Vec::new();
    lower_stmts(abc, &env, &mut asm, &f.body, &mut loops)?;
    finish(&mut asm, f.ret);
    asm.finish().map_err(|m| diag(f.line, m))
}

/// Lowers one frame script (a void method of the generated class).
pub(crate) fn lower_frame(
    abc: &mut Abc,
    decls: &Decls,
    listeners: &[ListenerPlan],
    body: &[Stmt],
    inner: &[Arc<Function>],
    line: u32,
) -> Result<Code, Diagnostic> {
    let mut asm = Asm::new();
    asm.get_local(0);
    asm.push_scope();
    let env = Env {
        vars: &decls.vars,
        functions: &decls.functions,
        listeners,
        inner,
        event_local: None,
        local_types: &[],
        ret: None,
    };
    let mut loops = Vec::new();
    lower_stmts(abc, &env, &mut asm, body, &mut loops)?;
    asm.return_void();
    asm.finish().map_err(|m| diag(line, m))
}

/// The method `addFrameScript` registers for a frame: it calls each script on that frame in
/// layer order (the same order the player runs them in).
pub(crate) fn lower_dispatcher(abc: &mut Abc, scripts: &[String]) -> Result<Code, Diagnostic> {
    let mut asm = Asm::new();
    asm.get_local(0);
    asm.push_scope();
    for name in scripts {
        asm.get_local(0);
        asm.call_prop_void(abc.qname_public(name), 0);
    }
    asm.return_void();
    asm.finish().map_err(|m| diag(0, m))
}

/// The generated constructor: `super()`, the listener closures, the timeline variables'
/// defaults and `addFrameScript` for every frame.
pub(crate) fn lower_init(
    abc: &mut Abc,
    decls: &Decls,
    listeners: &[ListenerPlan],
    frames: &[(u32, String)],
) -> Result<Code, Diagnostic> {
    let mut asm = Asm::new();
    asm.get_local(0);
    asm.push_scope();
    asm.get_local(0);
    asm.construct_super(0);
    for l in listeners {
        asm.get_local(0);
        asm.get_local(0);
        asm.get_property(abc.qname_public(&l.method_name));
        asm.set_property(abc.qname_public(&l.property_name));
    }
    for (name, ty) in &decls.vars {
        asm.get_local(0);
        push_default(&mut asm, *ty);
        asm.set_property(abc.qname_public(name));
    }
    for (frame, method) in frames {
        asm.get_local(0);
        push_u32(abc, &mut asm, *frame);
        asm.get_local(0);
        asm.get_property(abc.qname_public(method));
        asm.call_prop_void(abc.qname_public("addFrameScript"), 2);
    }
    asm.return_void();
    asm.finish().map_err(|m| diag(0, m))
}

/// A class initialiser with nothing to do.
pub(crate) fn lower_empty_init() -> Result<Code, Diagnostic> {
    let mut asm = Asm::new();
    asm.get_local(0);
    asm.push_scope();
    asm.return_void();
    asm.finish().map_err(|m| diag(0, m))
}

/// The script initialiser: create the class from `MovieClip` and bind its name in the script's
/// global scope, the pattern Flash CS3 and later write. The global scope object stays on the
/// operand stack for `initproperty`; each base class's scope is pushed before `newclass` and
/// popped after it.
pub(crate) fn lower_script_init(
    class_index: u32,
    class_qname: u32,
    chain: &[u32],
) -> Result<Code, Diagnostic> {
    let Some((&direct_super, bases)) = chain.split_last() else {
        return Err(diag(0, "a timeline class needs MovieClip in its inheritance chain"));
    };
    let mut asm = Asm::new();
    asm.get_local(0);
    asm.push_scope();
    asm.get_scope_object(0);
    for &base in bases {
        asm.get_lex(base);
        asm.push_scope();
    }
    asm.get_lex(direct_super);
    asm.new_class(class_index);
    for _ in bases {
        asm.pop_scope();
    }
    asm.init_property(class_qname);
    asm.return_void();
    asm.finish().map_err(|m| diag(0, m))
}

fn finish(asm: &mut Asm, ret: Option<Ty>) {
    match ret {
        None => asm.return_void(),
        Some(t) => {
            push_default(asm, t);
            coerce_to(asm, t);
            asm.return_value();
        }
    }
}

fn coerce_to(asm: &mut Asm, ty: Ty) {
    match ty {
        Ty::Any => {}
        Ty::Number => asm.convert_d(),
        Ty::Int => asm.convert_i(),
        Ty::Uint => asm.convert_u(),
        Ty::Boolean => asm.convert_b(),
        Ty::String => asm.coerce_s(),
    }
}

fn push_default(asm: &mut Asm, ty: Ty) {
    match ty {
        Ty::Any => asm.push_undefined(),
        Ty::Number => asm.push_nan(),
        Ty::Int | Ty::Uint => asm.push_byte(0),
        Ty::Boolean => asm.push_false(),
        Ty::String => asm.push_null(),
    }
}

fn push_u32(abc: &mut Abc, asm: &mut Asm, v: u32) {
    if v <= 127 {
        asm.push_byte(v as i8);
    } else if v <= i32::MAX as u32 {
        asm.push_int(abc.intern_int(v as i32));
    } else {
        asm.push_double(abc.intern_double(f64::from(v)));
    }
}

fn push_literal(abc: &mut Abc, asm: &mut Asm, v: &Value) {
    match v {
        Value::Undefined => asm.push_undefined(),
        Value::Null => asm.push_null(),
        Value::Bool(true) => asm.push_true(),
        Value::Bool(false) => asm.push_false(),
        Value::Str(s) => {
            let i = abc.intern_string(s);
            asm.push_string(i);
        }
        Value::Num(n) if n.is_nan() => asm.push_nan(),
        Value::Num(n) if n.is_finite() && n.fract() == 0.0 && *n >= i32::MIN as f64 && *n <= i32::MAX as f64 => {
            let i = *n as i32;
            if (-128..=127).contains(&i) && !(i == 0 && n.is_sign_negative()) {
                asm.push_byte(i as i8);
            } else {
                let p = abc.intern_int(i);
                asm.push_int(p);
            }
        }
        Value::Num(n) => {
            let p = abc.intern_double(*n);
            asm.push_double(p);
        }
    }
}

fn need_event(env: &Env<'_>, line: u32, what: &str) -> Result<u32, Diagnostic> {
    env.event_local
        .ok_or_else(|| diag(line, format!("{what} is only available in a listener with an event parameter")))
}

fn place(abc: &mut Abc, env: &Env<'_>, asm: &mut Asm, at: &Place, line: u32) -> Result<(), Diagnostic> {
    match at.base {
        Base::This => asm.get_local(0),
        Base::Stage => {
            asm.get_local(0);
            asm.get_property(abc.qname_public("stage"));
        }
        Base::Target => {
            let l = need_event(env, line, "the event's target")?;
            asm.get_local(l);
            asm.get_property(abc.qname_public("target"));
        }
        Base::Current => {
            let l = need_event(env, line, "the event's currentTarget")?;
            asm.get_local(l);
            asm.get_property(abc.qname_public("currentTarget"));
        }
    }
    let segs = at.path.segments().map_err(|m| diag(line, m))?;
    for seg in segs {
        match seg {
            Seg::Root => {
                asm.get_property(abc.qname_public("root"));
            }
            Seg::Parent => {
                asm.get_property(abc.qname_public("parent"));
            }
            Seg::Child(name) => {
                asm.get_property(abc.qname_public(name));
            }
        }
    }
    Ok(())
}

fn property_name(p: Property) -> &'static str {
    match p {
        Property::X => "x",
        Property::Y => "y",
        Property::Alpha => "alpha",
        Property::Visible => "visible",
        Property::Rotation => "rotation",
        Property::ScaleX => "scaleX",
        Property::ScaleY => "scaleY",
    }
}

fn math_name(f: MathFn) -> &'static str {
    match f {
        MathFn::Min => "min",
        MathFn::Max => "max",
        MathFn::Abs => "abs",
        MathFn::Floor => "floor",
        MathFn::Ceil => "ceil",
        MathFn::Round => "round",
        MathFn::Random => "random",
    }
}

fn event_name(ev: ListenEvent) -> &'static str {
    match ev {
        ListenEvent::Click => "click",
        ListenEvent::Press => "mouseDown",
        ListenEvent::Release => "mouseUp",
        ListenEvent::Over => "mouseOver",
        ListenEvent::Out => "mouseOut",
        ListenEvent::EnterFrame => "enterFrame",
        ListenEvent::KeyDown => "keyDown",
        ListenEvent::KeyUp => "keyUp",
        ListenEvent::Change => "change",
    }
}

fn binary_op(asm: &mut Asm, op: BinOp) {
    match op {
        BinOp::Add => asm.binary(op::ADD),
        BinOp::Sub => asm.binary(op::SUBTRACT),
        BinOp::Mul => asm.binary(op::MULTIPLY),
        BinOp::Div => asm.binary(op::DIVIDE),
        BinOp::Mod => asm.binary(op::MODULO),
        BinOp::Lt => asm.binary(op::LESS_THAN),
        BinOp::Gt => asm.binary(op::GREATER_THAN),
        BinOp::Le => asm.binary(op::LESS_EQUALS),
        BinOp::Ge => asm.binary(op::GREATER_EQUALS),
        BinOp::Eq => asm.binary(op::EQUALS),
        BinOp::Ne => {
            asm.binary(op::EQUALS);
            asm.not();
        }
        BinOp::StrictEq => asm.binary(op::STRICT_EQUALS),
        BinOp::StrictNe => {
            asm.binary(op::STRICT_EQUALS);
            asm.not();
        }
    }
}

fn lower_stmts(abc: &mut Abc, env: &Env<'_>, asm: &mut Asm, list: &[Stmt], loops: &mut Vec<(usize, usize)>) -> Result<(), Diagnostic> {
    for s in list {
        lower_stmt(abc, env, asm, s, loops)?;
    }
    Ok(())
}

fn lower_stmt(abc: &mut Abc, env: &Env<'_>, asm: &mut Asm, st: &Stmt, loops: &mut Vec<(usize, usize)>) -> Result<(), Diagnostic> {
    let line = st.l;
    match &st.s {
        S::Do { x } => {
            lower_expr(abc, env, asm, x, line)?;
            asm.pop();
        }
        S::If { c, a, b } => {
            let els = asm.new_label();
            let end = asm.new_label();
            lower_expr(abc, env, asm, c, line)?;
            asm.if_false(els);
            lower_stmts(abc, env, asm, a, loops)?;
            asm.jump(end);
            asm.place(els);
            lower_stmts(abc, env, asm, b, loops)?;
            asm.place(end);
        }
        S::Loop { c, body, next, first } => {
            let top = asm.new_label();
            let cont = asm.new_label();
            let end = asm.new_label();
            asm.place(top);
            if *first
                && let Some(c) = c
            {
                lower_expr(abc, env, asm, c, line)?;
                asm.if_false(end);
            }
            loops.push((end, cont));
            lower_stmts(abc, env, asm, body, loops)?;
            loops.pop();
            asm.place(cont);
            if let Some(n) = next {
                lower_expr(abc, env, asm, n, line)?;
                asm.pop();
            }
            match c {
                Some(c) => {
                    lower_expr(abc, env, asm, c, line)?;
                    asm.if_true(top);
                }
                None => asm.jump(top),
            }
            asm.place(end);
        }
        S::Break => match loops.last() {
            Some((end, _)) => asm.jump(*end),
            None => return Err(diag(line, "`break` is outside a loop")),
        },
        S::Continue => match loops.last() {
            Some((_, cont)) => asm.jump(*cont),
            None => return Err(diag(line, "`continue` is outside a loop")),
        },
        S::Return { v } => match env.ret {
            None => {
                if let Some(v) = v {
                    lower_expr(abc, env, asm, v, line)?;
                    asm.pop();
                }
                asm.return_void();
            }
            Some(t) => {
                match v {
                    Some(v) => lower_expr(abc, env, asm, v, line)?,
                    None => push_default(asm, t),
                }
                coerce_to(asm, t);
                asm.return_value();
            }
        },
        S::Act { at, m, args } => {
            place(abc, env, asm, at, line)?;
            let argc = match m {
                Method::GotoAndPlay | Method::GotoAndStop => {
                    match args.first() {
                        Some(a) => lower_expr(abc, env, asm, a, line)?,
                        None => asm.push_byte(1),
                    }
                    let mut argc = 1;
                    if let Some(scene) = args.get(1) {
                        lower_expr(abc, env, asm, scene, line)?;
                        argc = 2;
                    }
                    if args.len() > 2 {
                        return Err(diag(line, format!("`{}` takes a frame and a scene", m.name())));
                    }
                    argc
                }
                _ => {
                    if !args.is_empty() {
                        return Err(diag(line, format!("`{}` takes no frame", m.name())));
                    }
                    0
                }
            };
            asm.call_prop_void(abc.qname_public(m.name()), argc);
        }
        S::Trace { args } => {
            let mn = abc.qname_public("trace");
            asm.find_prop_strict(mn);
            for a in args {
                lower_expr(abc, env, asm, a, line)?;
            }
            asm.call_prop_void(mn, args.len() as u32);
        }
        S::Listen { at, ev, f, add } => {
            let ptr = match f {
                FuncRef::Named(n) => match env.functions.get(n) {
                    Some(func) => ptr_of(func),
                    None => return Err(diag(line, format!("there's no function `{n}` on this timeline"))),
                },
                FuncRef::Inline(i) => match env.inner.get(usize::from(*i)) {
                    Some(func) => ptr_of(func),
                    None => return Err(diag(line, "the listener's function is missing")),
                },
            };
            let Some(property) = listener_property(env.listeners, ptr) else {
                return Err(diag(line, "the listener's function has no closure property"));
            };
            place(abc, env, asm, at, line)?;
            let name = abc.intern_string(event_name(*ev));
            asm.push_string(name);
            asm.get_local(0);
            asm.get_property(abc.qname_public(property));
            let method = if *add { "addEventListener" } else { "removeEventListener" };
            asm.call_prop_void(abc.qname_public(method), 2);
        }
    }
    Ok(())
}

fn lower_expr(abc: &mut Abc, env: &Env<'_>, asm: &mut Asm, e: &Expr, line: u32) -> Result<(), Diagnostic> {
    match e {
        Expr::Lit { v } => push_literal(abc, asm, v),
        Expr::Local { i } => asm.get_local(1 + u32::from(*i)),
        Expr::Var { n } => {
            if !env.vars.contains_key(n) {
                return Err(diag(line, format!("`{n}` isn't a variable of this timeline")));
            }
            asm.get_local(0);
            asm.get_property(abc.qname_public(n));
        }
        Expr::Get { at, p } => {
            place(abc, env, asm, at, line)?;
            asm.get_property(abc.qname_public(p.name()));
        }
        Expr::Key => {
            let l = need_event(env, line, "the keyboard event's keyCode")?;
            asm.get_local(l);
            asm.get_property(abc.qname_public("keyCode"));
        }
        Expr::Event => {
            let l = need_event(env, line, "the event")?;
            asm.get_local(l);
        }
        Expr::Un { op: un, x } => {
            lower_expr(abc, env, asm, x, line)?;
            match un {
                UnOp::Neg => asm.negate(),
                UnOp::Plus => asm.convert_d(),
                UnOp::Not => asm.not(),
            }
        }
        Expr::Bin { op: bin, a, b } => {
            lower_expr(abc, env, asm, a, line)?;
            lower_expr(abc, env, asm, b, line)?;
            binary_op(asm, *bin);
        }
        Expr::And { a, b } => {
            let end = asm.new_label();
            lower_expr(abc, env, asm, a, line)?;
            asm.dup();
            asm.if_false(end);
            asm.pop();
            lower_expr(abc, env, asm, b, line)?;
            asm.place(end);
        }
        Expr::Or { a, b } => {
            let end = asm.new_label();
            lower_expr(abc, env, asm, a, line)?;
            asm.dup();
            asm.if_true(end);
            asm.pop();
            lower_expr(abc, env, asm, b, line)?;
            asm.place(end);
        }
        Expr::Cond { c, a, b } => {
            let els = asm.new_label();
            let end = asm.new_label();
            lower_expr(abc, env, asm, c, line)?;
            asm.if_false(els);
            lower_expr(abc, env, asm, a, line)?;
            asm.jump(end);
            asm.place(els);
            lower_expr(abc, env, asm, b, line)?;
            asm.place(end);
        }
        Expr::Math { f, args } => {
            let math = abc.qname_public("Math");
            let name = abc.qname_public(math_name(*f));
            asm.get_lex(math);
            for a in args {
                lower_expr(abc, env, asm, a, line)?;
            }
            asm.call_property(name, args.len() as u32);
        }
        Expr::Call { f, args } => {
            let Some(func) = env.functions.get(f) else {
                return Err(diag(line, format!("there's no function `{f}` on this timeline")));
            };
            let name = abc.qname_public(f);
            asm.get_local(0);
            for a in args {
                lower_expr(abc, env, asm, a, line)?;
            }
            let mut argc = args.len();
            for p in func.params.iter().skip(args.len()) {
                match &p.d {
                    Some(v) => push_literal(abc, asm, v),
                    None => return Err(diag(line, format!("`{f}` is called without its parameter"))),
                }
                argc += 1;
            }
            asm.call_property(name, argc as u32);
        }
        Expr::Same { a, b, ne } => {
            place(abc, env, asm, a, line)?;
            place(abc, env, asm, b, line)?;
            asm.binary(op::STRICT_EQUALS);
            if *ne {
                asm.not();
            }
        }
        Expr::Set { to, op: bin, v } => {
            match bin {
                None => lower_expr(abc, env, asm, v, line)?,
                Some(bin) => {
                    load(abc, env, asm, to, line)?;
                    lower_expr(abc, env, asm, v, line)?;
                    binary_op(asm, *bin);
                }
            }
            store(abc, env, asm, to, line, true)?;
        }
        Expr::Step { to, d, post } => {
            load(abc, env, asm, to, line)?;
            asm.convert_d();
            asm.push_byte(*d);
            asm.binary(op::ADD);
            if *post {
                asm.dup();
                store(abc, env, asm, to, line, false)?;
                asm.push_byte(*d);
                asm.binary(op::SUBTRACT);
            } else {
                store(abc, env, asm, to, line, true)?;
            }
        }
        Expr::Cast { t, x } => {
            lower_expr(abc, env, asm, x, line)?;
            coerce_to(asm, *t);
        }
    }
    Ok(())
}

fn load(abc: &mut Abc, env: &Env<'_>, asm: &mut Asm, to: &LValue, line: u32) -> Result<(), Diagnostic> {
    match to {
        LValue::Local { i } => asm.get_local(1 + u32::from(*i)),
        LValue::Var { n } => {
            if !env.vars.contains_key(n) {
                return Err(diag(line, format!("`{n}` isn't a variable of this timeline")));
            }
            asm.get_local(0);
            asm.get_property(abc.qname_public(n));
        }
        LValue::Prop { at, p } => {
            place(abc, env, asm, at, line)?;
            asm.get_property(abc.qname_public(property_name(*p)));
        }
        LValue::Field { at, p } => {
            place(abc, env, asm, at, line)?;
            asm.get_property(abc.qname_public(p.name()));
        }
        LValue::Text { at } => {
            place(abc, env, asm, at, line)?;
            asm.get_property(abc.qname_public("text"));
        }
    }
    Ok(())
}

/// Stores the value on top of the stack; `keep` leaves it there (the expression's value).
fn store(abc: &mut Abc, env: &Env<'_>, asm: &mut Asm, to: &LValue, line: u32, keep: bool) -> Result<(), Diagnostic> {
    match to {
        LValue::Local { i } => {
            let ty = env.local_types.get(usize::from(*i)).copied().unwrap_or(Ty::Any);
            coerce_to(asm, ty);
            if keep {
                asm.dup();
            }
            asm.set_local(1 + u32::from(*i));
        }
        LValue::Var { n } => {
            let Some(ty) = env.vars.get(n).copied() else {
                return Err(diag(line, format!("`{n}` isn't a variable of this timeline")));
            };
            coerce_to(asm, ty);
            if keep {
                asm.dup();
            }
            asm.get_local(0);
            asm.swap();
            asm.set_property(abc.qname_public(n));
        }
        LValue::Prop { at, p } => {
            if keep {
                asm.dup();
            }
            place(abc, env, asm, at, line)?;
            asm.swap();
            asm.set_property(abc.qname_public(property_name(*p)));
        }
        LValue::Field { at, p } => {
            if keep {
                asm.dup();
            }
            place(abc, env, asm, at, line)?;
            asm.swap();
            asm.set_property(abc.qname_public(p.name()));
        }
        LValue::Text { at } => {
            if keep {
                asm.dup();
            }
            place(abc, env, asm, at, line)?;
            asm.swap();
            asm.set_property(abc.qname_public("text"));
        }
    }
    Ok(())
}


