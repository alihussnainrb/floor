//! The part of PromQL Floor's console, alert rules and MCP tools use, evaluated by floord over
//! its own samples (see `tsdb`). So no VictoriaMetrics or Prometheus has to run.
//!
//! Supported:
//! - selectors with `=`, `!=`, `=~`, `!~` matchers, and range selectors (`[5m]`);
//! - arithmetic (`+ - * / % ^`), comparisons (with `bool`), and `and`, `or`, `unless`, between
//!   scalars and vectors, one-to-one with `on(...)` or `ignoring(...)`;
//! - `sum`, `avg`, `min`, `max`, `count`, `topk`, `bottomk`, with `by` or `without`;
//! - `rate`, `irate`, `increase`, `delta`, `*_over_time`, `histogram_quantile`, `time`, `abs`,
//!   `ceil`, `floor`, `round`, `clamp_min`, `clamp_max`, `scalar`, `vector`, `absent`.
//!
//! Not supported: `offset`, `@`, subqueries, `group_left`/`group_right`, string literals as
//! values, and label functions. A query that uses them is refused as not valid.

use std::collections::BTreeMap;
use std::fmt;

use regex::Regex;

/// A series' labels, `__name__` included.
pub type Labels = BTreeMap<String, String>;

/// How far back an instant selector looks for a series' latest sample, as Prometheus does.
pub const LOOKBACK: f64 = 300.0;

#[derive(Debug, Clone, PartialEq)]
pub struct ParseError(pub String);

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

fn err<T>(msg: impl Into<String>) -> Result<T, ParseError> {
    Err(ParseError(msg.into()))
}

#[derive(Debug, Clone)]
pub enum MatchOp {
    Eq,
    Ne,
    Re(Regex),
    NotRe(Regex),
}

#[derive(Debug, Clone)]
pub struct Matcher {
    pub label: String,
    pub op: MatchOp,
    pub value: String,
}

impl Matcher {
    pub fn matches(&self, labels: &Labels) -> bool {
        let v = labels.get(&self.label).map(String::as_str).unwrap_or("");
        match &self.op {
            MatchOp::Eq => v == self.value,
            MatchOp::Ne => v != self.value,
            MatchOp::Re(r) => r.is_match(v),
            MatchOp::NotRe(r) => !r.is_match(v),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Selector {
    pub matchers: Vec<Matcher>,
    /// Seconds, for a range selector.
    pub range: Option<f64>,
}

impl Selector {
    pub fn matches(&self, labels: &Labels) -> bool {
        self.matchers.iter().all(|m| m.matches(labels))
    }

    /// The metric name, when the selector names one exactly.
    pub fn name(&self) -> Option<&str> {
        self.matchers
            .iter()
            .find(|m| m.label == "__name__" && matches!(m.op, MatchOp::Eq))
            .map(|m| m.value.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
    Eq,
    Ne,
    Gt,
    Lt,
    Ge,
    Le,
    And,
    Or,
    Unless,
}

impl BinOp {
    fn precedence(self) -> u8 {
        match self {
            BinOp::Or => 1,
            BinOp::And | BinOp::Unless => 2,
            BinOp::Eq | BinOp::Ne | BinOp::Gt | BinOp::Lt | BinOp::Ge | BinOp::Le => 3,
            BinOp::Add | BinOp::Sub => 4,
            BinOp::Mul | BinOp::Div | BinOp::Mod => 5,
            BinOp::Pow => 6,
        }
    }

    fn is_comparison(self) -> bool {
        matches!(
            self,
            BinOp::Eq | BinOp::Ne | BinOp::Gt | BinOp::Lt | BinOp::Ge | BinOp::Le
        )
    }

    fn is_set(self) -> bool {
        matches!(self, BinOp::And | BinOp::Or | BinOp::Unless)
    }

    fn apply(self, a: f64, b: f64) -> f64 {
        let t = |c: bool| if c { 1.0 } else { 0.0 };
        match self {
            BinOp::Add => a + b,
            BinOp::Sub => a - b,
            BinOp::Mul => a * b,
            BinOp::Div => a / b,
            BinOp::Mod => a % b,
            BinOp::Pow => a.powf(b),
            BinOp::Eq => t(a == b),
            BinOp::Ne => t(a != b),
            BinOp::Gt => t(a > b),
            BinOp::Lt => t(a < b),
            BinOp::Ge => t(a >= b),
            BinOp::Le => t(a <= b),
            BinOp::And | BinOp::Or | BinOp::Unless => f64::NAN,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AggOp {
    Sum,
    Avg,
    Min,
    Max,
    Count,
    Topk,
    Bottomk,
}

#[derive(Debug, Clone)]
pub enum Grouping {
    By(Vec<String>),
    Without(Vec<String>),
}

#[derive(Debug, Clone)]
pub enum Expr {
    Number(f64),
    Selector(Selector),
    Call(String, Vec<Expr>),
    Agg {
        op: AggOp,
        grouping: Option<Grouping>,
        param: Option<Box<Expr>>,
        expr: Box<Expr>,
    },
    Binary {
        op: BinOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
        bool_mod: bool,
        /// `on(...)` (true) or `ignoring(...)` (false).
        matching: Option<(bool, Vec<String>)>,
    },
    Neg(Box<Expr>),
}

impl Expr {
    /// Every selector in the expression.
    pub fn selectors(&self) -> Vec<&Selector> {
        let mut out = Vec::new();
        self.walk(&mut out);
        out
    }

    fn walk<'a>(&'a self, out: &mut Vec<&'a Selector>) {
        match self {
            Expr::Number(_) => {}
            Expr::Selector(s) => out.push(s),
            Expr::Call(_, args) => args.iter().for_each(|a| a.walk(out)),
            Expr::Agg { param, expr, .. } => {
                if let Some(p) = param {
                    p.walk(out);
                }
                expr.walk(out);
            }
            Expr::Binary { lhs, rhs, .. } => {
                lhs.walk(out);
                rhs.walk(out);
            }
            Expr::Neg(e) => e.walk(out),
        }
    }

    /// How far back from an evaluation time samples are needed, in seconds.
    pub fn window(&self) -> f64 {
        self.selectors()
            .iter()
            .map(|s| s.range.unwrap_or(LOOKBACK))
            .fold(LOOKBACK, f64::max)
    }
}

// ---- Lexer -------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Ident(String),
    Number(f64),
    Str(String),
    Duration(f64),
    LParen,
    RParen,
    LBrace,
    RBrace,
    Comma,
    Op(&'static str),
}

fn parse_duration(s: &str) -> Result<f64, ParseError> {
    let s = s.trim();
    if s.is_empty() {
        return err("an empty range");
    }
    let mut total = 0.0;
    let mut num = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_ascii_digit() {
            num.push(c);
            continue;
        }
        let unit = if c == 'm' && chars.peek() == Some(&'s') {
            chars.next();
            0.001
        } else {
            match c {
                's' => 1.0,
                'm' => 60.0,
                'h' => 3600.0,
                'd' => 86400.0,
                'w' => 604_800.0,
                'y' => 31_536_000.0,
                _ => return err(format!("\"{s}\" isn't a duration like 5m")),
            }
        };
        let n: f64 = num
            .parse()
            .map_err(|_| ParseError(format!("\"{s}\" isn't a duration like 5m")))?;
        total += n * unit;
        num.clear();
    }
    if !num.is_empty() || total <= 0.0 {
        return err(format!("\"{s}\" isn't a duration like 5m"));
    }
    Ok(total)
}

fn lex(src: &str) -> Result<Vec<Tok>, ParseError> {
    let chars: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '#' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        let two: String = chars[i..chars.len().min(i + 2)].iter().collect();
        let op2 = match two.as_str() {
            "==" => Some("=="),
            "!=" => Some("!="),
            ">=" => Some(">="),
            "<=" => Some("<="),
            "=~" => Some("=~"),
            "!~" => Some("!~"),
            _ => None,
        };
        if let Some(op) = op2 {
            out.push(Tok::Op(op));
            i += 2;
            continue;
        }
        match c {
            '(' => out.push(Tok::LParen),
            ')' => out.push(Tok::RParen),
            '{' => out.push(Tok::LBrace),
            '}' => out.push(Tok::RBrace),
            ',' => out.push(Tok::Comma),
            '+' => out.push(Tok::Op("+")),
            '-' => out.push(Tok::Op("-")),
            '*' => out.push(Tok::Op("*")),
            '/' => out.push(Tok::Op("/")),
            '%' => out.push(Tok::Op("%")),
            '^' => out.push(Tok::Op("^")),
            '>' => out.push(Tok::Op(">")),
            '<' => out.push(Tok::Op("<")),
            '=' => out.push(Tok::Op("=")),
            '[' => {
                let end = chars[i..]
                    .iter()
                    .position(|&c| c == ']')
                    .ok_or_else(|| ParseError("a [ without its ]".into()))?;
                let inner: String = chars[i + 1..i + end].iter().collect();
                if inner.contains(':') {
                    return err("subqueries ([5m:1m]) aren't supported");
                }
                out.push(Tok::Duration(parse_duration(&inner)?));
                i += end + 1;
                continue;
            }
            '"' | '\'' | '`' => {
                let quote = c;
                let mut s = String::new();
                i += 1;
                loop {
                    let Some(&ch) = chars.get(i) else {
                        return err("a string without its closing quote");
                    };
                    i += 1;
                    if ch == quote {
                        break;
                    }
                    if ch == '\\' && quote != '`' {
                        let Some(&e) = chars.get(i) else {
                            return err("a string without its closing quote");
                        };
                        i += 1;
                        s.push(match e {
                            'n' => '\n',
                            't' => '\t',
                            other => other,
                        });
                    } else {
                        s.push(ch);
                    }
                }
                out.push(Tok::Str(s));
                continue;
            }
            c if c.is_ascii_digit()
                || (c == '.' && chars.get(i + 1).is_some_and(char::is_ascii_digit)) =>
            {
                let start = i;
                while i < chars.len()
                    && (chars[i].is_ascii_alphanumeric() || chars[i] == '.' || chars[i] == '_')
                {
                    // An exponent's sign: 1e-3.
                    if (chars[i] == 'e' || chars[i] == 'E')
                        && matches!(chars.get(i + 1), Some('+') | Some('-'))
                    {
                        i += 1;
                    }
                    i += 1;
                }
                let text: String = chars[start..i].iter().collect::<String>().replace('_', "");
                let n = if let Some(hex) = text.strip_prefix("0x") {
                    i64::from_str_radix(hex, 16).ok().map(|n| n as f64)
                } else {
                    text.parse::<f64>().ok()
                };
                match n {
                    Some(n) => out.push(Tok::Number(n)),
                    None => return err(format!("\"{text}\" isn't a number")),
                }
                continue;
            }
            c if c.is_ascii_alphabetic() || c == '_' || c == ':' => {
                let start = i;
                while i < chars.len()
                    && (chars[i].is_ascii_alphanumeric() || chars[i] == '_' || chars[i] == ':')
                {
                    i += 1;
                }
                let word: String = chars[start..i].iter().collect();
                match word.to_ascii_lowercase().as_str() {
                    "inf" => out.push(Tok::Number(f64::INFINITY)),
                    "nan" => out.push(Tok::Number(f64::NAN)),
                    _ => out.push(Tok::Ident(word)),
                }
                continue;
            }
            other => return err(format!("unexpected \"{other}\"")),
        }
        i += 1;
    }
    Ok(out)
}

// ---- Parser ------------------------------------------------------------------------------------

const RANGE_FUNCS: &[&str] = &[
    "rate",
    "irate",
    "increase",
    "delta",
    "idelta",
    "avg_over_time",
    "min_over_time",
    "max_over_time",
    "sum_over_time",
    "count_over_time",
    "last_over_time",
];

const FUNCS: &[&str] = &[
    "histogram_quantile",
    "time",
    "abs",
    "ceil",
    "floor",
    "round",
    "clamp_min",
    "clamp_max",
    "scalar",
    "vector",
    "absent",
];

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
}

fn agg_op(word: &str) -> Option<AggOp> {
    Some(match word {
        "sum" => AggOp::Sum,
        "avg" => AggOp::Avg,
        "min" => AggOp::Min,
        "max" => AggOp::Max,
        "count" => AggOp::Count,
        "topk" => AggOp::Topk,
        "bottomk" => AggOp::Bottomk,
        _ => return None,
    })
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    fn next(&mut self) -> Option<Tok> {
        let t = self.toks.get(self.pos).cloned();
        self.pos += 1;
        t
    }

    fn expect(&mut self, want: Tok, what: &str) -> Result<(), ParseError> {
        match self.next() {
            Some(t) if t == want => Ok(()),
            Some(t) => err(format!("expected {what}, found {t:?}")),
            None => err(format!("expected {what} at the end")),
        }
    }

    fn peek_word(&self, w: &str) -> bool {
        matches!(self.peek(), Some(Tok::Ident(x)) if x.eq_ignore_ascii_case(w))
    }

    fn binop(&self) -> Option<BinOp> {
        Some(match self.peek()? {
            Tok::Op("+") => BinOp::Add,
            Tok::Op("-") => BinOp::Sub,
            Tok::Op("*") => BinOp::Mul,
            Tok::Op("/") => BinOp::Div,
            Tok::Op("%") => BinOp::Mod,
            Tok::Op("^") => BinOp::Pow,
            Tok::Op("==") => BinOp::Eq,
            Tok::Op("!=") => BinOp::Ne,
            Tok::Op(">") => BinOp::Gt,
            Tok::Op("<") => BinOp::Lt,
            Tok::Op(">=") => BinOp::Ge,
            Tok::Op("<=") => BinOp::Le,
            Tok::Ident(w) if w == "and" => BinOp::And,
            Tok::Ident(w) if w == "or" => BinOp::Or,
            Tok::Ident(w) if w == "unless" => BinOp::Unless,
            _ => return None,
        })
    }

    fn expr(&mut self, min_prec: u8) -> Result<Expr, ParseError> {
        let mut lhs = self.unary()?;
        while let Some(op) = self.binop() {
            let prec = op.precedence();
            if prec < min_prec {
                break;
            }
            self.next();
            let mut bool_mod = false;
            if self.peek_word("bool") {
                if !op.is_comparison() {
                    return err("bool goes only after a comparison");
                }
                self.next();
                bool_mod = true;
            }
            let mut matching = None;
            for (word, on) in [("on", true), ("ignoring", false)] {
                if self.peek_word(word) {
                    self.next();
                    matching = Some((on, self.label_list()?));
                }
            }
            if self.peek_word("group_left") || self.peek_word("group_right") {
                return err("group_left and group_right aren't supported");
            }
            // ^ is right-associative; the rest are left-associative.
            let next_min = if op == BinOp::Pow { prec } else { prec + 1 };
            let rhs = self.expr(next_min)?;
            lhs = Expr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
                bool_mod,
                matching,
            };
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> Result<Expr, ParseError> {
        match self.peek() {
            Some(Tok::Op("-")) => {
                self.next();
                // -2^2 is -(2^2).
                let e = self.expr(BinOp::Pow.precedence())?;
                Ok(match e {
                    Expr::Number(n) => Expr::Number(-n),
                    e => Expr::Neg(Box::new(e)),
                })
            }
            Some(Tok::Op("+")) => {
                self.next();
                self.expr(BinOp::Pow.precedence())
            }
            _ => self.primary(),
        }
    }

    fn label_list(&mut self) -> Result<Vec<String>, ParseError> {
        self.expect(Tok::LParen, "(")?;
        let mut out = Vec::new();
        loop {
            match self.next() {
                Some(Tok::RParen) => break,
                Some(Tok::Ident(l)) => {
                    out.push(l);
                    match self.next() {
                        Some(Tok::Comma) => {}
                        Some(Tok::RParen) => break,
                        _ => return err("expected , or ) in a label list"),
                    }
                }
                _ => return err("expected a label name"),
            }
        }
        Ok(out)
    }

    fn grouping(&mut self) -> Result<Option<Grouping>, ParseError> {
        if self.peek_word("by") {
            self.next();
            return Ok(Some(Grouping::By(self.label_list()?)));
        }
        if self.peek_word("without") {
            self.next();
            return Ok(Some(Grouping::Without(self.label_list()?)));
        }
        Ok(None)
    }

    fn matchers(&mut self) -> Result<Vec<Matcher>, ParseError> {
        self.expect(Tok::LBrace, "{")?;
        let mut out = Vec::new();
        loop {
            let label = match self.next() {
                Some(Tok::RBrace) => break,
                Some(Tok::Ident(l)) => l,
                _ => return err("expected a label name in { }"),
            };
            let op = match self.next() {
                Some(Tok::Op("=")) => "=",
                Some(Tok::Op("!=")) => "!=",
                Some(Tok::Op("=~")) => "=~",
                Some(Tok::Op("!~")) => "!~",
                _ => return err(format!("expected =, !=, =~ or !~ after {label}")),
            };
            let Some(Tok::Str(value)) = self.next() else {
                return err(format!("expected a quoted value for {label}"));
            };
            let re = || {
                Regex::new(&format!("^(?:{value})$"))
                    .map_err(|e| ParseError(format!("{label}: {e}")))
            };
            let op = match op {
                "=" => MatchOp::Eq,
                "!=" => MatchOp::Ne,
                "=~" => MatchOp::Re(re()?),
                _ => MatchOp::NotRe(re()?),
            };
            out.push(Matcher { label, op, value });
            match self.next() {
                Some(Tok::Comma) => {}
                Some(Tok::RBrace) => break,
                _ => return err("expected , or } in a selector"),
            }
        }
        Ok(out)
    }

    fn range(&mut self) -> Option<f64> {
        if let Some(Tok::Duration(d)) = self.peek() {
            let d = *d;
            self.next();
            return Some(d);
        }
        None
    }

    fn primary(&mut self) -> Result<Expr, ParseError> {
        match self.next() {
            Some(Tok::Number(n)) => Ok(Expr::Number(n)),
            Some(Tok::Str(_)) => err("strings aren't values here"),
            Some(Tok::LParen) => {
                let e = self.expr(0)?;
                self.expect(Tok::RParen, ")")?;
                if self.range().is_some() {
                    return err("subqueries aren't supported");
                }
                Ok(e)
            }
            Some(Tok::LBrace) => {
                self.pos -= 1;
                let matchers = self.matchers()?;
                if !matchers.iter().any(|m| match &m.op {
                    MatchOp::Eq => !m.value.is_empty(),
                    MatchOp::Re(r) => !r.is_match(""),
                    _ => false,
                }) {
                    return err("a selector needs a name or a matcher that isn't empty");
                }
                let range = self.range();
                Ok(Expr::Selector(Selector { matchers, range }))
            }
            Some(Tok::Ident(word)) => {
                let lower = word.to_ascii_lowercase();
                if let Some(op) = agg_op(&lower)
                    && matches!(self.peek(), Some(Tok::LParen))
                        | self.peek_word("by")
                        | self.peek_word("without")
                {
                    return self.aggregation(op);
                }
                if matches!(self.peek(), Some(Tok::LParen)) {
                    if !RANGE_FUNCS.contains(&lower.as_str()) && !FUNCS.contains(&lower.as_str()) {
                        return err(format!("{word}() isn't a supported function"));
                    }
                    self.next();
                    let mut args = Vec::new();
                    if !matches!(self.peek(), Some(Tok::RParen)) {
                        loop {
                            args.push(self.expr(0)?);
                            match self.next() {
                                Some(Tok::Comma) => {}
                                Some(Tok::RParen) => break,
                                _ => return err(format!("expected , or ) in {word}()")),
                            }
                        }
                    } else {
                        self.next();
                    }
                    check_call(&lower, &args)?;
                    return Ok(Expr::Call(lower, args));
                }
                if ["by", "without", "on", "ignoring", "bool", "offset"].contains(&lower.as_str()) {
                    return err(format!("unexpected {word}"));
                }
                let mut matchers = vec![Matcher {
                    label: "__name__".into(),
                    op: MatchOp::Eq,
                    value: word,
                }];
                if matches!(self.peek(), Some(Tok::LBrace)) {
                    matchers.extend(self.matchers()?);
                }
                let range = self.range();
                if self.peek_word("offset")
                    || matches!(self.peek(), Some(Tok::Ident(w)) if w == "@")
                {
                    return err("offset isn't supported");
                }
                Ok(Expr::Selector(Selector { matchers, range }))
            }
            Some(t) => err(format!("unexpected {t:?}")),
            None => err("the query ends too soon"),
        }
    }

    fn aggregation(&mut self, op: AggOp) -> Result<Expr, ParseError> {
        let mut grouping = self.grouping()?;
        self.expect(Tok::LParen, "(")?;
        let mut param = None;
        let first = self.expr(0)?;
        let expr = if matches!(op, AggOp::Topk | AggOp::Bottomk) {
            self.expect(Tok::Comma, ", after topk's count")?;
            param = Some(Box::new(first));
            self.expr(0)?
        } else {
            first
        };
        self.expect(Tok::RParen, ")")?;
        if grouping.is_none() {
            grouping = self.grouping()?;
        }
        if returns_range(&expr) {
            return err("aggregations need an instant vector, not a range like [5m]");
        }
        Ok(Expr::Agg {
            op,
            grouping,
            param,
            expr: Box::new(expr),
        })
    }
}

fn returns_range(e: &Expr) -> bool {
    matches!(e, Expr::Selector(Selector { range: Some(_), .. }))
}

fn check_call(name: &str, args: &[Expr]) -> Result<(), ParseError> {
    let n = |want: usize| {
        if args.len() == want {
            Ok(())
        } else {
            err(format!("{name}() takes {want} argument(s)"))
        }
    };
    if RANGE_FUNCS.contains(&name) {
        n(1)?;
        if !returns_range(&args[0]) {
            return err(format!("{name}() needs a range, like {name}(x[5m])"));
        }
        return Ok(());
    }
    match name {
        "time" => n(0),
        "histogram_quantile" | "clamp_min" | "clamp_max" => n(2),
        "round" => {
            if args.len() == 1 || args.len() == 2 {
                Ok(())
            } else {
                err("round() takes 1 or 2 arguments")
            }
        }
        _ => n(1),
    }?;
    if args.iter().any(returns_range) {
        return err(format!("{name}() needs an instant vector, not a range"));
    }
    Ok(())
}

pub fn parse(src: &str) -> Result<Expr, ParseError> {
    let toks = lex(src)?;
    if toks.is_empty() {
        return err("the query is empty");
    }
    let mut p = Parser { toks, pos: 0 };
    let e = p.expr(0)?;
    if let Some(t) = p.peek() {
        return err(format!("unexpected {t:?} after the query"));
    }
    if returns_range(&e) {
        return err("a range like [5m] needs a function around it, e.g. rate(x[5m])");
    }
    Ok(e)
}

// ---- Evaluation --------------------------------------------------------------------------------

/// One series' samples, `(unix seconds, value)` in time order.
#[derive(Debug, Clone, Default)]
pub struct Series {
    pub labels: Labels,
    pub points: Vec<(f64, f64)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    pub labels: Labels,
    pub value: f64,
}

#[derive(Debug, Clone)]
pub enum Value {
    Scalar(f64),
    Vector(Vec<Sample>),
}

/// The samples within `(t - window, t]`.
fn window_points(points: &[(f64, f64)], t: f64, window: f64) -> &[(f64, f64)] {
    let start = points.partition_point(|p| p.0 <= t - window);
    let end = points.partition_point(|p| p.0 <= t);
    &points[start..end.max(start)]
}

fn without_name(mut l: Labels) -> Labels {
    l.remove("__name__");
    l
}

fn signature(l: &Labels, matching: &Option<(bool, Vec<String>)>) -> Vec<(String, String)> {
    match matching {
        Some((true, on)) => l
            .iter()
            .filter(|(k, _)| on.contains(k))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
        Some((false, ignoring)) => l
            .iter()
            .filter(|(k, _)| *k != "__name__" && !ignoring.contains(k))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
        None => l
            .iter()
            .filter(|(k, _)| *k != "__name__")
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
    }
}

fn increase_of(points: &[(f64, f64)]) -> f64 {
    let mut inc = 0.0;
    for w in points.windows(2) {
        let (prev, cur) = (w[0].1, w[1].1);
        // A counter that went down was reset: it counted from zero again.
        inc += if cur < prev { cur } else { cur - prev };
    }
    inc
}

fn range_func(name: &str, points: &[(f64, f64)], range: f64) -> Option<f64> {
    let first = points.first()?;
    let last = points.last()?;
    let span = last.0 - first.0;
    Some(match name {
        "rate" | "increase" | "delta" => {
            if points.len() < 2 || span <= 0.0 {
                return None;
            }
            let change = if name == "delta" {
                last.1 - first.1
            } else {
                increase_of(points)
            };
            let per_sec = change / span;
            if name == "rate" {
                per_sec
            } else {
                per_sec * range
            }
        }
        "irate" | "idelta" => {
            if points.len() < 2 {
                return None;
            }
            let a = points[points.len() - 2];
            let change = if name == "irate" && last.1 < a.1 {
                last.1
            } else {
                last.1 - a.1
            };
            if name == "irate" {
                let dt = last.0 - a.0;
                if dt <= 0.0 {
                    return None;
                }
                change / dt
            } else {
                change
            }
        }
        "avg_over_time" => points.iter().map(|p| p.1).sum::<f64>() / points.len() as f64,
        "min_over_time" => points.iter().map(|p| p.1).fold(f64::INFINITY, f64::min),
        "max_over_time" => points.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max),
        "sum_over_time" => points.iter().map(|p| p.1).sum(),
        "count_over_time" => points.len() as f64,
        "last_over_time" => last.1,
        _ => return None,
    })
}

/// Prometheus' bucket interpolation over `(upper bound, cumulative count)`.
fn bucket_quantile(q: f64, mut buckets: Vec<(f64, f64)>) -> f64 {
    if q < 0.0 {
        return f64::NEG_INFINITY;
    }
    if q > 1.0 {
        return f64::INFINITY;
    }
    buckets.sort_by(|a, b| a.0.total_cmp(&b.0));
    if buckets.len() < 2 || buckets.last().is_none_or(|b| b.0 != f64::INFINITY) {
        return f64::NAN;
    }
    // Counts read at slightly different moments can dip; keep them rising.
    for i in 1..buckets.len() {
        if buckets[i].1 < buckets[i - 1].1 {
            buckets[i].1 = buckets[i - 1].1;
        }
    }
    let total = buckets[buckets.len() - 1].1;
    if total <= 0.0 {
        return f64::NAN;
    }
    let rank = q * total;
    let i = buckets.partition_point(|b| b.1 < rank);
    if i == buckets.len() - 1 {
        return buckets[buckets.len() - 2].0;
    }
    if i == 0 && buckets[0].0 <= 0.0 {
        return buckets[0].0;
    }
    let (lower, below) = if i == 0 {
        (0.0, 0.0)
    } else {
        (buckets[i - 1].0, buckets[i - 1].1)
    };
    let (upper, count) = buckets[i];
    if count == below {
        return upper;
    }
    lower + (upper - lower) * (rank - below) / (count - below)
}

pub struct Eval<'a> {
    pub series: &'a [Series],
    pub t: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EvalError(pub String);

impl Eval<'_> {
    fn vector(&self, e: &Expr) -> Result<Vec<Sample>, EvalError> {
        match self.eval(e)? {
            Value::Vector(v) => Ok(v),
            Value::Scalar(_) => Err(EvalError("expected a vector, got a number".into())),
        }
    }

    fn scalar(&self, e: &Expr) -> Result<f64, EvalError> {
        match self.eval(e)? {
            Value::Scalar(s) => Ok(s),
            Value::Vector(_) => Err(EvalError("expected a number, got a vector".into())),
        }
    }

    fn select(&self, s: &Selector) -> Vec<(&Series, &[(f64, f64)])> {
        let window = s.range.unwrap_or(LOOKBACK);
        self.series
            .iter()
            .filter(|x| s.matches(&x.labels))
            .map(|x| (x, window_points(&x.points, self.t, window)))
            .filter(|(_, p)| !p.is_empty())
            .collect()
    }

    pub fn eval(&self, e: &Expr) -> Result<Value, EvalError> {
        Ok(match e {
            Expr::Number(n) => Value::Scalar(*n),
            Expr::Selector(s) => {
                if s.range.is_some() {
                    return Err(EvalError("a range needs a function around it".into()));
                }
                Value::Vector(
                    self.select(s)
                        .into_iter()
                        .filter_map(|(x, p)| {
                            p.last().map(|last| Sample {
                                labels: x.labels.clone(),
                                value: last.1,
                            })
                        })
                        .collect(),
                )
            }
            Expr::Neg(e) => match self.eval(e)? {
                Value::Scalar(s) => Value::Scalar(-s),
                Value::Vector(v) => Value::Vector(
                    v.into_iter()
                        .map(|s| Sample {
                            labels: without_name(s.labels),
                            value: -s.value,
                        })
                        .collect(),
                ),
            },
            Expr::Call(name, args) => self.call(name, args)?,
            Expr::Agg {
                op,
                grouping,
                param,
                expr,
            } => self.aggregate(*op, grouping, param.as_deref(), expr)?,
            Expr::Binary {
                op,
                lhs,
                rhs,
                bool_mod,
                matching,
            } => self.binary(*op, lhs, rhs, *bool_mod, matching)?,
        })
    }

    fn call(&self, name: &str, args: &[Expr]) -> Result<Value, EvalError> {
        if RANGE_FUNCS.contains(&name) {
            let Expr::Selector(s) = &args[0] else {
                return Err(EvalError(format!("{name}() needs a range")));
            };
            let range = s.range.unwrap_or(LOOKBACK);
            return Ok(Value::Vector(
                self.select(s)
                    .into_iter()
                    .filter_map(|(x, p)| {
                        range_func(name, p, range).map(|value| Sample {
                            labels: without_name(x.labels.clone()),
                            value,
                        })
                    })
                    .collect(),
            ));
        }
        let map = |f: &dyn Fn(f64) -> f64| -> Result<Value, EvalError> {
            Ok(Value::Vector(
                self.vector(&args[0])?
                    .into_iter()
                    .map(|s| Sample {
                        labels: without_name(s.labels),
                        value: f(s.value),
                    })
                    .collect(),
            ))
        };
        match name {
            "time" => Ok(Value::Scalar(self.t)),
            "abs" => map(&f64::abs),
            "ceil" => map(&f64::ceil),
            "floor" => map(&f64::floor),
            "round" => {
                let to = match args.get(1) {
                    Some(a) => self.scalar(a)?,
                    None => 1.0,
                };
                map(&|v| (v / to).round() * to)
            }
            "clamp_min" => {
                let m = self.scalar(&args[1])?;
                map(&|v| v.max(m))
            }
            "clamp_max" => {
                let m = self.scalar(&args[1])?;
                map(&|v| v.min(m))
            }
            "scalar" => {
                let v = self.vector(&args[0])?;
                Ok(Value::Scalar(if v.len() == 1 {
                    v[0].value
                } else {
                    f64::NAN
                }))
            }
            "vector" => Ok(Value::Vector(vec![Sample {
                labels: Labels::new(),
                value: self.scalar(&args[0])?,
            }])),
            "absent" => {
                let v = self.vector(&args[0])?;
                Ok(Value::Vector(if v.is_empty() {
                    vec![Sample {
                        labels: Labels::new(),
                        value: 1.0,
                    }]
                } else {
                    Vec::new()
                }))
            }
            "histogram_quantile" => {
                let q = self.scalar(&args[0])?;
                let mut groups: BTreeMap<Labels, Vec<(f64, f64)>> = BTreeMap::new();
                for s in self.vector(&args[1])? {
                    let mut l = without_name(s.labels);
                    let Some(le) = l.remove("le") else { continue };
                    let bound = if le == "+Inf" {
                        f64::INFINITY
                    } else {
                        match le.parse::<f64>() {
                            Ok(b) => b,
                            Err(_) => continue,
                        }
                    };
                    groups.entry(l).or_default().push((bound, s.value));
                }
                Ok(Value::Vector(
                    groups
                        .into_iter()
                        .map(|(labels, b)| Sample {
                            labels,
                            value: bucket_quantile(q, b),
                        })
                        .collect(),
                ))
            }
            other => Err(EvalError(format!("{other}() isn't supported"))),
        }
    }

    fn aggregate(
        &self,
        op: AggOp,
        grouping: &Option<Grouping>,
        param: Option<&Expr>,
        expr: &Expr,
    ) -> Result<Value, EvalError> {
        let input = self.vector(expr)?;
        let key = |l: &Labels| -> Labels {
            match grouping {
                Some(Grouping::By(by)) => l
                    .iter()
                    .filter(|(k, _)| by.contains(k))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect(),
                Some(Grouping::Without(w)) => l
                    .iter()
                    .filter(|(k, _)| *k != "__name__" && !w.contains(k))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect(),
                None => Labels::new(),
            }
        };
        let mut groups: BTreeMap<Labels, Vec<Sample>> = BTreeMap::new();
        for s in input {
            groups.entry(key(&s.labels)).or_default().push(s);
        }
        if matches!(op, AggOp::Topk | AggOp::Bottomk) {
            let k = match param {
                Some(p) => self.scalar(p)?,
                None => 1.0,
            };
            let k = if k.is_finite() && k > 0.0 {
                k as usize
            } else {
                0
            };
            let mut out = Vec::new();
            for (_, mut g) in groups {
                g.sort_by(|a, b| {
                    let o = a.value.total_cmp(&b.value);
                    if op == AggOp::Topk { o.reverse() } else { o }
                });
                out.extend(g.into_iter().take(k));
            }
            return Ok(Value::Vector(out));
        }
        Ok(Value::Vector(
            groups
                .into_iter()
                .map(|(labels, g)| {
                    let vals = g.iter().map(|s| s.value);
                    let value = match op {
                        AggOp::Sum => vals.sum(),
                        AggOp::Avg => vals.sum::<f64>() / g.len() as f64,
                        AggOp::Min => vals.fold(f64::INFINITY, f64::min),
                        AggOp::Max => vals.fold(f64::NEG_INFINITY, f64::max),
                        AggOp::Count => g.len() as f64,
                        AggOp::Topk | AggOp::Bottomk => unreachable!("handled above"),
                    };
                    Sample { labels, value }
                })
                .collect(),
        ))
    }

    fn binary(
        &self,
        op: BinOp,
        lhs: &Expr,
        rhs: &Expr,
        bool_mod: bool,
        matching: &Option<(bool, Vec<String>)>,
    ) -> Result<Value, EvalError> {
        let (l, r) = (self.eval(lhs)?, self.eval(rhs)?);
        if op.is_set() {
            let (Value::Vector(l), Value::Vector(r)) = (l, r) else {
                return Err(EvalError("and, or and unless work on vectors".into()));
            };
            let rs: std::collections::BTreeSet<_> =
                r.iter().map(|s| signature(&s.labels, matching)).collect();
            return Ok(Value::Vector(match op {
                BinOp::And => l
                    .into_iter()
                    .filter(|s| rs.contains(&signature(&s.labels, matching)))
                    .collect(),
                BinOp::Unless => l
                    .into_iter()
                    .filter(|s| !rs.contains(&signature(&s.labels, matching)))
                    .collect(),
                _ => {
                    let ls: std::collections::BTreeSet<_> =
                        l.iter().map(|s| signature(&s.labels, matching)).collect();
                    let mut out = l;
                    out.extend(
                        r.into_iter()
                            .filter(|s| !ls.contains(&signature(&s.labels, matching))),
                    );
                    out
                }
            }));
        }
        let filter = op.is_comparison() && !bool_mod;
        // A comparison keeps the left-hand sample as it is; anything else drops the name.
        let out_labels = |l: Labels| if filter { l } else { without_name(l) };
        let result = |a: f64, b: f64, keep: f64| -> Option<f64> {
            let v = op.apply(a, b);
            if op.is_comparison() {
                if bool_mod {
                    Some(v)
                } else if v == 1.0 {
                    Some(keep)
                } else {
                    None
                }
            } else {
                Some(v)
            }
        };
        Ok(match (l, r) {
            (Value::Scalar(a), Value::Scalar(b)) => Value::Scalar(op.apply(a, b)),
            (Value::Vector(v), Value::Scalar(b)) => Value::Vector(
                v.into_iter()
                    .filter_map(|s| {
                        result(s.value, b, s.value).map(|value| Sample {
                            labels: out_labels(s.labels),
                            value,
                        })
                    })
                    .collect(),
            ),
            (Value::Scalar(a), Value::Vector(v)) => Value::Vector(
                v.into_iter()
                    .filter_map(|s| {
                        result(a, s.value, s.value).map(|value| Sample {
                            labels: out_labels(s.labels),
                            value,
                        })
                    })
                    .collect(),
            ),
            (Value::Vector(l), Value::Vector(r)) => {
                let mut right: BTreeMap<Vec<(String, String)>, f64> = BTreeMap::new();
                for s in r {
                    let sig = signature(&s.labels, matching);
                    if right.insert(sig, s.value).is_some() {
                        return Err(EvalError(
                            "many series on the right match one on the left; aggregate them first"
                                .into(),
                        ));
                    }
                }
                let mut out = Vec::new();
                for s in l {
                    let Some(&b) = right.get(&signature(&s.labels, matching)) else {
                        continue;
                    };
                    if let Some(value) = result(s.value, b, s.value) {
                        let labels = match matching {
                            // on(...) keeps only those labels, as Prometheus does.
                            Some((true, on)) if !filter => s
                                .labels
                                .into_iter()
                                .filter(|(k, _)| on.contains(k))
                                .collect(),
                            _ => out_labels(s.labels),
                        };
                        out.push(Sample { labels, value });
                    }
                }
                Value::Vector(out)
            }
        })
    }
}

/// A number as the Prometheus API writes it.
pub fn format_value(v: f64) -> String {
    if v.is_nan() {
        "NaN".into()
    } else if v == f64::INFINITY {
        "+Inf".into()
    } else if v == f64::NEG_INFINITY {
        "-Inf".into()
    } else {
        format!("{v}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(pairs: &[(&str, &str)]) -> Labels {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    fn series(name: &str, pairs: &[(&str, &str)], points: &[(f64, f64)]) -> Series {
        let mut l = labels(pairs);
        l.insert("__name__".into(), name.into());
        Series {
            labels: l,
            points: points.to_vec(),
        }
    }

    fn at(data: &[Series], t: f64, q: &str) -> Value {
        let e = parse(q).unwrap_or_else(|e| panic!("{q}: {e}"));
        Eval { series: data, t }.eval(&e).unwrap()
    }

    fn values(v: Value) -> Vec<f64> {
        match v {
            Value::Scalar(s) => vec![s],
            Value::Vector(v) => v.into_iter().map(|s| s.value).collect(),
        }
    }

    #[test]
    fn parses_what_floor_uses() {
        for q in [
            r#"sum(rate(node_network_receive_bytes_total{device!~"lo|veth.*|docker.*"}[5m])) * 8 / 1e6"#,
            r#"histogram_quantile(0.99, sum by (le)(rate(floor_http_request_duration_seconds_bucket[5m]))) * 1000"#,
            r#"100 * (1 - avg(rate(node_cpu_seconds_total{mode="idle"}[5m])))"#,
            r#"max by (device)(1 - node_filesystem_avail_bytes{fstype=~"ext4|xfs|btrfs"} / node_filesystem_size_bytes{fstype=~"ext4|xfs|btrfs"}) > 0.8"#,
            "time() - floor_backup_last_success_timestamp_seconds > 93600",
            "floor_whatsapp_number_connected == 0",
            "count(node_cpu_seconds_total{mode=\"idle\"})",
            "sum without (instance) (x) or vector(0)",
            "topk(3, x)",
            "{__name__=~\"floor_.*\"}",
        ] {
            parse(q).unwrap_or_else(|e| panic!("{q}: {e}"));
        }
        for bad in [
            "rate(x)",
            "x[5m]",
            "sum(",
            "x offset 5m",
            "x{a=}",
            "nope(x)",
            "rate(x[5m:1m])",
            "a * on(b) group_left c",
            "",
        ] {
            assert!(parse(bad).is_err(), "{bad} should be refused");
        }
    }

    #[test]
    fn rates_and_resets() {
        // A counter at 10/s that restarts halfway.
        let data = [series(
            "req_total",
            &[("route", "/a")],
            &[
                (0.0, 0.0),
                (30.0, 300.0),
                (60.0, 600.0),
                (90.0, 300.0),
                (120.0, 600.0),
            ],
        )];
        assert_eq!(values(at(&data, 120.0, "rate(req_total[5m])")), vec![10.0]);
        assert_eq!(values(at(&data, 120.0, "irate(req_total[5m])")), vec![10.0]);
        assert_eq!(
            values(at(&data, 120.0, "increase(req_total[2m])")),
            vec![1200.0]
        );
        // The latest sample, and nothing once it is older than the lookback.
        assert_eq!(values(at(&data, 120.0, "req_total")), vec![600.0]);
        assert!(values(at(&data, 500.0, "req_total")).is_empty());
    }

    #[test]
    fn aggregations_and_matching() {
        let data = [
            series("cpu", &[("cpu", "0"), ("mode", "idle")], &[(0.0, 1.0)]),
            series("cpu", &[("cpu", "1"), ("mode", "idle")], &[(0.0, 3.0)]),
            series("cpu", &[("cpu", "0"), ("mode", "user")], &[(0.0, 5.0)]),
            series("avail", &[("device", "sda")], &[(0.0, 20.0)]),
            series("size", &[("device", "sda")], &[(0.0, 100.0)]),
        ];
        assert_eq!(
            values(at(&data, 10.0, r#"count(cpu{mode="idle"})"#)),
            vec![2.0]
        );
        assert_eq!(
            values(at(&data, 10.0, "sum by (mode)(cpu)")),
            vec![4.0, 5.0]
        );
        assert_eq!(values(at(&data, 10.0, "max(cpu)")), vec![5.0]);
        assert_eq!(
            values(at(&data, 10.0, "avg without (cpu)(cpu)")),
            vec![2.0, 5.0]
        );
        assert_eq!(values(at(&data, 10.0, "1 - avail / size")), vec![0.8]);
        assert_eq!(
            values(at(&data, 10.0, "1 - avail / size > 0.9")),
            Vec::<f64>::new()
        );
        assert_eq!(
            values(at(&data, 10.0, "1 - avail / size > bool 0.9")),
            vec![0.0]
        );
        assert_eq!(values(at(&data, 10.0, "topk(1, cpu)")), vec![5.0]);
        assert_eq!(values(at(&data, 10.0, "2 ^ 3 ^ 2")), vec![512.0]);
        assert_eq!(values(at(&data, 10.0, "-2 ^ 2")), vec![-4.0]);
        assert_eq!(values(at(&data, 10.0, "time() - 4")), vec![6.0]);
        assert_eq!(values(at(&data, 10.0, "absent(nothing)")), vec![1.0]);
        assert_eq!(
            values(at(
                &data,
                10.0,
                "cpu{mode=\"user\"} and on(cpu) cpu{mode=\"idle\"}"
            )),
            vec![5.0]
        );
        // A comparison keeps the series' name; arithmetic drops it.
        let Value::Vector(v) = at(&data, 10.0, "cpu > 4") else {
            panic!()
        };
        assert_eq!(v[0].labels["__name__"], "cpu");
        let Value::Vector(v) = at(&data, 10.0, "cpu * 2") else {
            panic!()
        };
        assert!(!v[0].labels.contains_key("__name__"));
    }

    #[test]
    fn histogram_quantiles() {
        let b = |le: &str, n: f64| series("d_bucket", &[("le", le)], &[(0.0, n)]);
        let data = [
            b("0.1", 50.0),
            b("0.5", 90.0),
            b("1", 100.0),
            b("+Inf", 100.0),
        ];
        let q = |p: &str| {
            values(at(
                &data,
                10.0,
                &format!("histogram_quantile({p}, d_bucket)"),
            ))[0]
        };
        assert!((q("0.5") - 0.1).abs() < 1e-9);
        assert!((q("0.7") - 0.3).abs() < 1e-9);
        assert!((q("0.95") - 0.75).abs() < 1e-9);
        assert_eq!(q("1"), 1.0);
    }

    #[test]
    fn numbers_print_like_prometheus() {
        assert_eq!(format_value(1.5), "1.5");
        assert_eq!(format_value(3.0), "3");
        assert_eq!(format_value(f64::NAN), "NaN");
        assert_eq!(format_value(f64::INFINITY), "+Inf");
    }
}
