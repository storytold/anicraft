//! Clean-room AST → SWF v19 AVM1 bytecode lowering.

use std::collections::HashSet;

use crate::ast::{As2Class, AssignOp, BinOp, Expr, Stmt, UnaryOp, UpdateOp};
use crate::bytecode::{
    BranchPatch, Emitter, OP_ADD2, OP_ASCII_TO_CHAR, OP_BIT_AND, OP_BIT_LSHIFT, OP_BIT_OR, OP_BIT_RSHIFT,
    OP_BIT_URSHIFT, OP_BIT_XOR, OP_CALL_FUNCTION, OP_CALL_METHOD, OP_CHAR_TO_ASCII, OP_CLONE_SPRITE, OP_DEFINE_LOCAL,
    OP_DEFINE_LOCAL2, OP_DELETE, OP_DELETE2, OP_DIVIDE, OP_END_DRAG, OP_ENUMERATE2, OP_EQUALS2, OP_EXTENDS,
    OP_GET_MEMBER, OP_GET_TIME, OP_GET_URL2, OP_GET_VARIABLE, OP_GREATER, OP_INIT_ARRAY, OP_INIT_OBJECT,
    OP_INSTANCE_OF, OP_LESS2, OP_MODULO, OP_MULTIPLY, OP_NEW_METHOD, OP_NEW_OBJECT, OP_NEXT_FRAME, OP_NOT, OP_PLAY,
    OP_POP, OP_PREV_FRAME, OP_PUSH_DUPLICATE, OP_RANDOM_NUMBER, OP_REMOVE_SPRITE, OP_RETURN, OP_SET_MEMBER,
    OP_SET_VARIABLE, OP_STACK_SWAP, OP_START_DRAG, OP_STOP, OP_STOP_SOUNDS, OP_STRICT_EQUALS, OP_SUBTRACT, OP_THROW,
    OP_TOGGLE_QUALITY, OP_TO_INTEGER, OP_TO_NUMBER, OP_TRACE, OP_TYPEOF,
};

struct LoopCtx {
    breaks: Vec<BranchPatch>,
    continues: Vec<BranchPatch>,
}

struct ClassScope {
    name: String,
    instance_members: HashSet<String>,
    static_members: HashSet<String>,
    is_static_method: bool,
}

struct Compiler {
    em: Emitter,
    loops: Vec<LoopCtx>,
    class_scope: Option<ClassScope>,
    locals: HashSet<String>,
}

pub fn compile_stmts(stmts: &[Stmt]) -> Vec<u8> {
    let mut c = Compiler { em: Emitter::new(), loops: Vec::new(), class_scope: None, locals: HashSet::new() };
    for s in stmts {
        c.stmt(s);
    }
    c.em.finish()
}

pub fn compile_class(class: &As2Class) -> Vec<u8> {
    let mut instance_members = HashSet::new();
    let mut static_members = HashSet::new();
    for f in &class.fields {
        if f.is_static {
            static_members.insert(f.name.clone());
        } else {
            instance_members.insert(f.name.clone());
        }
    }
    for m in &class.methods {
        if m.is_static {
            static_members.insert(m.name.clone());
        } else {
            instance_members.insert(m.name.clone());
        }
    }

    let mut c = Compiler {
        em: Emitter::new(),
        loops: Vec::new(),
        class_scope: Some(ClassScope {
            name: class.name.clone(),
            instance_members,
            static_members,
            is_static_method: false,
        }),
        locals: HashSet::new(),
    };
    // Build constructor function (prepend instance field initializers to constructor body).
    let (ctor_params, mut ctor_body) = class.ctor.clone().unwrap_or_else(|| (Vec::new(), Vec::new()));
    let mut full_ctor = Vec::new();
    for f in &class.fields {
        if !f.is_static
            && let Some(init) = &f.init
        {
            full_ctor.push(Stmt::Expr(Expr::Assign {
                op: AssignOp::Set,
                target: Box::new(Expr::Member { object: Box::new(Expr::This), prop: f.name.clone() }),
                value: Box::new(init.clone()),
            }));
        }
    }
    full_ctor.append(&mut ctor_body);

    // Emit `_global.<ClassName> = function(...) { ... }`:
    // First create nested package objects if dotted, or set directly on `_global`.
    let parts: Vec<&str> = class.name.split('.').collect();
    let short = *parts.last().unwrap_or(&"Object");
    c.em.push_str("_global");
    c.em.op(OP_GET_VARIABLE);
    for &pkg in &parts[..parts.len().saturating_sub(1)] {
        // Ensure package object exists.
        c.em.op(OP_PUSH_DUPLICATE);
        c.em.push_str(pkg);
        c.em.op(OP_GET_MEMBER);
        c.em.push_undefined();
        c.em.op(OP_EQUALS2);
        c.em.op(OP_NOT);
        let exists = c.em.emit_if();
        c.em.op(OP_PUSH_DUPLICATE);
        c.em.push_str(pkg);
        c.em.push_i32(0);
        c.em.op(OP_INIT_OBJECT);
        c.em.op(OP_SET_MEMBER);
        c.em.patch_branch(exists);
        c.em.push_str(pkg);
        c.em.op(OP_GET_MEMBER);
    }
    c.em.push_str(short);
    let ctor_bytes = c.compile_nested_body(&ctor_params, &full_ctor, false);
    c.em.define_function("", &ctor_params, &ctor_bytes);
    c.em.op(OP_SET_MEMBER);

    // Inheritance: `ActionExtends` pops SuperConstructor then SubConstructor.
    if let Some(base) = &class.extends {
        c.push_global_path(&class.name);
        c.push_global_path(base);
        c.em.op(OP_EXTENDS);
    }

    // Instance methods on `<Class>.prototype.<method>` and static methods on `<Class>.<method>`.
    for m in &class.methods {
        if m.is_static {
            c.push_global_path(&class.name);
        } else {
            c.push_global_path(&class.name);
            c.em.push_str("prototype");
            c.em.op(OP_GET_MEMBER);
        }
        c.em.push_str(&m.name);
        let body_bytes = c.compile_nested_body(&m.params, &m.body, m.is_static);
        c.em.define_function("", &m.params, &body_bytes);
        c.em.op(OP_SET_MEMBER);
    }

    // Static fields on `<Class>.<field>`.
    for f in &class.fields {
        if f.is_static
            && let Some(init) = &f.init
        {
            c.push_global_path(&class.name);
            c.em.push_str(&f.name);
            c.expr(init);
            c.em.op(OP_SET_MEMBER);
        }
    }

    c.em.finish()
}

impl Compiler {
    fn push_global_path(&mut self, dotted: &str) {
        self.em.push_str("_global");
        self.em.op(OP_GET_VARIABLE);
        for part in dotted.split('.') {
            self.em.push_str(part);
            self.em.op(OP_GET_MEMBER);
        }
    }

    fn compile_nested_body(&mut self, params: &[String], stmts: &[Stmt], is_static_method: bool) -> Vec<u8> {
        let mut locals: HashSet<String> = params.iter().cloned().collect();
        collect_local_vars(stmts, &mut locals);
        let class_scope = self.class_scope.as_ref().map(|cs| ClassScope {
            name: cs.name.clone(),
            instance_members: cs.instance_members.clone(),
            static_members: cs.static_members.clone(),
            is_static_method,
        });
        let mut child = Compiler { em: Emitter::new(), loops: Vec::new(), class_scope, locals };
        child.em.share_pool_from(&self.em);
        for s in stmts {
            child.stmt(s);
        }
        let bytes = child.em.take_buf();
        self.em.merge_pool_from(child.em);
        bytes
    }

    /// Resolve a bare identifier in an AS2 class method to `this.<name>` or `_global.<Class>.<name>`
    /// when it refers to a class member not shadowed by a local variable or parameter.
    fn resolve_class_ident(&self, name: &str) -> Option<Expr> {
        if self.locals.contains(name) {
            return None;
        }
        let cs = self.class_scope.as_ref()?;
        if !cs.is_static_method && cs.instance_members.contains(name) {
            return Some(Expr::Member { object: Box::new(Expr::This), prop: name.to_string() });
        }
        if cs.static_members.contains(name) {
            let mut base = Expr::Ident("_global".to_string());
            for part in cs.name.split('.') {
                base = Expr::Member { object: Box::new(base), prop: part.to_string() };
            }
            return Some(Expr::Member { object: Box::new(base), prop: name.to_string() });
        }
        None
    }

    fn stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::Empty => {}
            Stmt::Block(list) => {
                for st in list {
                    self.stmt(st);
                }
            }
            Stmt::Expr(e) => {
                if !self.try_timeline_stmt(e) {
                    self.expr(e);
                    self.em.op(OP_POP);
                }
            }
            Stmt::Var(decls) => {
                for (name, init) in decls {
                    self.em.push_str(name);
                    if let Some(val) = init {
                        self.expr(val);
                        self.em.op(OP_DEFINE_LOCAL);
                    } else {
                        self.em.op(OP_DEFINE_LOCAL2);
                    }
                }
            }
            Stmt::If { cond, then_branch, else_branch } => {
                self.expr(cond);
                self.em.op(OP_NOT);
                let skip_then = self.em.emit_if();
                self.stmt(then_branch);
                if let Some(eb) = else_branch {
                    let skip_else = self.em.emit_jump();
                    self.em.patch_branch(skip_then);
                    self.stmt(eb);
                    self.em.patch_branch(skip_else);
                } else {
                    self.em.patch_branch(skip_then);
                }
            }
            Stmt::While { cond, body } => {
                let start = self.em.pos();
                self.expr(cond);
                self.em.op(OP_NOT);
                let exit = self.em.emit_if();
                self.loops.push(LoopCtx { breaks: Vec::new(), continues: Vec::new() });
                self.stmt(body);
                let ctx = self.loops.pop().unwrap_or(LoopCtx { breaks: Vec::new(), continues: Vec::new() });
                for cp in ctx.continues {
                    self.em.patch_branch_to(cp, start);
                }
                self.em.emit_jump_to(start);
                self.em.patch_branch(exit);
                for bp in ctx.breaks {
                    self.em.patch_branch(bp);
                }
            }
            Stmt::DoWhile { body, cond } => {
                let start = self.em.pos();
                self.loops.push(LoopCtx { breaks: Vec::new(), continues: Vec::new() });
                self.stmt(body);
                let ctx = self.loops.pop().unwrap_or(LoopCtx { breaks: Vec::new(), continues: Vec::new() });
                let cond_pos = self.em.pos();
                for cp in ctx.continues {
                    self.em.patch_branch_to(cp, cond_pos);
                }
                self.expr(cond);
                let back = self.em.emit_if();
                self.em.patch_branch_to(back, start);
                for bp in ctx.breaks {
                    self.em.patch_branch(bp);
                }
            }
            Stmt::For { init, cond, update, body } => {
                if let Some(init) = init {
                    self.stmt(init);
                }
                let start = self.em.pos();
                let exit = cond.as_ref().map(|c| {
                    self.expr(c);
                    self.em.op(OP_NOT);
                    self.em.emit_if()
                });
                self.loops.push(LoopCtx { breaks: Vec::new(), continues: Vec::new() });
                self.stmt(body);
                let ctx = self.loops.pop().unwrap_or(LoopCtx { breaks: Vec::new(), continues: Vec::new() });
                let upd_pos = self.em.pos();
                for cp in ctx.continues {
                    self.em.patch_branch_to(cp, upd_pos);
                }
                if let Some(u) = update {
                    self.expr(u);
                    self.em.op(OP_POP);
                }
                self.em.emit_jump_to(start);
                if let Some(exit) = exit {
                    self.em.patch_branch(exit);
                }
                for bp in ctx.breaks {
                    self.em.patch_branch(bp);
                }
            }
            Stmt::ForIn { var_name, is_local, object, body } => {
                self.expr(object);
                self.em.op(OP_ENUMERATE2);
                let loop_start = self.em.pos();
                self.em.op(OP_PUSH_DUPLICATE);
                self.em.push_null();
                self.em.op(OP_EQUALS2);
                let exit = self.em.emit_if();
                // Stack has key; assign to `var_name`.
                self.em.push_str(var_name);
                self.em.op(OP_STACK_SWAP);
                if *is_local {
                    self.em.op(OP_DEFINE_LOCAL);
                } else {
                    self.em.op(OP_SET_VARIABLE);
                }
                self.loops.push(LoopCtx { breaks: Vec::new(), continues: Vec::new() });
                self.stmt(body);
                let ctx = self.loops.pop().unwrap_or(LoopCtx { breaks: Vec::new(), continues: Vec::new() });
                for cp in ctx.continues {
                    self.em.patch_branch_to(cp, loop_start);
                }
                self.em.emit_jump_to(loop_start);
                self.em.patch_branch(exit);
                self.em.op(OP_POP); // pop null sentinel
                for bp in ctx.breaks {
                    self.em.patch_branch(bp);
                }
            }
            Stmt::Switch { expr, cases } => {
                self.expr(expr);
                self.loops.push(LoopCtx { breaks: Vec::new(), continues: Vec::new() });
                let mut body_patches = Vec::with_capacity(cases.len());
                let mut default_idx = None;
                for (i, (label, _)) in cases.iter().enumerate() {
                    if let Some(lbl) = label {
                        self.em.op(OP_PUSH_DUPLICATE);
                        self.expr(lbl);
                        self.em.op(OP_EQUALS2);
                        body_patches.push((i, self.em.emit_if()));
                    } else {
                        default_idx = Some(i);
                    }
                }
                let default_or_end = self.em.emit_jump();
                let mut case_positions = vec![0usize; cases.len()];
                for (i, (_, stmts)) in cases.iter().enumerate() {
                    case_positions[i] = self.em.pos();
                    for st in stmts {
                        self.stmt(st);
                    }
                }
                let end = self.em.pos();
                for (i, patch) in body_patches {
                    self.em.patch_branch_to(patch, case_positions[i]);
                }
                if let Some(di) = default_idx {
                    self.em.patch_branch_to(default_or_end, case_positions[di]);
                } else {
                    self.em.patch_branch_to(default_or_end, end);
                }
                let ctx = self.loops.pop().unwrap_or(LoopCtx { breaks: Vec::new(), continues: Vec::new() });
                for bp in ctx.breaks {
                    self.em.patch_branch(bp);
                }
                self.em.op(OP_POP); // pop switched value
            }
            Stmt::Return(val) => {
                if let Some(v) = val {
                    self.expr(v);
                } else {
                    self.em.push_undefined();
                }
                self.em.op(OP_RETURN);
            }
            Stmt::Break => {
                let p = self.em.emit_jump();
                if let Some(ctx) = self.loops.last_mut() {
                    ctx.breaks.push(p);
                }
            }
            Stmt::Continue => {
                let p = self.em.emit_jump();
                if let Some(ctx) = self.loops.last_mut() {
                    ctx.continues.push(p);
                }
            }
            Stmt::Function { name, params, body } => {
                let body_bytes = self.compile_nested_body(params, body, false);
                self.em.define_function(name, params, &body_bytes);
            }
            Stmt::Throw(e) => {
                self.expr(e);
                self.em.op(OP_THROW);
            }
        }
    }

    /// Lower built-in AVM1 statement shortcuts (`stop()`, `play()`, `nextFrame()`, `prevFrame()`,
    /// `gotoAndPlay(...)`, `gotoAndStop(...)`, `trace(...)`).
    fn try_timeline_stmt(&mut self, e: &Expr) -> bool {
        let Expr::Call { callee, args } = e else { return false };
        let Expr::Ident(name) = callee.as_ref() else { return false };
        match (name.as_str(), args.as_slice()) {
            ("stop", []) => {
                self.em.op(OP_STOP);
                true
            }
            ("stopAllSounds", []) => {
                self.em.op(OP_STOP_SOUNDS);
                true
            }
            ("toggleHighQuality", []) => {
                self.em.op(OP_TOGGLE_QUALITY);
                true
            }
            ("stopDrag", []) => {
                self.em.op(OP_END_DRAG);
                true
            }
            ("removeMovieClip", [target]) => {
                self.expr(target);
                self.em.op(OP_REMOVE_SPRITE);
                true
            }
            ("duplicateMovieClip", [target, new_name, depth]) => {
                self.expr(target);
                self.expr(new_name);
                self.expr(depth);
                self.em.push_i32(16384);
                self.em.op(OP_ADD2);
                self.em.op(OP_CLONE_SPRITE);
                true
            }
            ("startDrag", [target]) => {
                self.em.push_i32(0); // constrain = false
                self.em.push_i32(0); // lockcenter = false
                self.expr(target);
                self.em.op(OP_START_DRAG);
                true
            }
            ("startDrag", [target, lock]) => {
                self.em.push_i32(0); // constrain = false
                self.expr(lock);
                self.expr(target);
                self.em.op(OP_START_DRAG);
                true
            }
            ("startDrag", [target, lock, left, top, right, bottom]) => {
                self.expr(left);
                self.expr(top);
                self.expr(right);
                self.expr(bottom);
                self.em.push_i32(1); // constrain = true
                self.expr(lock);
                self.expr(target);
                self.em.op(OP_START_DRAG);
                true
            }
            ("getURL", [url]) => {
                self.expr(url);
                self.em.push_str("");
                self.em.action(OP_GET_URL2, &[0]);
                true
            }
            ("getURL", [url, target]) => {
                self.expr(url);
                self.expr(target);
                self.em.action(OP_GET_URL2, &[0]);
                true
            }
            ("getURL", [url, target, method]) => {
                self.expr(url);
                self.expr(target);
                let flags = match method {
                    Expr::Str(s) if s.eq_ignore_ascii_case("GET") => 1u8,
                    Expr::Str(s) if s.eq_ignore_ascii_case("POST") => 2u8,
                    _ => 0u8,
                };
                self.em.action(OP_GET_URL2, &[flags]);
                true
            }
            ("play", []) => {
                self.em.op(OP_PLAY);
                true
            }
            ("nextFrame", []) => {
                self.em.op(OP_NEXT_FRAME);
                true
            }
            ("prevFrame", []) => {
                self.em.op(OP_PREV_FRAME);
                true
            }
            ("trace", [arg]) => {
                self.expr(arg);
                self.em.op(OP_TRACE);
                true
            }
            ("gotoAndPlay", [arg]) => {
                self.emit_goto(arg, true);
                true
            }
            ("gotoAndStop", [arg]) => {
                self.emit_goto(arg, false);
                true
            }
            _ => false,
        }
    }

    fn emit_goto(&mut self, arg: &Expr, play: bool) {
        match arg {
            Expr::Number(n) if *n >= 1.0 && n.fract() == 0.0 && *n <= f64::from(u16::MAX) => {
                self.em.goto_frame((*n as u16).saturating_sub(1));
                if play {
                    self.em.op(OP_PLAY);
                }
            }
            Expr::Str(label) => {
                self.em.goto_label(label);
                if play {
                    self.em.op(OP_PLAY);
                }
            }
            other => {
                self.expr(other);
                self.em.goto_frame2(play);
            }
        }
    }

    fn expr(&mut self, e: &Expr) {
        match e {
            Expr::Number(n) => self.em.push_number(*n),
            Expr::Str(s) => self.em.push_str(s),
            Expr::Bool(b) => self.em.push_bool(*b),
            Expr::Null => self.em.push_null(),
            Expr::Undefined => self.em.push_undefined(),
            Expr::This => {
                self.em.push_str("this");
                self.em.op(OP_GET_VARIABLE);
            }
            Expr::Ident(name) => {
                if let Some(member) = self.resolve_class_ident(name) {
                    self.expr(&member);
                } else {
                    self.em.push_str(name);
                    self.em.op(OP_GET_VARIABLE);
                }
            }
            Expr::Unary { op, expr } => match op {
                UnaryOp::Neg => {
                    self.em.push_i32(0);
                    self.expr(expr);
                    self.em.op(OP_SUBTRACT);
                }
                UnaryOp::Pos => {
                    self.expr(expr);
                    self.em.op(OP_TO_NUMBER);
                }
                UnaryOp::Not => {
                    self.expr(expr);
                    self.em.op(OP_NOT);
                }
                UnaryOp::BitNot => {
                    self.expr(expr);
                    self.em.push_i32(-1);
                    self.em.op(OP_BIT_XOR);
                }
                UnaryOp::TypeOf => {
                    self.expr(expr);
                    self.em.op(OP_TYPEOF);
                }
                UnaryOp::Delete => match expr.as_ref() {
                    Expr::Ident(name) => {
                        self.em.push_str(name);
                        self.em.op(OP_DELETE2);
                    }
                    Expr::Member { object, prop } => {
                        self.expr(object);
                        self.em.push_str(prop);
                        self.em.op(OP_DELETE);
                    }
                    Expr::Index { object, index } => {
                        self.expr(object);
                        self.expr(index);
                        self.em.op(OP_DELETE);
                    }
                    other => {
                        self.expr(other);
                        self.em.op(OP_POP);
                        self.em.push_bool(true);
                    }
                },
            },
            Expr::Update { op, prefix, target } => {
                let inc = matches!(op, UpdateOp::Inc);
                if *prefix {
                    self.assign_compound(target, if inc { AssignOp::Add } else { AssignOp::Sub }, &Expr::Number(1.0));
                } else {
                    // Postfix: keep old value on stack, then update.
                    self.expr(target);
                    self.assign_compound(target, if inc { AssignOp::Add } else { AssignOp::Sub }, &Expr::Number(1.0));
                    self.em.op(OP_POP);
                }
            }
            Expr::Binary { op, left, right } => match op {
                BinOp::And => {
                    self.expr(left);
                    self.em.op(OP_PUSH_DUPLICATE);
                    self.em.op(OP_NOT);
                    let short = self.em.emit_if();
                    self.em.op(OP_POP);
                    self.expr(right);
                    self.em.patch_branch(short);
                }
                BinOp::Or => {
                    self.expr(left);
                    self.em.op(OP_PUSH_DUPLICATE);
                    let short = self.em.emit_if();
                    self.em.op(OP_POP);
                    self.expr(right);
                    self.em.patch_branch(short);
                }
                _ => {
                    self.expr(left);
                    self.expr(right);
                    match op {
                        BinOp::Add => self.em.op(OP_ADD2),
                        BinOp::Sub => self.em.op(OP_SUBTRACT),
                        BinOp::Mul => self.em.op(OP_MULTIPLY),
                        BinOp::Div => self.em.op(OP_DIVIDE),
                        BinOp::Mod => self.em.op(OP_MODULO),
                        BinOp::Lt => self.em.op(OP_LESS2),
                        BinOp::Gt => self.em.op(OP_GREATER),
                        BinOp::Le => {
                            self.em.op(OP_GREATER);
                            self.em.op(OP_NOT);
                        }
                        BinOp::Ge => {
                            self.em.op(OP_LESS2);
                            self.em.op(OP_NOT);
                        }
                        BinOp::Eq => self.em.op(OP_EQUALS2),
                        BinOp::Ne => {
                            self.em.op(OP_EQUALS2);
                            self.em.op(OP_NOT);
                        }
                        BinOp::StrictEq => self.em.op(OP_STRICT_EQUALS),
                        BinOp::StrictNe => {
                            self.em.op(OP_STRICT_EQUALS);
                            self.em.op(OP_NOT);
                        }
                        BinOp::BitAnd => self.em.op(OP_BIT_AND),
                        BinOp::BitOr => self.em.op(OP_BIT_OR),
                        BinOp::BitXor => self.em.op(OP_BIT_XOR),
                        BinOp::Shl => self.em.op(OP_BIT_LSHIFT),
                        BinOp::Shr => self.em.op(OP_BIT_RSHIFT),
                        BinOp::Ushr => self.em.op(OP_BIT_URSHIFT),
                        BinOp::InstanceOf => self.em.op(OP_INSTANCE_OF),
                        BinOp::And | BinOp::Or => unreachable!(),
                    }
                }
            },
            Expr::Assign { op, target, value } => {
                if *op == AssignOp::Set {
                    self.assign_set(target, value);
                } else {
                    self.assign_compound(target, *op, value);
                }
            }
            Expr::Ternary { cond, then_expr, else_expr } => {
                self.expr(cond);
                self.em.op(OP_NOT);
                let to_else = self.em.emit_if();
                self.expr(then_expr);
                let to_end = self.em.emit_jump();
                self.em.patch_branch(to_else);
                self.expr(else_expr);
                self.em.patch_branch(to_end);
            }
            Expr::Call { callee, args } => {
                // Expression-position AVM1 built-in opcodes (SWF v19 §4).
                if let Expr::Ident(name) = callee.as_ref()
                    && self.resolve_class_ident(name).is_none()
                {
                    match (name.as_str(), args.as_slice()) {
                        ("getTimer", []) => {
                            self.em.op(OP_GET_TIME);
                            return;
                        }
                        ("random", [arg]) => {
                            self.expr(arg);
                            self.em.op(OP_RANDOM_NUMBER);
                            return;
                        }
                        ("int", [arg]) => {
                            self.expr(arg);
                            self.em.op(OP_TO_INTEGER);
                            return;
                        }
                        ("ord", [arg]) => {
                            self.expr(arg);
                            self.em.op(OP_CHAR_TO_ASCII);
                            return;
                        }
                        ("chr", [arg]) => {
                            self.expr(arg);
                            self.em.op(OP_ASCII_TO_CHAR);
                            return;
                        }
                        _ => {}
                    }
                }
                // Push args in reverse order (last arg first), then arg count.
                for a in args.iter().rev() {
                    self.expr(a);
                }
                self.em.push_i32(args.len() as i32);
                let resolved;
                let callee_ref = match callee.as_ref() {
                    Expr::Ident(name) => {
                        if let Some(m) = self.resolve_class_ident(name) {
                            resolved = m;
                            &resolved
                        } else {
                            callee.as_ref()
                        }
                    }
                    other => other,
                };
                match callee_ref {
                    Expr::Ident(name) => {
                        self.em.push_str(name);
                        self.em.op(OP_CALL_FUNCTION);
                    }
                    Expr::Member { object, prop } => {
                        self.expr(object);
                        self.em.push_str(prop);
                        self.em.op(OP_CALL_METHOD);
                    }
                    Expr::Index { object, index } => {
                        self.expr(object);
                        self.expr(index);
                        self.em.op(OP_CALL_METHOD);
                    }
                    other => {
                        self.expr(other);
                        self.em.push_undefined();
                        self.em.op(OP_CALL_METHOD);
                    }
                }
            }
            Expr::New { callee, args } => {
                for a in args.iter().rev() {
                    self.expr(a);
                }
                self.em.push_i32(args.len() as i32);
                match callee.as_ref() {
                    Expr::Ident(name) => {
                        self.em.push_str(name);
                        self.em.op(OP_NEW_OBJECT);
                    }
                    Expr::Member { object, prop } => {
                        self.expr(object);
                        self.em.push_str(prop);
                        self.em.op(OP_NEW_METHOD);
                    }
                    other => {
                        self.expr(other);
                        self.em.push_undefined();
                        self.em.op(OP_NEW_METHOD);
                    }
                }
            }
            Expr::Member { object, prop } => {
                self.expr(object);
                self.em.push_str(prop);
                self.em.op(OP_GET_MEMBER);
            }
            Expr::Index { object, index } => {
                self.expr(object);
                self.expr(index);
                self.em.op(OP_GET_MEMBER);
            }
            Expr::ArrayLit(items) => {
                for it in items.iter().rev() {
                    self.expr(it);
                }
                self.em.push_i32(items.len() as i32);
                self.em.op(OP_INIT_ARRAY);
            }
            Expr::ObjectLit(pairs) => {
                for (k, v) in pairs {
                    self.em.push_str(k);
                    self.expr(v);
                }
                self.em.push_i32(pairs.len() as i32);
                self.em.op(OP_INIT_OBJECT);
            }
            Expr::FunctionLit { params, body } => {
                let body_bytes = self.compile_nested_body(params, body, false);
                self.em.define_function("", params, &body_bytes);
            }
            Expr::Seq(items) => {
                if let Some((last, head)) = items.split_last() {
                    for e in head {
                        self.expr(e);
                        self.em.op(OP_POP);
                    }
                    self.expr(last);
                } else {
                    self.em.push_undefined();
                }
            }
        }
    }

    fn assign_set(&mut self, target: &Expr, value: &Expr) {
        if let Expr::Ident(name) = target
            && let Some(member) = self.resolve_class_ident(name)
        {
            return self.assign_set(&member, value);
        }
        match target {
            Expr::Ident(name) => {
                self.expr(value);
                self.em.op(OP_PUSH_DUPLICATE);
                self.em.push_str(name);
                self.em.op(OP_STACK_SWAP);
                self.em.op(OP_SET_VARIABLE);
            }
            Expr::Member { object, prop } => {
                self.expr(value);
                self.em.op(OP_PUSH_DUPLICATE);
                self.expr(object);
                self.em.op(OP_STACK_SWAP);
                self.em.push_str(prop);
                self.em.op(OP_STACK_SWAP);
                self.em.op(OP_SET_MEMBER);
            }
            Expr::Index { object, index } => {
                self.expr(value);
                self.em.op(OP_PUSH_DUPLICATE);
                self.expr(object);
                self.em.op(OP_STACK_SWAP);
                self.expr(index);
                self.em.op(OP_STACK_SWAP);
                self.em.op(OP_SET_MEMBER);
            }
            _ => {
                self.expr(value);
            }
        }
    }

    fn assign_compound(&mut self, target: &Expr, op: AssignOp, rhs: &Expr) {
        let bin = match op {
            AssignOp::Set => return self.assign_set(target, rhs),
            AssignOp::Add => BinOp::Add,
            AssignOp::Sub => BinOp::Sub,
            AssignOp::Mul => BinOp::Mul,
            AssignOp::Div => BinOp::Div,
            AssignOp::Mod => BinOp::Mod,
            AssignOp::BitAnd => BinOp::BitAnd,
            AssignOp::BitOr => BinOp::BitOr,
            AssignOp::BitXor => BinOp::BitXor,
            AssignOp::Shl => BinOp::Shl,
            AssignOp::Shr => BinOp::Shr,
            AssignOp::Ushr => BinOp::Ushr,
        };
        let combined = Expr::Binary { op: bin, left: Box::new(target.clone()), right: Box::new(rhs.clone()) };
        self.assign_set(target, &combined);
    }
}

fn collect_local_vars(stmts: &[Stmt], out: &mut HashSet<String>) {
    for s in stmts {
        match s {
            Stmt::Var(decls) => {
                for (name, _) in decls {
                    out.insert(name.clone());
                }
            }
            Stmt::Block(list) => collect_local_vars(list, out),
            Stmt::If { then_branch, else_branch, .. } => {
                collect_local_vars(std::slice::from_ref(then_branch.as_ref()), out);
                if let Some(eb) = else_branch {
                    collect_local_vars(std::slice::from_ref(eb.as_ref()), out);
                }
            }
            Stmt::While { body, .. } | Stmt::DoWhile { body, .. } => {
                collect_local_vars(std::slice::from_ref(body.as_ref()), out);
            }
            Stmt::For { init, body, .. } => {
                if let Some(init) = init {
                    collect_local_vars(std::slice::from_ref(init.as_ref()), out);
                }
                collect_local_vars(std::slice::from_ref(body.as_ref()), out);
            }
            Stmt::ForIn { var_name, is_local, body, .. } => {
                if *is_local {
                    out.insert(var_name.clone());
                }
                collect_local_vars(std::slice::from_ref(body.as_ref()), out);
            }
            Stmt::Switch { cases, .. } => {
                for (_, list) in cases {
                    collect_local_vars(list, out);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use crate::{compile_as2_class, compile_button_handlers, compile_clip_handlers, compile_frame_script, verify};

    #[test]
    fn frame_script_compiles_and_verifies() {
        let bytes = compile_frame_script("var x:Number = 1 + 2; if (x > 2) { stop(); } trace(x);").unwrap();
        assert_eq!(verify(&bytes), Vec::<String>::new());
        assert_eq!(*bytes.last().unwrap(), 0x00);
    }

    #[test]
    fn button_on_release_compiles_with_release_flag() {
        let handlers = compile_button_handlers("on (release) { gotoAndPlay(2); }").unwrap();
        assert_eq!(handlers.len(), 1);
        assert_ne!(handlers[0].cond_flags & (1 << 3), 0, "OverDownToOverUp (release) bit");
        assert_eq!(verify(&handlers[0].actions), Vec::<String>::new());
    }

    #[test]
    fn clip_on_enter_frame_compiles_with_enter_frame_flag() {
        let handlers = compile_clip_handlers("onClipEvent (enterFrame) { _x += 5; }").unwrap();
        assert_eq!(handlers.len(), 1);
        assert_eq!(handlers[0].event_flags, 1 << 1);
        assert_eq!(verify(&handlers[0].actions), Vec::<String>::new());
    }

    #[test]
    fn as2_class_compiles_to_verified_do_init_action() {
        let (name, bytes) = compile_as2_class(
            "class Hero { var hp:Number = 10; function Hero(v:Number) { this.hp = v; } function hit(d:Number):Void { this.hp -= d; } }",
        )
        .unwrap();
        assert_eq!(name, "Hero");
        assert_eq!(verify(&bytes), Vec::<String>::new());
    }

    #[test]
    fn loops_switch_and_functions_compile_and_verify() {
        let src = r#"
            function fib(n:Number):Number {
                if (n <= 1) return n;
                var a = 0, b = 1;
                for (var i = 2; i <= n; i++) {
                    var t = a + b;
                    a = b;
                    b = t;
                }
                return b;
            }
            trace(fib(7));
        "#;
        let bytes = compile_frame_script(src).unwrap();
        assert_eq!(verify(&bytes), Vec::<String>::new());
    }

    #[test]
    fn bom_comma_operator_and_implicit_this_in_as2_class() {
        let src = "\u{feff}class Vec2 { var x:Number; var y:Number; function Vec2(ax:Number, ay:Number) { x = ax; y = ay; for (var i = 0, j = 1; i < 2; i++, j++) { x += j; } } }";
        let (name, bytes) = compile_as2_class(src).unwrap();
        assert_eq!(name, "Vec2");
        assert_eq!(verify(&bytes), Vec::<String>::new());
        // Implicit `x = ax` must use OP_SET_MEMBER (0x4F) on `this`, not OP_SET_VARIABLE (0x1D).
        assert!(bytes.contains(&0x4F), "AS2 class field write must use ActionSetMember");
    }

    #[test]
    fn avm1_builtin_opcodes_emit_dedicated_instructions() {
        let src = r#"
            stopAllSounds();
            var t = getTimer();
            var r = random(10);
            var n = int(3.7);
            getURL("https://example.com", "_blank");
            startDrag(this);
            stopDrag();
            removeMovieClip(this);
        "#;
        let bytes = compile_frame_script(src).unwrap();
        assert_eq!(verify(&bytes), Vec::<String>::new());
        assert!(bytes.contains(&0x09), "OP_STOP_SOUNDS");
        assert!(bytes.contains(&0x34), "OP_GET_TIME");
        assert!(bytes.contains(&0x30), "OP_RANDOM_NUMBER");
        assert!(bytes.contains(&0x18), "OP_TO_INTEGER");
        assert!(bytes.contains(&0x9A), "OP_GET_URL2");
        assert!(bytes.contains(&0x27), "OP_START_DRAG");
        assert!(bytes.contains(&0x28), "OP_END_DRAG");
        assert!(bytes.contains(&0x25), "OP_REMOVE_SPRITE");
    }
}
