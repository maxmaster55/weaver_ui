//! Expressions: the small, safe formula language behind interactive documents.
//!
//! A document can keep [`state`](crate::Document::state) and compute props
//! from it with formulas such as `"queue == [] ? 'Empty' : 'Msg ' + first(queue)"`.
//! The language is deliberately tiny: values are JSON (numbers, text,
//! booleans, null and lists), there are no loops, no assignment and no
//! access to anything but the document's own state. Every evaluation runs
//! on a step budget, and lists and text have size limits, so a formula
//! written by a model can't hang or flood the host.
//!
//! ```
//! use weaver_genui::expr::Expr;
//! use weaver_genui::Json;
//!
//! let state = Json::object().with("amp", 2).with("name", "wave");
//! let e = Expr::parse("name + ': ' + fixed(amp * sin(pi / 2), 1)")?;
//! assert_eq!(e.eval(&state)?, Json::from("wave: 2.0"));
//!
//! // Lists and arrow functions, for plotting or simulations.
//! let series = Expr::parse("map(range(4), i => i * amp)")?.eval(&state)?;
//! assert_eq!(series, Json::from(vec![0, 2, 4, 6]));
//! # Ok::<(), weaver_genui::Error>(())
//! ```
//!
//! | Syntax | Meaning |
//! | --- | --- |
//! | `1.5`, `'text'`, `"text"`, `true`, `null`, `[1, 2]` | literals |
//! | `count`, `pi`, `e` | a state value, or a constant |
//! | `-x`, `!x` / `not x` | negate, not |
//! | `a ^ b`, `* / %`, `+ -` | arithmetic (`+` also joins text and lists) |
//! | `< <= > >= == !=` | comparison (`==` compares lists and text too) |
//! | `&&` / `and`, `\|\|` / `or` | logic, short-circuit |
//! | `c ? a : b` | choose |
//! | `xs[i]` | the item at `i` (negative counts from the end) |
//! | `f(a, b)`, `x => ...`, `(x, i) => ...` | calls and arrow functions |
//!
//! Functions: numbers `abs min max clamp round floor ceil sqrt pow exp ln
//! log10 sin cos tan asin acos atan atan2 sign lerp`; lists `len range map
//! filter sum avg first last push pop shift unshift slice reverse sort
//! contains index_of count`; text `str num fixed upper lower join repeat
//! pad`; and `if(c, a, b)`.

use std::fmt;

use crate::{format_number, Error, Json};

/// Longest formula, in bytes.
pub const MAX_SOURCE: usize = 1_000;
/// Most evaluation steps one formula may take.
pub const MAX_STEPS: u32 = 50_000;
/// Longest list a formula may build.
pub const MAX_LIST: usize = 1_000;
/// Longest text a formula may build, in characters.
pub const MAX_TEXT: usize = 2_000;
/// Deepest nesting a formula may have.
const MAX_NESTING: usize = 48;

/// A parsed formula.
#[derive(Clone, Debug, PartialEq)]
pub struct Expr {
    node: Ast,
}

#[derive(Clone, Debug, PartialEq)]
enum Ast {
    Lit(Json),
    Var(String),
    List(Vec<Ast>),
    Neg(Box<Ast>),
    Not(Box<Ast>),
    Bin(Bin, Box<Ast>, Box<Ast>),
    And(Box<Ast>, Box<Ast>),
    Or(Box<Ast>, Box<Ast>),
    Cond(Box<Ast>, Box<Ast>, Box<Ast>),
    Call(String, Vec<Ast>),
    Index(Box<Ast>, Box<Ast>),
    Lambda(Vec<String>, Box<Ast>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Bin {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Pow,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
}

fn err(message: impl fmt::Display) -> Error {
    Error::Json(format!("formula: {message}"))
}

impl Expr {
    /// Parse a formula.
    pub fn parse(source: &str) -> Result<Expr, Error> {
        if source.len() > MAX_SOURCE {
            return Err(err(format_args!("longer than {MAX_SOURCE} bytes")));
        }
        let tokens = lex(source)?;
        let mut parser = Parser {
            tokens,
            pos: 0,
            depth: 0,
        };
        let node = parser.ternary()?;
        if parser.pos != parser.tokens.len() {
            return Err(err(format_args!(
                "unexpected {} in {source:?}",
                parser.tokens[parser.pos]
            )));
        }
        Ok(Expr { node })
    }

    /// Evaluate against `state`, a JSON object of named values.
    pub fn eval(&self, state: &Json) -> Result<Json, Error> {
        let mut ev = Eval {
            state,
            locals: Vec::new(),
            steps: 0,
        };
        ev.eval(&self.node)
    }

    /// The state names this formula reads (not counting constants,
    /// function names or arrow-function parameters).
    pub fn names(&self) -> Vec<String> {
        let mut out = Vec::new();
        collect_names(&self.node, &mut Vec::new(), &mut out);
        out
    }

    /// The state name when the whole formula is just that name, as in
    /// `"=volume"`. Such a binding is two-way: the control writes it back.
    pub fn as_name(&self) -> Option<&str> {
        match &self.node {
            Ast::Var(name) if constant(name).is_none() => Some(name),
            _ => None,
        }
    }
}

/// Parse and evaluate `source` in one go.
pub fn evaluate(source: &str, state: &Json) -> Result<Json, Error> {
    Expr::parse(source)?.eval(state)
}

/// Whether a value counts as true: everything except `false`, `null`, `0`,
/// `""` and `[]`.
pub fn truthy(value: &Json) -> bool {
    match value {
        Json::Null => false,
        Json::Bool(b) => *b,
        Json::Num(n) => *n != 0.0 && !n.is_nan(),
        Json::Str(s) => !s.is_empty(),
        Json::Arr(items) => !items.is_empty(),
        Json::Obj(fields) => !fields.is_empty(),
    }
}

/// A value as display text: numbers lose trailing zeros, lists are joined
/// with `", "`, and null is empty.
pub fn display(value: &Json) -> String {
    match value {
        Json::Null => String::new(),
        Json::Bool(b) => b.to_string(),
        Json::Num(n) => format_number(*n),
        Json::Str(s) => s.clone(),
        Json::Arr(items) => items.iter().map(display).collect::<Vec<_>>().join(", "),
        Json::Obj(_) => value.to_string(),
    }
}

fn constant(name: &str) -> Option<f64> {
    match name {
        "pi" => Some(std::f64::consts::PI),
        "tau" => Some(std::f64::consts::TAU),
        "e" => Some(std::f64::consts::E),
        _ => None,
    }
}

fn collect_names(node: &Ast, bound: &mut Vec<String>, out: &mut Vec<String>) {
    match node {
        Ast::Lit(_) => {}
        Ast::Var(name) => {
            if constant(name).is_none() && !bound.contains(name) && !out.contains(name) {
                out.push(name.clone());
            }
        }
        Ast::List(items) | Ast::Call(_, items) => {
            for item in items {
                collect_names(item, bound, out);
            }
        }
        Ast::Neg(a) | Ast::Not(a) => collect_names(a, bound, out),
        Ast::Bin(_, a, b) | Ast::And(a, b) | Ast::Or(a, b) | Ast::Index(a, b) => {
            collect_names(a, bound, out);
            collect_names(b, bound, out);
        }
        Ast::Cond(c, a, b) => {
            collect_names(c, bound, out);
            collect_names(a, bound, out);
            collect_names(b, bound, out);
        }
        Ast::Lambda(params, body) => {
            let before = bound.len();
            bound.extend(params.iter().cloned());
            collect_names(body, bound, out);
            bound.truncate(before);
        }
    }
}

// ---------------------------------------------------------------- lexing

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Str(String),
    Ident(String),
    Sym(&'static str),
}

impl fmt::Display for Tok {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Tok::Num(n) => write!(f, "number {n}"),
            Tok::Str(s) => write!(f, "text {s:?}"),
            Tok::Ident(s) => write!(f, "{s:?}"),
            Tok::Sym(s) => write!(f, "{s:?}"),
        }
    }
}

const SYMBOLS: [&str; 24] = [
    "=>", "==", "!=", "<=", ">=", "&&", "||", "+", "-", "*", "/", "%", "^", "(", ")", "[", "]",
    ",", "?", ":", "<", ">", "!", "=",
];

fn lex(source: &str) -> Result<Vec<Tok>, Error> {
    let chars: Vec<char> = source.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if c.is_ascii_digit()
            || (c == '.' && chars.get(i + 1).is_some_and(char::is_ascii_digit))
        {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            if i < chars.len() && (chars[i] == 'e' || chars[i] == 'E') {
                let mut j = i + 1;
                if j < chars.len() && (chars[j] == '+' || chars[j] == '-') {
                    j += 1;
                }
                if j < chars.len() && chars[j].is_ascii_digit() {
                    i = j;
                    while i < chars.len() && chars[i].is_ascii_digit() {
                        i += 1;
                    }
                }
            }
            let text: String = chars[start..i].iter().collect();
            let n: f64 = text
                .parse()
                .map_err(|_| err(format_args!("bad number {text:?}")))?;
            out.push(Tok::Num(n));
        } else if c == '\'' || c == '"' {
            let quote = c;
            i += 1;
            let mut text = String::new();
            loop {
                let Some(&ch) = chars.get(i) else {
                    return Err(err("unterminated text"));
                };
                i += 1;
                if ch == quote {
                    break;
                }
                if ch == '\\' {
                    let Some(&esc) = chars.get(i) else {
                        return Err(err("unterminated text"));
                    };
                    i += 1;
                    text.push(match esc {
                        'n' => '\n',
                        't' => '\t',
                        other => other,
                    });
                } else {
                    text.push(ch);
                }
            }
            out.push(Tok::Str(text));
        } else if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            out.push(Tok::Ident(chars[start..i].iter().collect()));
        } else {
            let rest: String = chars[i..chars.len().min(i + 2)].iter().collect();
            let sym = SYMBOLS
                .iter()
                .find(|s| rest.starts_with(**s))
                .ok_or_else(|| err(format_args!("unexpected character {c:?}")))?;
            if *sym == "=" {
                return Err(err("use == to compare (formulas cannot assign)"));
            }
            i += sym.chars().count();
            out.push(Tok::Sym(sym));
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------- parsing

struct Parser {
    tokens: Vec<Tok>,
    pos: usize,
    depth: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.tokens.get(self.pos)
    }

    fn is_sym(&self, sym: &str) -> bool {
        matches!(self.peek(), Some(Tok::Sym(s)) if *s == sym)
    }

    fn is_word(&self, word: &str) -> bool {
        matches!(self.peek(), Some(Tok::Ident(s)) if s == word)
    }

    fn eat(&mut self, sym: &str) -> bool {
        if self.is_sym(sym) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, sym: &str) -> Result<(), Error> {
        if self.eat(sym) {
            Ok(())
        } else {
            Err(match self.peek() {
                Some(t) => err(format_args!("expected {sym:?}, found {t}")),
                None => err(format_args!("expected {sym:?} at the end")),
            })
        }
    }

    fn nest(&mut self) -> Result<(), Error> {
        self.depth += 1;
        if self.depth > MAX_NESTING {
            return Err(err("nested too deeply"));
        }
        Ok(())
    }

    fn ternary(&mut self) -> Result<Ast, Error> {
        self.nest()?;
        let cond = self.or()?;
        let out = if self.eat("?") {
            let a = self.ternary()?;
            self.expect(":")?;
            let b = self.ternary()?;
            Ast::Cond(Box::new(cond), Box::new(a), Box::new(b))
        } else {
            cond
        };
        self.depth -= 1;
        Ok(out)
    }

    fn or(&mut self) -> Result<Ast, Error> {
        let mut left = self.and()?;
        while self.eat("||") || self.eat_word("or") {
            let right = self.and()?;
            left = Ast::Or(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn eat_word(&mut self, word: &str) -> bool {
        if self.is_word(word) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn and(&mut self) -> Result<Ast, Error> {
        let mut left = self.equality()?;
        while self.eat("&&") || self.eat_word("and") {
            let right = self.equality()?;
            left = Ast::And(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn binary(
        &mut self,
        ops: &[(&str, Bin)],
        next: fn(&mut Self) -> Result<Ast, Error>,
    ) -> Result<Ast, Error> {
        let mut left = next(self)?;
        'outer: loop {
            for (sym, op) in ops {
                if self.eat(sym) {
                    let right = next(self)?;
                    left = Ast::Bin(*op, Box::new(left), Box::new(right));
                    continue 'outer;
                }
            }
            return Ok(left);
        }
    }

    fn equality(&mut self) -> Result<Ast, Error> {
        self.binary(&[("==", Bin::Eq), ("!=", Bin::Ne)], Self::compare)
    }

    fn compare(&mut self) -> Result<Ast, Error> {
        self.binary(
            &[
                ("<=", Bin::Le),
                (">=", Bin::Ge),
                ("<", Bin::Lt),
                (">", Bin::Gt),
            ],
            Self::sum,
        )
    }

    fn sum(&mut self) -> Result<Ast, Error> {
        self.binary(&[("+", Bin::Add), ("-", Bin::Sub)], Self::product)
    }

    fn product(&mut self) -> Result<Ast, Error> {
        self.binary(
            &[("*", Bin::Mul), ("/", Bin::Div), ("%", Bin::Rem)],
            Self::unary,
        )
    }

    fn unary(&mut self) -> Result<Ast, Error> {
        self.nest()?;
        let out = if self.eat("-") {
            Ast::Neg(Box::new(self.unary()?))
        } else if self.eat("+") {
            self.unary()?
        } else if self.eat("!") || self.eat_word("not") {
            Ast::Not(Box::new(self.unary()?))
        } else {
            self.power()?
        };
        self.depth -= 1;
        Ok(out)
    }

    fn power(&mut self) -> Result<Ast, Error> {
        let base = self.postfix()?;
        if self.eat("^") {
            // Right-associative, and binds tighter than unary minus on its
            // left: -2^2 is -4.
            let exponent = self.unary()?;
            return Ok(Ast::Bin(Bin::Pow, Box::new(base), Box::new(exponent)));
        }
        Ok(base)
    }

    fn postfix(&mut self) -> Result<Ast, Error> {
        let mut node = self.primary()?;
        loop {
            if self.eat("[") {
                let index = self.ternary()?;
                self.expect("]")?;
                node = Ast::Index(Box::new(node), Box::new(index));
            } else if self.is_sym("(") {
                let Ast::Var(name) = node else {
                    return Err(err("only named functions can be called"));
                };
                self.pos += 1;
                let args = self.list_until(")")?;
                node = Ast::Call(name, args);
            } else {
                return Ok(node);
            }
        }
    }

    fn list_until(&mut self, close: &str) -> Result<Vec<Ast>, Error> {
        let mut items = Vec::new();
        if self.eat(close) {
            return Ok(items);
        }
        loop {
            items.push(self.argument()?);
            if self.eat(close) {
                return Ok(items);
            }
            self.expect(",")?;
        }
    }

    /// A call argument or list item: an arrow function or a formula.
    fn argument(&mut self) -> Result<Ast, Error> {
        if let Some(lambda) = self.try_lambda()? {
            return Ok(lambda);
        }
        self.ternary()
    }

    fn try_lambda(&mut self) -> Result<Option<Ast>, Error> {
        let start = self.pos;
        let mut params = Vec::new();
        match self.peek() {
            Some(Tok::Ident(name)) => {
                params.push(name.clone());
                self.pos += 1;
            }
            Some(Tok::Sym("(")) => {
                self.pos += 1;
                loop {
                    match self.peek() {
                        Some(Tok::Ident(name)) => {
                            params.push(name.clone());
                            self.pos += 1;
                        }
                        _ => {
                            self.pos = start;
                            return Ok(None);
                        }
                    }
                    if self.eat(")") {
                        break;
                    }
                    if !self.eat(",") {
                        self.pos = start;
                        return Ok(None);
                    }
                }
            }
            _ => return Ok(None),
        }
        if !self.eat("=>") {
            self.pos = start;
            return Ok(None);
        }
        let body = self.ternary()?;
        Ok(Some(Ast::Lambda(params, Box::new(body))))
    }

    fn primary(&mut self) -> Result<Ast, Error> {
        let Some(token) = self.peek().cloned() else {
            return Err(err("the formula ends too early"));
        };
        self.pos += 1;
        Ok(match token {
            Tok::Num(n) => Ast::Lit(Json::Num(n)),
            Tok::Str(s) => Ast::Lit(Json::Str(s)),
            Tok::Ident(word) => match word.as_str() {
                "true" => Ast::Lit(Json::Bool(true)),
                "false" => Ast::Lit(Json::Bool(false)),
                "null" => Ast::Lit(Json::Null),
                _ => Ast::Var(word),
            },
            Tok::Sym("(") => {
                let inner = self.ternary()?;
                self.expect(")")?;
                inner
            }
            Tok::Sym("[") => Ast::List(self.list_until("]")?),
            Tok::Sym(s) => return Err(err(format_args!("unexpected {s:?}"))),
        })
    }
}

// ---------------------------------------------------------------- evaluation

struct Eval<'a> {
    state: &'a Json,
    locals: Vec<(String, Json)>,
    steps: u32,
}

fn num(value: &Json, what: &str) -> Result<f64, Error> {
    match value {
        Json::Num(n) => Ok(*n),
        Json::Bool(b) => Ok(f64::from(u8::from(*b))),
        Json::Null => Ok(0.0),
        Json::Str(s) => s
            .trim()
            .parse()
            .map_err(|_| err(format_args!("{what} needs a number, got text {s:?}"))),
        other => Err(err(format_args!("{what} needs a number, got {other}"))),
    }
}

fn list<'v>(value: &'v Json, what: &str) -> Result<&'v [Json], Error> {
    match value {
        Json::Arr(items) => Ok(items),
        Json::Null => Ok(&[]),
        other => Err(err(format_args!("{what} needs a list, got {other}"))),
    }
}

fn finite(n: f64) -> Result<Json, Error> {
    if n.is_finite() {
        Ok(Json::Num(n))
    } else {
        Err(err("the result is not a finite number"))
    }
}

fn text(s: String) -> Result<Json, Error> {
    if s.chars().count() > MAX_TEXT {
        return Err(err(format_args!("text longer than {MAX_TEXT} characters")));
    }
    Ok(Json::Str(s))
}

fn bounded(items: Vec<Json>) -> Result<Json, Error> {
    if items.len() > MAX_LIST {
        return Err(err(format_args!("list longer than {MAX_LIST} items")));
    }
    Ok(Json::Arr(items))
}

fn compare(a: &Json, b: &Json) -> Option<std::cmp::Ordering> {
    match (a, b) {
        (Json::Str(x), Json::Str(y)) => Some(x.cmp(y)),
        _ => {
            let x = num(a, "").ok()?;
            let y = num(b, "").ok()?;
            x.partial_cmp(&y)
        }
    }
}

fn equal(a: &Json, b: &Json) -> bool {
    match (a, b) {
        (Json::Num(x), Json::Num(y)) => (x - y).abs() <= 1e-9 * x.abs().max(y.abs()).max(1.0),
        (Json::Arr(x), Json::Arr(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| equal(a, b))
        }
        _ => a == b,
    }
}

fn index_of(len: usize, i: f64) -> Option<usize> {
    let i = i.trunc() as i64;
    let i = if i < 0 { len as i64 + i } else { i };
    (0..len as i64).contains(&i).then_some(i as usize)
}

impl Eval<'_> {
    fn step(&mut self) -> Result<(), Error> {
        self.steps += 1;
        if self.steps > MAX_STEPS {
            return Err(err("too much work (more than 50,000 steps)"));
        }
        Ok(())
    }

    fn lookup(&self, name: &str) -> Result<Json, Error> {
        if let Some((_, value)) = self.locals.iter().rev().find(|(n, _)| n == name) {
            return Ok(value.clone());
        }
        if let Some(value) = self.state.get(name) {
            return Ok(value.clone());
        }
        if let Some(c) = constant(name) {
            return Ok(Json::Num(c));
        }
        Err(err(format_args!("no state named {name:?}")))
    }

    fn eval(&mut self, node: &Ast) -> Result<Json, Error> {
        self.step()?;
        match node {
            Ast::Lit(v) => Ok(v.clone()),
            Ast::Var(name) => self.lookup(name),
            Ast::List(items) => {
                let values = items
                    .iter()
                    .map(|i| self.eval(i))
                    .collect::<Result<_, _>>()?;
                bounded(values)
            }
            Ast::Neg(a) => finite(-num(&self.eval(a)?, "-")?),
            Ast::Not(a) => Ok(Json::Bool(!truthy(&self.eval(a)?))),
            Ast::And(a, b) => {
                let left = self.eval(a)?;
                if truthy(&left) {
                    self.eval(b)
                } else {
                    Ok(left)
                }
            }
            Ast::Or(a, b) => {
                let left = self.eval(a)?;
                if truthy(&left) {
                    Ok(left)
                } else {
                    self.eval(b)
                }
            }
            Ast::Cond(c, a, b) => {
                if truthy(&self.eval(c)?) {
                    self.eval(a)
                } else {
                    self.eval(b)
                }
            }
            Ast::Bin(op, a, b) => {
                let a = self.eval(a)?;
                let b = self.eval(b)?;
                binary(*op, &a, &b)
            }
            Ast::Index(target, index) => {
                let target = self.eval(target)?;
                let index = num(&self.eval(index)?, "an index")?;
                match &target {
                    Json::Arr(items) => Ok(index_of(items.len(), index)
                        .map(|i| items[i].clone())
                        .unwrap_or(Json::Null)),
                    Json::Str(s) => {
                        let chars: Vec<char> = s.chars().collect();
                        Ok(index_of(chars.len(), index)
                            .map(|i| Json::Str(chars[i].to_string()))
                            .unwrap_or(Json::Null))
                    }
                    other => Err(err(format_args!("cannot index {other}"))),
                }
            }
            Ast::Lambda(..) => Err(err(
                "an arrow function can only be passed to map, filter, count or sort",
            )),
            Ast::Call(name, args) => self.call(name, args),
        }
    }

    fn apply(&mut self, f: &Ast, args: &[Json]) -> Result<Json, Error> {
        let Ast::Lambda(params, body) = f else {
            return Err(err("expected an arrow function such as x => x * 2"));
        };
        let before = self.locals.len();
        for (param, value) in params.iter().zip(args) {
            self.locals.push((param.clone(), value.clone()));
        }
        let out = self.eval(body);
        self.locals.truncate(before);
        out
    }

    fn call(&mut self, name: &str, args: &[Ast]) -> Result<Json, Error> {
        // Functions that take an arrow function evaluate it per item.
        if matches!(name, "map" | "filter" | "count" | "sort_by") {
            if args.len() != 2 {
                return Err(err(format_args!(
                    "{name} takes a list and an arrow function"
                )));
            }
            let items = self.eval(&args[0])?;
            let items = list(&items, name)?.to_vec();
            let f = &args[1];
            let mut out = Vec::new();
            let mut keyed = Vec::new();
            for (i, item) in items.into_iter().enumerate() {
                let result = self.apply(f, &[item.clone(), Json::Num(i as f64)])?;
                match name {
                    "map" => out.push(result),
                    "sort_by" => keyed.push((result, item)),
                    _ => {
                        if truthy(&result) {
                            out.push(item);
                        }
                    }
                }
            }
            return match name {
                "count" => Ok(Json::Num(out.len() as f64)),
                "sort_by" => {
                    keyed.sort_by(|a, b| compare(&a.0, &b.0).unwrap_or(std::cmp::Ordering::Equal));
                    bounded(keyed.into_iter().map(|(_, v)| v).collect())
                }
                _ => bounded(out),
            };
        }
        if name == "if" {
            if args.len() != 3 {
                return Err(err("if takes a condition and two values"));
            }
            let c = self.eval(&args[0])?;
            return self.eval(&args[if truthy(&c) { 1 } else { 2 }]);
        }
        let values: Vec<Json> = args
            .iter()
            .map(|a| self.eval(a))
            .collect::<Result<_, _>>()?;
        self.steps += values
            .iter()
            .map(|v| v.as_arr().map_or(0, <[Json]>::len) as u32)
            .sum::<u32>();
        self.step()?;
        builtin(name, &values)
    }
}

fn binary(op: Bin, a: &Json, b: &Json) -> Result<Json, Error> {
    use std::cmp::Ordering::*;
    match op {
        Bin::Add => match (a, b) {
            (Json::Arr(x), Json::Arr(y)) => bounded(x.iter().chain(y).cloned().collect()),
            (Json::Str(_), _) | (_, Json::Str(_)) => text(display(a) + &display(b)),
            _ => finite(num(a, "+")? + num(b, "+")?),
        },
        Bin::Sub => finite(num(a, "-")? - num(b, "-")?),
        Bin::Mul => finite(num(a, "*")? * num(b, "*")?),
        Bin::Div => {
            let d = num(b, "/")?;
            if d == 0.0 {
                return Err(err("division by zero"));
            }
            finite(num(a, "/")? / d)
        }
        Bin::Rem => {
            let d = num(b, "%")?;
            if d == 0.0 {
                return Err(err("remainder by zero"));
            }
            finite(num(a, "%")?.rem_euclid(d))
        }
        Bin::Pow => finite(num(a, "^")?.powf(num(b, "^")?)),
        Bin::Eq => Ok(Json::Bool(equal(a, b))),
        Bin::Ne => Ok(Json::Bool(!equal(a, b))),
        Bin::Lt | Bin::Le | Bin::Gt | Bin::Ge => {
            let ordering =
                compare(a, b).ok_or_else(|| err(format_args!("cannot compare {a} with {b}")))?;
            Ok(Json::Bool(match op {
                Bin::Lt => ordering == Less,
                Bin::Le => ordering != Greater,
                Bin::Gt => ordering == Greater,
                _ => ordering != Less,
            }))
        }
    }
}

fn arity(name: &str, args: &[Json], range: std::ops::RangeInclusive<usize>) -> Result<(), Error> {
    if range.contains(&args.len()) {
        Ok(())
    } else if range.start() == range.end() {
        Err(err(format_args!(
            "{name} takes {} argument(s)",
            range.start()
        )))
    } else {
        Err(err(format_args!(
            "{name} takes {} to {} arguments",
            range.start(),
            range.end()
        )))
    }
}

fn numbers(args: &[Json], name: &str) -> Result<Vec<f64>, Error> {
    // min(1, 2, 3) or min([1, 2, 3])
    let items: &[Json] = match args {
        [Json::Arr(items)] => items,
        _ => args,
    };
    items.iter().map(|v| num(v, name)).collect()
}

fn builtin(name: &str, a: &[Json]) -> Result<Json, Error> {
    let n = |i: usize| num(&a[i], name);
    let unary = |f: fn(f64) -> f64| -> Result<Json, Error> {
        arity(name, a, 1..=1)?;
        finite(f(num(&a[0], name)?))
    };
    match name {
        "abs" => unary(f64::abs),
        "floor" => unary(f64::floor),
        "ceil" => unary(f64::ceil),
        "sqrt" => unary(f64::sqrt),
        "exp" => unary(f64::exp),
        "ln" | "log" => unary(f64::ln),
        "log10" => unary(f64::log10),
        "sin" => unary(f64::sin),
        "cos" => unary(f64::cos),
        "tan" => unary(f64::tan),
        "asin" => unary(f64::asin),
        "acos" => unary(f64::acos),
        "atan" => unary(f64::atan),
        "sign" => unary(|x| if x == 0.0 { 0.0 } else { x.signum() }),
        "atan2" => {
            arity(name, a, 2..=2)?;
            finite(n(0)?.atan2(n(1)?))
        }
        "pow" => {
            arity(name, a, 2..=2)?;
            finite(n(0)?.powf(n(1)?))
        }
        "round" => {
            arity(name, a, 1..=2)?;
            let places = if a.len() == 2 {
                n(1)?.clamp(0.0, 10.0)
            } else {
                0.0
            };
            let scale = 10f64.powf(places.trunc());
            finite((n(0)? * scale).round() / scale)
        }
        "clamp" => {
            arity(name, a, 3..=3)?;
            let (lo, hi) = (n(1)?, n(2)?);
            finite(n(0)?.clamp(lo.min(hi), hi.max(lo)))
        }
        "lerp" => {
            arity(name, a, 3..=3)?;
            finite(n(0)? + (n(1)? - n(0)?) * n(2)?)
        }
        "min" | "max" => {
            let values = numbers(a, name)?;
            let pick = if name == "min" { f64::min } else { f64::max };
            values
                .into_iter()
                .reduce(pick)
                .map(Json::Num)
                .ok_or_else(|| err(format_args!("{name} of nothing")))
        }
        "sum" | "avg" => {
            let values = numbers(a, name)?;
            let total: f64 = values.iter().sum();
            if name == "sum" {
                finite(total)
            } else if values.is_empty() {
                Ok(Json::Null)
            } else {
                finite(total / values.len() as f64)
            }
        }
        "len" => {
            arity(name, a, 1..=1)?;
            Ok(Json::Num(match &a[0] {
                Json::Arr(items) => items.len(),
                Json::Str(s) => s.chars().count(),
                Json::Null => 0,
                other => return Err(err(format_args!("len needs a list or text, got {other}"))),
            } as f64))
        }
        "range" => {
            arity(name, a, 1..=3)?;
            let (start, end, step) = match a.len() {
                1 => (0.0, n(0)?, 1.0),
                2 => (n(0)?, n(1)?, 1.0),
                _ => (n(0)?, n(1)?, n(2)?),
            };
            if step == 0.0 || !step.is_finite() {
                return Err(err("range needs a non-zero step"));
            }
            let count = ((end - start) / step).ceil().max(0.0);
            if count > MAX_LIST as f64 {
                return Err(err(format_args!("range longer than {MAX_LIST} items")));
            }
            Ok(Json::Arr(
                (0..count as usize)
                    .map(|i| Json::Num(start + step * i as f64))
                    .collect(),
            ))
        }
        "first" | "last" => {
            arity(name, a, 1..=1)?;
            let items = list(&a[0], name)?;
            Ok(if name == "first" {
                items.first()
            } else {
                items.last()
            }
            .cloned()
            .unwrap_or(Json::Null))
        }
        "push" | "unshift" => {
            arity(name, a, 2..=2)?;
            let mut items = list(&a[0], name)?.to_vec();
            if name == "push" {
                items.push(a[1].clone());
            } else {
                items.insert(0, a[1].clone());
            }
            bounded(items)
        }
        "pop" | "shift" => {
            arity(name, a, 1..=1)?;
            let mut items = list(&a[0], name)?.to_vec();
            if !items.is_empty() {
                if name == "pop" {
                    items.pop();
                } else {
                    items.remove(0);
                }
            }
            Ok(Json::Arr(items))
        }
        "slice" => {
            arity(name, a, 2..=3)?;
            let items = list(&a[0], name)?;
            let len = items.len() as i64;
            let fix = |i: f64| {
                let i = i.trunc() as i64;
                (if i < 0 { len + i } else { i }).clamp(0, len) as usize
            };
            let start = fix(n(1)?);
            let end = if a.len() == 3 {
                fix(n(2)?)
            } else {
                items.len()
            };
            Ok(Json::Arr(items[start..end.max(start)].to_vec()))
        }
        "reverse" => {
            arity(name, a, 1..=1)?;
            match &a[0] {
                Json::Str(s) => text(s.chars().rev().collect()),
                other => Ok(Json::Arr(
                    list(other, name)?.iter().rev().cloned().collect(),
                )),
            }
        }
        "sort" => {
            arity(name, a, 1..=1)?;
            let mut items = list(&a[0], name)?.to_vec();
            items.sort_by(|x, y| compare(x, y).unwrap_or(std::cmp::Ordering::Equal));
            Ok(Json::Arr(items))
        }
        "contains" => {
            arity(name, a, 2..=2)?;
            Ok(Json::Bool(match &a[0] {
                Json::Str(s) => s.contains(&display(&a[1])),
                other => list(other, name)?.iter().any(|v| equal(v, &a[1])),
            }))
        }
        "index_of" => {
            arity(name, a, 2..=2)?;
            let items = list(&a[0], name)?;
            Ok(Json::Num(
                items
                    .iter()
                    .position(|v| equal(v, &a[1]))
                    .map_or(-1.0, |i| i as f64),
            ))
        }
        "str" => {
            arity(name, a, 1..=1)?;
            text(display(&a[0]))
        }
        "num" => {
            arity(name, a, 1..=1)?;
            finite(num(&a[0], name)?)
        }
        "fixed" => {
            arity(name, a, 2..=2)?;
            let places = n(1)?.clamp(0.0, 10.0) as usize;
            let value = n(0)?;
            if !value.is_finite() {
                return Err(err("fixed needs a finite number"));
            }
            text(format!("{value:.places$}"))
        }
        "upper" | "lower" => {
            arity(name, a, 1..=1)?;
            let s = display(&a[0]);
            text(if name == "upper" {
                s.to_uppercase()
            } else {
                s.to_lowercase()
            })
        }
        "join" => {
            arity(name, a, 1..=2)?;
            let sep = a.get(1).map(display).unwrap_or_else(|| ", ".into());
            let items = list(&a[0], name)?;
            text(items.iter().map(display).collect::<Vec<_>>().join(&sep))
        }
        "repeat" => {
            arity(name, a, 2..=2)?;
            let times = n(1)?.clamp(0.0, MAX_TEXT as f64) as usize;
            let s = display(&a[0]);
            if s.chars().count() * times > MAX_TEXT {
                return Err(err(format_args!("text longer than {MAX_TEXT} characters")));
            }
            text(s.repeat(times))
        }
        "pad" => {
            arity(name, a, 2..=3)?;
            let width = n(1)?.clamp(0.0, 200.0) as usize;
            let fill = a
                .get(2)
                .map(display)
                .and_then(|f| f.chars().next())
                .unwrap_or(' ');
            let s = display(&a[0]);
            let missing = width.saturating_sub(s.chars().count());
            text(std::iter::repeat_n(fill, missing).collect::<String>() + &s)
        }
        _ => Err(err(format_args!("unknown function {name:?}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Json {
        let state = Json::object()
            .with("x", 3)
            .with("q", vec![1, 2])
            .with("name", "tx")
            .with("on", true);
        evaluate(src, &state).unwrap_or_else(|e| panic!("{src}: {e}"))
    }

    #[test]
    fn arithmetic_and_precedence() {
        assert_eq!(run("1 + 2 * 3"), Json::Num(7.0));
        assert_eq!(run("(1 + 2) * 3"), Json::Num(9.0));
        assert_eq!(run("-2 ^ 2"), Json::Num(-4.0));
        assert_eq!(run("2 ^ 3 ^ 2"), Json::Num(512.0));
        assert_eq!(run("-7 % 3"), Json::Num(2.0));
        assert_eq!(run("x * 2 > 5 && on"), Json::Bool(true));
        assert_eq!(run("not on or x == 3"), Json::Bool(true));
        assert_eq!(run("1e3 + .5"), Json::Num(1000.5));
    }

    #[test]
    fn text_lists_and_choices() {
        assert_eq!(run("'Msg ' + x"), Json::from("Msg 3"));
        assert_eq!(
            run("len(q) < 1 ? 'Empty' : 'Msg ' + first(q)"),
            Json::from("Msg 1")
        );
        assert_eq!(run("push(q, x)"), Json::from(vec![1, 2, 3]));
        assert_eq!(run("shift(q)"), Json::from(vec![2]));
        assert_eq!(run("q[-1]"), Json::Num(2.0));
        assert_eq!(run("q[9]"), Json::Null);
        assert_eq!(run("q == [1, 2]"), Json::Bool(true));
        assert_eq!(run("q + [3]"), Json::from(vec![1, 2, 3]));
        assert_eq!(run("fixed(pi, 2)"), Json::from("3.14"));
        assert_eq!(
            run("join(map(q, (v, i) => v * 10 + i), '-')"),
            Json::from("10-21")
        );
        assert_eq!(
            run("filter(range(6), n => n % 2 == 0)"),
            Json::from(vec![0, 2, 4])
        );
        assert_eq!(run("sum(range(1, 5))"), Json::Num(10.0));
        assert_eq!(run("max(q)"), Json::Num(2.0));
        assert_eq!(run("if(on, 'yes', 1 / 0)"), Json::from("yes"));
        assert_eq!(run("upper(name) + pad(x, 3, '0')"), Json::from("TX003"));
        assert_eq!(
            run("sort_by(['bb', 'a', 'ccc'], s => len(s))"),
            Json::from(vec!["a", "bb", "ccc"])
        );
    }

    #[test]
    fn names_and_two_way_bindings() {
        let e = Expr::parse("map(q, v => v * x + pi)").unwrap();
        assert_eq!(e.names(), ["q", "x"]);
        assert_eq!(Expr::parse("volume").unwrap().as_name(), Some("volume"));
        assert_eq!(Expr::parse("volume + 1").unwrap().as_name(), None);
        assert_eq!(Expr::parse("pi").unwrap().as_name(), None);
    }

    #[test]
    fn mistakes_are_errors_not_panics() {
        for bad in [
            "1 +",
            "x = 2",
            "foo(1)",
            "missing + 1",
            "1 / 0",
            "range(1e9)",
            "'abc",
            "map(q, 3)",
            "(1",
            "sqrt(-1)",
            "x => x",
            "q[",
        ] {
            assert!(
                evaluate(bad, &Json::object().with("x", 1).with("q", vec![1])).is_err(),
                "{bad}"
            );
        }
        let deep = "(".repeat(200) + "1" + &")".repeat(200);
        assert!(Expr::parse(&deep).is_err());
        // Work is bounded even when each step is cheap.
        let busy = "sum(map(range(1000), i => sum(map(range(1000), j => j))))";
        assert!(evaluate(busy, &Json::object()).is_err());
    }
}
