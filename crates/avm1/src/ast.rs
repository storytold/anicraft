//! Clean-room AST for ActionScript 1.0 & 2.0.

#[derive(Clone, Debug)]
pub enum Stmt {
    Empty,
    Block(Vec<Stmt>),
    Expr(Expr),
    Var(Vec<(String, Option<Expr>)>),
    If { cond: Expr, then_branch: Box<Stmt>, else_branch: Option<Box<Stmt>> },
    While { cond: Expr, body: Box<Stmt> },
    DoWhile { body: Box<Stmt>, cond: Expr },
    For { init: Option<Box<Stmt>>, cond: Option<Expr>, update: Option<Expr>, body: Box<Stmt> },
    ForIn { var_name: String, is_local: bool, object: Expr, body: Box<Stmt> },
    Switch { expr: Expr, cases: Vec<(Option<Expr>, Vec<Stmt>)> },
    Return(Option<Expr>),
    Break,
    Continue,
    Function { name: String, params: Vec<String>, body: Vec<Stmt> },
    Throw(Expr),
}

#[derive(Clone, Debug)]
pub enum Expr {
    Number(f64),
    Str(String),
    Bool(bool),
    Null,
    Undefined,
    This,
    Ident(String),
    Unary { op: UnaryOp, expr: Box<Expr> },
    Update { op: UpdateOp, prefix: bool, target: Box<Expr> },
    Binary { op: BinOp, left: Box<Expr>, right: Box<Expr> },
    Assign { op: AssignOp, target: Box<Expr>, value: Box<Expr> },
    Ternary { cond: Box<Expr>, then_expr: Box<Expr>, else_expr: Box<Expr> },
    Call { callee: Box<Expr>, args: Vec<Expr> },
    New { callee: Box<Expr>, args: Vec<Expr> },
    Member { object: Box<Expr>, prop: String },
    Index { object: Box<Expr>, index: Box<Expr> },
    ArrayLit(Vec<Expr>),
    ObjectLit(Vec<(String, Expr)>),
    FunctionLit { params: Vec<String>, body: Vec<Stmt> },
    Seq(Vec<Expr>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    Neg,
    Pos,
    Not,
    BitNot,
    TypeOf,
    Delete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateOp {
    Inc,
    Dec,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    StrictEq,
    StrictNe,
    And,
    Or,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    Ushr,
    InstanceOf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssignOp {
    Set,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    Ushr,
}

#[derive(Clone, Debug)]
pub struct ParsedButtonHandler {
    pub cond_flags: u16,
    pub body: Vec<Stmt>,
}

#[derive(Clone, Debug)]
pub struct ParsedClipHandler {
    pub event_flags: u32,
    pub key_code: Option<u8>,
    pub body: Vec<Stmt>,
}

#[derive(Clone, Debug)]
pub struct As2Class {
    pub name: String,
    pub extends: Option<String>,
    pub ctor: Option<(Vec<String>, Vec<Stmt>)>,
    pub methods: Vec<As2Method>,
    pub fields: Vec<As2Field>,
}

#[derive(Clone, Debug)]
pub struct As2Method {
    pub name: String,
    pub is_static: bool,
    pub params: Vec<String>,
    pub body: Vec<Stmt>,
}

#[derive(Clone, Debug)]
pub struct As2Field {
    pub name: String,
    pub is_static: bool,
    pub init: Option<Expr>,
}
