//! Clean-room recursive-descent parser for ActionScript 1.0 & 2.0.

use crate::ast::{
    As2Class, As2Field, As2Method, AssignOp, BinOp, Expr, ParsedButtonHandler, ParsedClipHandler, Stmt, UnaryOp,
    UpdateOp,
};
use crate::lex::{Tok, Token, tokenize};

pub fn parse_program(src: &str) -> Result<Vec<Stmt>, String> {
    let tokens = tokenize(src)?;
    let mut p = Parser::new(tokens);
    let mut stmts = Vec::new();
    while !p.at_eof() {
        stmts.push(p.parse_stmt()?);
    }
    Ok(stmts)
}

pub fn parse_button_handlers(src: &str) -> Result<Vec<ParsedButtonHandler>, String> {
    let tokens = tokenize(src)?;
    let mut p = Parser::new(tokens);
    let mut out = Vec::new();
    while !p.at_eof() {
        if !p.eat_ident("on") {
            return Err(format!("line {}: expected 'on (...)' handler", p.line()));
        }
        p.expect(Tok::LParen)?;
        let mut flags = 0u16;
        loop {
            let ev = p.expect_ident()?;
            match ev.as_str() {
                "press" => flags |= 1 << 2,
                "release" => flags |= 1 << 3,
                "releaseOutside" => flags |= 1 << 4,
                "rollOver" => flags |= 1 << 0,
                "rollOut" => flags |= 1 << 1,
                "dragOver" => flags |= 1 << 7,
                "dragOut" => flags |= 1 << 5,
                "keyPress" => {
                    let key = p.expect_str()?;
                    let code = key_press_code(&key);
                    flags |= u16::from(code) << 9;
                }
                other => return Err(format!("line {}: unknown button event '{other}'", p.line())),
            }
            if !p.eat(Tok::Comma) {
                break;
            }
        }
        p.expect(Tok::RParen)?;
        let body = p.parse_block_stmts()?;
        out.push(ParsedButtonHandler { cond_flags: flags, body });
    }
    Ok(out)
}

pub fn parse_clip_handlers(src: &str) -> Result<Vec<ParsedClipHandler>, String> {
    let tokens = tokenize(src)?;
    let mut p = Parser::new(tokens);
    let mut out = Vec::new();
    while !p.at_eof() {
        if p.eat_ident("onClipEvent") {
            p.expect(Tok::LParen)?;
            let mut flags = 0u32;
            loop {
                let ev = p.expect_ident()?;
                match ev.as_str() {
                    "load" => flags |= 1 << 0,
                    "enterFrame" => flags |= 1 << 1,
                    "unload" => flags |= 1 << 2,
                    "mouseMove" => flags |= 1 << 3,
                    "mouseDown" => flags |= 1 << 4,
                    "mouseUp" => flags |= 1 << 5,
                    "keyDown" => flags |= 1 << 6,
                    "keyUp" => flags |= 1 << 7,
                    "data" => flags |= 1 << 8,
                    "initialize" => flags |= 1 << 9,
                    "press" => flags |= 1 << 10,
                    "release" => flags |= 1 << 11,
                    "releaseOutside" => flags |= 1 << 12,
                    "rollOver" => flags |= 1 << 13,
                    "rollOut" => flags |= 1 << 14,
                    "dragOver" => flags |= 1 << 15,
                    "dragOut" => flags |= 1 << 16,
                    "construct" => flags |= 1 << 18,
                    other => return Err(format!("line {}: unknown clip event '{other}'", p.line())),
                }
                if !p.eat(Tok::Comma) {
                    break;
                }
            }
            p.expect(Tok::RParen)?;
            let body = p.parse_block_stmts()?;
            out.push(ParsedClipHandler { event_flags: flags, key_code: None, body });
        } else if p.eat_ident("on") {
            p.expect(Tok::LParen)?;
            let mut flags = 0u32;
            let mut key_code = None;
            loop {
                let ev = p.expect_ident()?;
                match ev.as_str() {
                    "press" => flags |= 1 << 10,
                    "release" => flags |= 1 << 11,
                    "releaseOutside" => flags |= 1 << 12,
                    "rollOver" => flags |= 1 << 13,
                    "rollOut" => flags |= 1 << 14,
                    "dragOver" => flags |= 1 << 15,
                    "dragOut" => flags |= 1 << 16,
                    "keyPress" => {
                        let key = p.expect_str()?;
                        flags |= 1 << 17;
                        key_code = Some(key_press_code(&key));
                    }
                    other => return Err(format!("line {}: unknown clip on() event '{other}'", p.line())),
                }
                if !p.eat(Tok::Comma) {
                    break;
                }
            }
            p.expect(Tok::RParen)?;
            let body = p.parse_block_stmts()?;
            out.push(ParsedClipHandler { event_flags: flags, key_code, body });
        } else {
            return Err(format!("line {}: expected 'onClipEvent' or 'on'", p.line()));
        }
    }
    Ok(out)
}

pub fn parse_as2_class(src: &str) -> Result<As2Class, String> {
    let tokens = tokenize(src)?;
    let mut p = Parser::new(tokens);
    while p.eat_ident("import") {
        // Skip dotted import path (`import a.b.C;` or `import a.b.*;`)
        while !p.at_eof() && !p.eat(Tok::Semi) {
            if matches!(p.peek(), Tok::Ident(s) if s == "class" || s == "dynamic" || s == "intrinsic" || s == "import") {
                break;
            }
            p.bump();
        }
    }
    while p.eat_ident("dynamic") || p.eat_ident("intrinsic") || p.eat_ident("public") {}
    if !p.eat_ident("class") {
        return Err(format!("line {}: expected 'class' declaration", p.line()));
    }
    let name = p.parse_dotted_name()?;
    let short_name = name.rsplit('.').next().unwrap_or(&name).to_string();
    let extends = if p.eat_ident("extends") { Some(p.parse_dotted_name()?) } else { None };
    if p.eat_ident("implements") {
        loop {
            p.parse_dotted_name()?;
            if !p.eat(Tok::Comma) {
                break;
            }
        }
    }
    p.expect(Tok::LBrace)?;
    let mut ctor = None;
    let mut methods = Vec::new();
    let mut fields = Vec::new();

    while !p.at_eof() && *p.peek() != Tok::RBrace {
        if p.eat(Tok::Semi) {
            continue;
        }
        let mut is_static = false;
        loop {
            if p.eat_ident("static") {
                is_static = true;
            } else if p.eat_ident("public") || p.eat_ident("private") {
                // visibility erased in AVM1
            } else {
                break;
            }
        }
        if p.eat_ident("function") {
            let _getter_setter = p.eat_ident("get") || p.eat_ident("set");
            let fname = p.expect_ident()?;
            let params = p.parse_param_list()?;
            p.skip_type_annotation();
            let body = p.parse_block_stmts()?;
            if fname == short_name {
                ctor = Some((params, body));
            } else {
                methods.push(As2Method { name: fname, is_static, params, body });
            }
        } else if p.eat_ident("var") {
            loop {
                let vname = p.expect_ident()?;
                p.skip_type_annotation();
                let init = if p.eat(Tok::Eq) { Some(p.parse_expr()?) } else { None };
                fields.push(As2Field { name: vname, is_static, init });
                if !p.eat(Tok::Comma) {
                    break;
                }
            }
            p.eat(Tok::Semi);
        } else {
            return Err(format!("line {}: unexpected token in class body: {:?}", p.line(), p.peek()));
        }
    }
    p.expect(Tok::RBrace)?;
    Ok(As2Class { name, extends, ctor, methods, fields })
}

fn key_press_code(key: &str) -> u8 {
    match key {
        "<Left>" => 1,
        "<Right>" => 2,
        "<Home>" => 3,
        "<End>" => 4,
        "<Insert>" => 5,
        "<Delete>" => 6,
        "<Backspace>" => 8,
        "<Enter>" => 13,
        "<Up>" => 14,
        "<Down>" => 15,
        "<PageUp>" => 16,
        "<PageDown>" => 17,
        "<Tab>" => 18,
        "<Escape>" => 19,
        "<Space>" => 32,
        s => s.bytes().next().unwrap_or(0) & 0x7f,
    }
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn new(tokens: Vec<Token>) -> Self {
        Parser { tokens, pos: 0 }
    }

    fn peek(&self) -> &Tok {
        self.tokens.get(self.pos).map_or(&Tok::Eof, |t| &t.kind)
    }

    fn line(&self) -> usize {
        self.tokens.get(self.pos).map_or(0, |t| t.line)
    }

    fn at_eof(&self) -> bool {
        *self.peek() == Tok::Eof
    }

    fn bump(&mut self) -> Tok {
        let tok = self.peek().clone();
        if self.pos < self.tokens.len() {
            self.pos += 1;
        }
        tok
    }

    fn eat(&mut self, expected: Tok) -> bool {
        if *self.peek() == expected {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn eat_ident(&mut self, name: &str) -> bool {
        if matches!(self.peek(), Tok::Ident(s) if s == name) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, expected: Tok) -> Result<(), String> {
        if self.eat(expected.clone()) {
            Ok(())
        } else {
            Err(format!("line {}: expected {:?}, got {:?}", self.line(), expected, self.peek()))
        }
    }

    fn expect_ident(&mut self) -> Result<String, String> {
        match self.bump() {
            Tok::Ident(s) => Ok(s),
            other => Err(format!("line {}: expected identifier, got {other:?}", self.line())),
        }
    }

    fn expect_str(&mut self) -> Result<String, String> {
        match self.bump() {
            Tok::Str(s) => Ok(s),
            other => Err(format!("line {}: expected string, got {other:?}", self.line())),
        }
    }

    fn parse_dotted_name(&mut self) -> Result<String, String> {
        let mut s = self.expect_ident()?;
        while self.eat(Tok::Dot) {
            s.push('.');
            s.push_str(&self.expect_ident()?);
        }
        Ok(s)
    }

    fn skip_type_annotation(&mut self) {
        if self.eat(Tok::Colon) {
            let _ = self.parse_dotted_name();
        }
    }

    fn parse_param_list(&mut self) -> Result<Vec<String>, String> {
        self.expect(Tok::LParen)?;
        let mut params = Vec::new();
        if *self.peek() != Tok::RParen {
            loop {
                let name = self.expect_ident()?;
                self.skip_type_annotation();
                params.push(name);
                if !self.eat(Tok::Comma) {
                    break;
                }
            }
        }
        self.expect(Tok::RParen)?;
        Ok(params)
    }

    fn parse_block_stmts(&mut self) -> Result<Vec<Stmt>, String> {
        self.expect(Tok::LBrace)?;
        let mut stmts = Vec::new();
        while !self.at_eof() && *self.peek() != Tok::RBrace {
            stmts.push(self.parse_stmt()?);
        }
        self.expect(Tok::RBrace)?;
        Ok(stmts)
    }

    fn parse_stmt(&mut self) -> Result<Stmt, String> {
        if self.eat(Tok::Semi) {
            return Ok(Stmt::Empty);
        }
        if *self.peek() == Tok::LBrace {
            return Ok(Stmt::Block(self.parse_block_stmts()?));
        }
        if self.eat_ident("import") {
            while !self.at_eof() && !self.eat(Tok::Semi) {
                self.bump();
            }
            return Ok(Stmt::Empty);
        }
        if self.eat_ident("var") {
            let decls = self.parse_var_decls()?;
            self.eat(Tok::Semi);
            return Ok(Stmt::Var(decls));
        }
        if self.eat_ident("if") {
            self.expect(Tok::LParen)?;
            let cond = self.parse_expr()?;
            self.expect(Tok::RParen)?;
            let then_branch = Box::new(self.parse_stmt()?);
            let else_branch = if self.eat_ident("else") { Some(Box::new(self.parse_stmt()?)) } else { None };
            return Ok(Stmt::If { cond, then_branch, else_branch });
        }
        if self.eat_ident("while") {
            self.expect(Tok::LParen)?;
            let cond = self.parse_expr()?;
            self.expect(Tok::RParen)?;
            let body = Box::new(self.parse_stmt()?);
            return Ok(Stmt::While { cond, body });
        }
        if self.eat_ident("do") {
            let body = Box::new(self.parse_stmt()?);
            if !self.eat_ident("while") {
                return Err(format!("line {}: expected 'while' after 'do' body", self.line()));
            }
            self.expect(Tok::LParen)?;
            let cond = self.parse_expr()?;
            self.expect(Tok::RParen)?;
            self.eat(Tok::Semi);
            return Ok(Stmt::DoWhile { body, cond });
        }
        if self.eat_ident("for") {
            return self.parse_for();
        }
        if self.eat_ident("switch") {
            return self.parse_switch();
        }
        if self.eat_ident("return") {
            let val = if *self.peek() == Tok::Semi || *self.peek() == Tok::RBrace || self.at_eof() {
                None
            } else {
                Some(self.parse_expr()?)
            };
            self.eat(Tok::Semi);
            return Ok(Stmt::Return(val));
        }
        if self.eat_ident("break") {
            self.eat(Tok::Semi);
            return Ok(Stmt::Break);
        }
        if self.eat_ident("continue") {
            self.eat(Tok::Semi);
            return Ok(Stmt::Continue);
        }
        if self.eat_ident("throw") {
            let e = self.parse_expr()?;
            self.eat(Tok::Semi);
            return Ok(Stmt::Throw(e));
        }
        if self.eat_ident("function") {
            let name = self.expect_ident()?;
            let params = self.parse_param_list()?;
            self.skip_type_annotation();
            let body = self.parse_block_stmts()?;
            return Ok(Stmt::Function { name, params, body });
        }
        let expr = self.parse_expr()?;
        self.eat(Tok::Semi);
        Ok(Stmt::Expr(expr))
    }

    fn parse_var_decls(&mut self) -> Result<Vec<(String, Option<Expr>)>, String> {
        let mut decls = Vec::new();
        loop {
            let name = self.expect_ident()?;
            self.skip_type_annotation();
            let init = if self.eat(Tok::Eq) { Some(self.parse_assign()?) } else { None };
            decls.push((name, init));
            if !self.eat(Tok::Comma) {
                break;
            }
        }
        Ok(decls)
    }

    fn parse_for(&mut self) -> Result<Stmt, String> {
        self.expect(Tok::LParen)?;
        // Check `for (var k in obj)` or `for (k in obj)`.
        let saved = self.pos;
        let is_local = self.eat_ident("var");
        if let Tok::Ident(var_name) = self.peek().clone() {
            self.pos += 1;
            self.skip_type_annotation();
            if self.eat_ident("in") {
                let object = self.parse_expr()?;
                self.expect(Tok::RParen)?;
                let body = Box::new(self.parse_stmt()?);
                return Ok(Stmt::ForIn { var_name, is_local, object, body });
            }
        }
        self.pos = saved;

        let init = if self.eat(Tok::Semi) {
            None
        } else if self.eat_ident("var") {
            let decls = self.parse_var_decls()?;
            self.expect(Tok::Semi)?;
            Some(Box::new(Stmt::Var(decls)))
        } else {
            let e = self.parse_expr()?;
            self.expect(Tok::Semi)?;
            Some(Box::new(Stmt::Expr(e)))
        };
        let cond = if *self.peek() == Tok::Semi { None } else { Some(self.parse_expr()?) };
        self.expect(Tok::Semi)?;
        let update = if *self.peek() == Tok::RParen { None } else { Some(self.parse_expr()?) };
        self.expect(Tok::RParen)?;
        let body = Box::new(self.parse_stmt()?);
        Ok(Stmt::For { init, cond, update, body })
    }

    fn parse_switch(&mut self) -> Result<Stmt, String> {
        self.expect(Tok::LParen)?;
        let expr = self.parse_expr()?;
        self.expect(Tok::RParen)?;
        self.expect(Tok::LBrace)?;
        let mut cases = Vec::new();
        while !self.at_eof() && *self.peek() != Tok::RBrace {
            let label = if self.eat_ident("case") {
                let e = self.parse_expr()?;
                self.expect(Tok::Colon)?;
                Some(e)
            } else if self.eat_ident("default") {
                self.expect(Tok::Colon)?;
                None
            } else {
                return Err(format!("line {}: expected 'case' or 'default' in switch", self.line()));
            };
            let mut stmts = Vec::new();
            while !self.at_eof()
                && *self.peek() != Tok::RBrace
                && !matches!(self.peek(), Tok::Ident(s) if s == "case" || s == "default")
            {
                stmts.push(self.parse_stmt()?);
            }
            cases.push((label, stmts));
        }
        self.expect(Tok::RBrace)?;
        Ok(Stmt::Switch { expr, cases })
    }

    fn parse_expr(&mut self) -> Result<Expr, String> {
        let first = self.parse_assign()?;
        if !self.eat(Tok::Comma) {
            return Ok(first);
        }
        let mut items = vec![first];
        loop {
            items.push(self.parse_assign()?);
            if !self.eat(Tok::Comma) {
                break;
            }
        }
        Ok(Expr::Seq(items))
    }

    fn parse_assign(&mut self) -> Result<Expr, String> {
        let left = self.parse_ternary()?;
        let op = match self.peek() {
            Tok::Eq => Some(AssignOp::Set),
            Tok::PlusEq => Some(AssignOp::Add),
            Tok::MinusEq => Some(AssignOp::Sub),
            Tok::StarEq => Some(AssignOp::Mul),
            Tok::SlashEq => Some(AssignOp::Div),
            Tok::PercentEq => Some(AssignOp::Mod),
            Tok::AmpEq => Some(AssignOp::BitAnd),
            Tok::PipeEq => Some(AssignOp::BitOr),
            Tok::CaretEq => Some(AssignOp::BitXor),
            Tok::ShlEq => Some(AssignOp::Shl),
            Tok::ShrEq => Some(AssignOp::Shr),
            Tok::UshrEq => Some(AssignOp::Ushr),
            _ => None,
        };
        if let Some(op) = op {
            self.bump();
            let value = self.parse_assign()?;
            return Ok(Expr::Assign { op, target: Box::new(left), value: Box::new(value) });
        }
        Ok(left)
    }

    fn parse_ternary(&mut self) -> Result<Expr, String> {
        let cond = self.parse_or()?;
        if self.eat(Tok::Question) {
            let then_expr = self.parse_assign()?;
            self.expect(Tok::Colon)?;
            let else_expr = self.parse_assign()?;
            return Ok(Expr::Ternary { cond: Box::new(cond), then_expr: Box::new(then_expr), else_expr: Box::new(else_expr) });
        }
        Ok(cond)
    }

    fn parse_or(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_and()?;
        while self.eat(Tok::PipePipe) || self.eat_ident("or") {
            let right = self.parse_and()?;
            left = Expr::Binary { op: BinOp::Or, left: Box::new(left), right: Box::new(right) };
        }
        Ok(left)
    }

    fn parse_and(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_bitor()?;
        while self.eat(Tok::AmpAmp) || self.eat_ident("and") {
            let right = self.parse_bitor()?;
            left = Expr::Binary { op: BinOp::And, left: Box::new(left), right: Box::new(right) };
        }
        Ok(left)
    }

    fn parse_bitor(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_bitxor()?;
        while self.eat(Tok::Pipe) {
            let right = self.parse_bitxor()?;
            left = Expr::Binary { op: BinOp::BitOr, left: Box::new(left), right: Box::new(right) };
        }
        Ok(left)
    }

    fn parse_bitxor(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_bitand()?;
        while self.eat(Tok::Caret) {
            let right = self.parse_bitand()?;
            left = Expr::Binary { op: BinOp::BitXor, left: Box::new(left), right: Box::new(right) };
        }
        Ok(left)
    }

    fn parse_bitand(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_equality()?;
        while self.eat(Tok::Amp) {
            let right = self.parse_equality()?;
            left = Expr::Binary { op: BinOp::BitAnd, left: Box::new(left), right: Box::new(right) };
        }
        Ok(left)
    }

    fn parse_equality(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_relational()?;
        loop {
            let op = match self.peek() {
                Tok::EqEq => BinOp::Eq,
                Tok::BangEq => BinOp::Ne,
                Tok::EqEqEq => BinOp::StrictEq,
                Tok::BangEqEq => BinOp::StrictNe,
                _ => break,
            };
            self.bump();
            let right = self.parse_relational()?;
            left = Expr::Binary { op, left: Box::new(left), right: Box::new(right) };
        }
        Ok(left)
    }

    fn parse_relational(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_shift()?;
        loop {
            let op = match self.peek() {
                Tok::Lt => BinOp::Lt,
                Tok::Le => BinOp::Le,
                Tok::Gt => BinOp::Gt,
                Tok::Ge => BinOp::Ge,
                Tok::Ident(s) if s == "instanceof" => BinOp::InstanceOf,
                _ => break,
            };
            self.bump();
            let right = self.parse_shift()?;
            left = Expr::Binary { op, left: Box::new(left), right: Box::new(right) };
        }
        Ok(left)
    }

    fn parse_shift(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_additive()?;
        loop {
            let op = match self.peek() {
                Tok::Shl => BinOp::Shl,
                Tok::Shr => BinOp::Shr,
                Tok::Ushr => BinOp::Ushr,
                _ => break,
            };
            self.bump();
            let right = self.parse_additive()?;
            left = Expr::Binary { op, left: Box::new(left), right: Box::new(right) };
        }
        Ok(left)
    }

    fn parse_additive(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_multiplicative()?;
        loop {
            let op = match self.peek() {
                Tok::Plus => BinOp::Add,
                Tok::Minus => BinOp::Sub,
                _ => break,
            };
            self.bump();
            let right = self.parse_multiplicative()?;
            left = Expr::Binary { op, left: Box::new(left), right: Box::new(right) };
        }
        Ok(left)
    }

    fn parse_multiplicative(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_unary()?;
        loop {
            let op = match self.peek() {
                Tok::Star => BinOp::Mul,
                Tok::Slash => BinOp::Div,
                Tok::Percent => BinOp::Mod,
                _ => break,
            };
            self.bump();
            let right = self.parse_unary()?;
            left = Expr::Binary { op, left: Box::new(left), right: Box::new(right) };
        }
        Ok(left)
    }

    fn parse_unary(&mut self) -> Result<Expr, String> {
        match self.peek() {
            Tok::Minus => {
                self.bump();
                Ok(Expr::Unary { op: UnaryOp::Neg, expr: Box::new(self.parse_unary()?) })
            }
            Tok::Plus => {
                self.bump();
                Ok(Expr::Unary { op: UnaryOp::Pos, expr: Box::new(self.parse_unary()?) })
            }
            Tok::Bang => {
                self.bump();
                Ok(Expr::Unary { op: UnaryOp::Not, expr: Box::new(self.parse_unary()?) })
            }
            Tok::Tilde => {
                self.bump();
                Ok(Expr::Unary { op: UnaryOp::BitNot, expr: Box::new(self.parse_unary()?) })
            }
            Tok::PlusPlus => {
                self.bump();
                Ok(Expr::Update { op: UpdateOp::Inc, prefix: true, target: Box::new(self.parse_unary()?) })
            }
            Tok::MinusMinus => {
                self.bump();
                Ok(Expr::Update { op: UpdateOp::Dec, prefix: true, target: Box::new(self.parse_unary()?) })
            }
            Tok::Ident(s) if s == "not" => {
                self.bump();
                Ok(Expr::Unary { op: UnaryOp::Not, expr: Box::new(self.parse_unary()?) })
            }
            Tok::Ident(s) if s == "typeof" => {
                self.bump();
                Ok(Expr::Unary { op: UnaryOp::TypeOf, expr: Box::new(self.parse_unary()?) })
            }
            Tok::Ident(s) if s == "delete" => {
                self.bump();
                Ok(Expr::Unary { op: UnaryOp::Delete, expr: Box::new(self.parse_unary()?) })
            }
            Tok::Ident(s) if s == "new" => {
                self.bump();
                let mut callee = self.parse_primary()?;
                while *self.peek() == Tok::Dot || *self.peek() == Tok::LBracket {
                    if self.eat(Tok::Dot) {
                        let prop = self.expect_ident()?;
                        callee = Expr::Member { object: Box::new(callee), prop };
                    } else if self.eat(Tok::LBracket) {
                        let index = self.parse_expr()?;
                        self.expect(Tok::RBracket)?;
                        callee = Expr::Index { object: Box::new(callee), index: Box::new(index) };
                    }
                }
                let args = if *self.peek() == Tok::LParen { self.parse_arg_list()? } else { Vec::new() };
                Ok(Expr::New { callee: Box::new(callee), args })
            }
            _ => self.parse_postfix(),
        }
    }

    fn parse_postfix(&mut self) -> Result<Expr, String> {
        let mut expr = self.parse_primary()?;
        loop {
            if self.eat(Tok::Dot) {
                let prop = self.expect_ident()?;
                expr = Expr::Member { object: Box::new(expr), prop };
            } else if self.eat(Tok::LBracket) {
                let index = self.parse_expr()?;
                self.expect(Tok::RBracket)?;
                expr = Expr::Index { object: Box::new(expr), index: Box::new(index) };
            } else if *self.peek() == Tok::LParen {
                let args = self.parse_arg_list()?;
                expr = Expr::Call { callee: Box::new(expr), args };
            } else if self.eat(Tok::PlusPlus) {
                expr = Expr::Update { op: UpdateOp::Inc, prefix: false, target: Box::new(expr) };
            } else if self.eat(Tok::MinusMinus) {
                expr = Expr::Update { op: UpdateOp::Dec, prefix: false, target: Box::new(expr) };
            } else {
                break;
            }
        }
        Ok(expr)
    }

    fn parse_arg_list(&mut self) -> Result<Vec<Expr>, String> {
        self.expect(Tok::LParen)?;
        let mut args = Vec::new();
        if *self.peek() != Tok::RParen {
            loop {
                args.push(self.parse_assign()?);
                if !self.eat(Tok::Comma) {
                    break;
                }
            }
        }
        self.expect(Tok::RParen)?;
        Ok(args)
    }

    fn parse_primary(&mut self) -> Result<Expr, String> {
        match self.bump() {
            Tok::Number(n) => Ok(Expr::Number(n)),
            Tok::Str(s) => Ok(Expr::Str(s)),
            Tok::Ident(s) => match s.as_str() {
                "true" => Ok(Expr::Bool(true)),
                "false" => Ok(Expr::Bool(false)),
                "null" => Ok(Expr::Null),
                "undefined" => Ok(Expr::Undefined),
                "this" => Ok(Expr::This),
                "function" => {
                    // Optional name on function expression is ignored.
                    if matches!(self.peek(), Tok::Ident(_)) {
                        self.bump();
                    }
                    let params = self.parse_param_list()?;
                    self.skip_type_annotation();
                    let body = self.parse_block_stmts()?;
                    Ok(Expr::FunctionLit { params, body })
                }
                _ => Ok(Expr::Ident(s)),
            },
            Tok::LParen => {
                let e = self.parse_expr()?;
                self.expect(Tok::RParen)?;
                Ok(e)
            }
            Tok::LBracket => {
                let mut items = Vec::new();
                if *self.peek() != Tok::RBracket {
                    loop {
                        items.push(self.parse_assign()?);
                        if !self.eat(Tok::Comma) || *self.peek() == Tok::RBracket {
                            break;
                        }
                    }
                }
                self.expect(Tok::RBracket)?;
                Ok(Expr::ArrayLit(items))
            }
            Tok::LBrace => {
                let mut pairs = Vec::new();
                if *self.peek() != Tok::RBrace {
                    loop {
                        let key = match self.bump() {
                            Tok::Ident(s) | Tok::Str(s) => s,
                            Tok::Number(n) => n.to_string(),
                            other => return Err(format!("line {}: expected object key, got {other:?}", self.line())),
                        };
                        self.expect(Tok::Colon)?;
                        let val = self.parse_assign()?;
                        pairs.push((key, val));
                        if !self.eat(Tok::Comma) || *self.peek() == Tok::RBrace {
                            break;
                        }
                    }
                }
                self.expect(Tok::RBrace)?;
                Ok(Expr::ObjectLit(pairs))
            }
            other => Err(format!("line {}: unexpected token {other:?}", self.line())),
        }
    }
}
