//! Filter patterns, which pick out lines when searching and for metric
//! filters. Three kinds:
//!
//! - terms: `ERROR`, `"timed out"`, `?ERROR ?WARN` (either), `-debug`
//!   (not); matched case by case, as written;
//! - JSON: `{ $.level = "error" && $.ms > 100 }`, on lines that are JSON;
//! - fields: `[ip, user, ..., status = 5*, bytes > 1000]`, on lines of
//!   words split by spaces.
//!
//! Text values take `*` for any run of characters, and `%…%` for a
//! regular expression.

use serde_json::Value;

use super::regex::Regex;

/// A filter pattern, read.
#[derive(Debug, Clone)]
pub enum Pattern {
    /// The empty pattern: every line.
    All,
    Terms {
        all: Vec<String>,
        any: Vec<String>,
        none: Vec<String>,
    },
    Json(Expr),
    Fields(Vec<Field>),
}

#[derive(Debug, Clone)]
pub enum Expr {
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
    Compare(Vec<Step>, Op, Literal),
    Is(Vec<Step>, Is),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Is {
    True,
    False,
    Null,
    Missing,
    There,
}

/// One step of a selector: `.name` or `[0]`.
#[derive(Debug, Clone)]
pub enum Step {
    Key(String),
    Index(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Debug, Clone)]
pub enum Literal {
    Number(f64),
    Text(String),
    Regex(Regex),
}

/// One field of a fields pattern.
#[derive(Debug, Clone)]
pub struct Field {
    /// Empty for `...`, which takes any number of words.
    pub name: String,
    pub rest: bool,
    pub condition: Option<(Op, Literal)>,
}

impl Pattern {
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        if text.is_empty() || text == "\"\"" {
            return Ok(Self::All);
        }
        if let Some(inner) = text.strip_prefix('{') {
            let inner = inner
                .strip_suffix('}')
                .ok_or("a JSON pattern ends with }")?;
            let tokens = lex(inner)?;
            let mut parser = ExprParser { tokens, at: 0 };
            let expr = parser.or()?;
            if parser.at < parser.tokens.len() {
                return Err(format!("unexpected {:?}", parser.tokens[parser.at]));
            }
            return Ok(Self::Json(expr));
        }
        if let Some(inner) = text.strip_prefix('[') {
            let inner = inner
                .strip_suffix(']')
                .ok_or("a fields pattern ends with ]")?;
            return fields(inner).map(Self::Fields);
        }
        let (mut all, mut any, mut none) = (Vec::new(), Vec::new(), Vec::new());
        for word in words(text) {
            if let Some(w) = word.strip_prefix('?') {
                any.push(unquote(w));
            } else if let Some(w) = word.strip_prefix('-') {
                none.push(unquote(w));
            } else {
                all.push(unquote(&word));
            }
        }
        Ok(Self::Terms { all, any, none })
    }

    pub fn matches(&self, line: &str) -> bool {
        match self {
            Self::All => true,
            Self::Terms { all, any, none } => {
                all.iter().all(|t| line.contains(t.as_str()))
                    && (any.is_empty() || any.iter().any(|t| line.contains(t.as_str())))
                    && !none.iter().any(|t| line.contains(t.as_str()))
            }
            Self::Json(expr) => match serde_json::from_str::<Value>(line.trim()) {
                Ok(value) => expr.holds(&value),
                Err(_) => false,
            },
            Self::Fields(fields) => bind(fields, line).is_some(),
        }
    }

    /// A metric filter's value for a line it matched: a number as
    /// written, or `$.path` (JSON) or `$name` (fields) taken from it.
    pub fn value(&self, line: &str, what: &str) -> Option<f64> {
        if let Ok(n) = what.trim().parse() {
            return Some(n);
        }
        let what = what.trim().strip_prefix('$')?;
        match self {
            Self::Fields(fields) => {
                let bound = bind(fields, line)?;
                let found = bound.into_iter().find(|(name, _)| name == what)?;
                found.1.parse().ok()
            }
            _ => {
                let value: Value = serde_json::from_str(line.trim()).ok()?;
                let steps = selector_steps(what)?;
                number_of(walk(&value, &steps)?)
            }
        }
    }
}

impl Expr {
    fn holds(&self, value: &Value) -> bool {
        match self {
            Expr::And(a, b) => a.holds(value) && b.holds(value),
            Expr::Or(a, b) => a.holds(value) || b.holds(value),
            Expr::Is(steps, is) => {
                let found = walk(value, steps);
                match is {
                    Is::True => found == Some(&Value::Bool(true)),
                    Is::False => found == Some(&Value::Bool(false)),
                    Is::Null => found == Some(&Value::Null),
                    Is::Missing => found.is_none(),
                    Is::There => found.is_some(),
                }
            }
            Expr::Compare(steps, op, literal) => {
                walk(value, steps).is_some_and(|found| compare(found, *op, literal))
            }
        }
    }
}

fn compare(found: &Value, op: Op, literal: &Literal) -> bool {
    match literal {
        Literal::Number(want) => {
            let Some(have) = number_of(found) else {
                return false;
            };
            ordered(have.partial_cmp(want), op)
        }
        Literal::Text(want) => {
            let have = match found {
                Value::String(s) => s.clone(),
                Value::Null | Value::Object(_) | Value::Array(_) => return false,
                other => other.to_string(),
            };
            match op {
                Op::Eq => glob(want, &have),
                Op::Ne => !glob(want, &have),
                _ => ordered(Some(have.as_str().cmp(want.as_str())), op),
            }
        }
        Literal::Regex(regex) => {
            let have = match found {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            (op == Op::Ne) != regex.is_match(&have)
        }
    }
}

fn ordered(ordering: Option<std::cmp::Ordering>, op: Op) -> bool {
    use std::cmp::Ordering::{Equal, Greater, Less};
    matches!(
        (op, ordering),
        (Op::Eq, Some(Equal))
            | (Op::Ne, Some(Less | Greater))
            | (Op::Lt, Some(Less))
            | (Op::Le, Some(Less | Equal))
            | (Op::Gt, Some(Greater))
            | (Op::Ge, Some(Greater | Equal))
    )
}

fn number_of(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

fn walk<'a>(value: &'a Value, steps: &[Step]) -> Option<&'a Value> {
    steps.iter().try_fold(value, |value, step| match step {
        Step::Key(key) => value.get(key),
        Step::Index(i) => value.get(*i),
    })
}

/// Whether `text` is `pattern`, where `*` stands for any run of
/// characters.
pub fn glob(pattern: &str, text: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == text;
    }
    let (first, last) = (parts[0], parts[parts.len() - 1]);
    if !text.starts_with(first) || text.len() < first.len() + last.len() || !text.ends_with(last) {
        return false;
    }
    let mut rest = &text[first.len()..text.len() - last.len()];
    for part in &parts[1..parts.len() - 1] {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    true
}

/// `a.b[0].c` into steps.
fn selector_steps(text: &str) -> Option<Vec<Step>> {
    let mut steps = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix('.') {
            let end = r.find(['.', '[']).unwrap_or(r.len());
            if end == 0 {
                return None;
            }
            steps.push(Step::Key(r[..end].to_owned()));
            rest = &r[end..];
        } else {
            let r = rest.strip_prefix('[')?;
            let end = r.find(']')?;
            steps.push(Step::Index(r[..end].trim().parse().ok()?));
            rest = &r[end + 1..];
        }
    }
    Some(steps)
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Selector(String),
    Op(Op),
    And,
    Or,
    Open,
    Close,
    Text(String),
    Number(f64),
    Regex(String),
    Word(String),
}

fn lex(text: &str) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        match c {
            c if c.is_whitespace() => i += 1,
            '(' => {
                out.push(Token::Open);
                i += 1;
            }
            ')' => {
                out.push(Token::Close);
                i += 1;
            }
            '&' if next == Some('&') => {
                out.push(Token::And);
                i += 2;
            }
            '|' if next == Some('|') => {
                out.push(Token::Or);
                i += 2;
            }
            '=' => {
                out.push(Token::Op(Op::Eq));
                i += if next == Some('=') { 2 } else { 1 };
            }
            '!' if next == Some('=') => {
                out.push(Token::Op(Op::Ne));
                i += 2;
            }
            '<' | '>' => {
                let or_equal = next == Some('=');
                out.push(Token::Op(match (c, or_equal) {
                    ('<', false) => Op::Lt,
                    ('<', true) => Op::Le,
                    ('>', false) => Op::Gt,
                    _ => Op::Ge,
                }));
                i += if or_equal { 2 } else { 1 };
            }
            '"' => {
                let mut s = String::new();
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    if chars[i] == '\\' && i + 1 < chars.len() {
                        i += 1;
                    }
                    s.push(chars[i]);
                    i += 1;
                }
                if i >= chars.len() {
                    return Err("a quoted value isn't closed".into());
                }
                i += 1;
                out.push(Token::Text(s));
            }
            '%' => {
                let end = chars[i + 1..]
                    .iter()
                    .position(|&c| c == '%')
                    .ok_or("a %regular expression% isn't closed")?;
                out.push(Token::Regex(chars[i + 1..i + 1 + end].iter().collect()));
                i += end + 2;
            }
            '$' => {
                let start = i + 1;
                i = start;
                while i < chars.len() && !chars[i].is_whitespace() && !"=!<>()&|".contains(chars[i])
                {
                    i += 1;
                }
                out.push(Token::Selector(chars[start..i].iter().collect()));
            }
            _ => {
                let start = i;
                while i < chars.len()
                    && !chars[i].is_whitespace()
                    && !"=!<>()&|\"".contains(chars[i])
                {
                    i += 1;
                }
                if i == start {
                    return Err(format!("unexpected '{c}'"));
                }
                let word: String = chars[start..i].iter().collect();
                out.push(match word.parse() {
                    Ok(n) => Token::Number(n),
                    Err(_) => Token::Word(word),
                });
            }
        }
    }
    Ok(out)
}

struct ExprParser {
    tokens: Vec<Token>,
    at: usize,
}

impl ExprParser {
    fn next(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.at).cloned();
        self.at += 1;
        token
    }

    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    fn or(&mut self) -> Result<Expr, String> {
        let mut left = self.and()?;
        while self.peek() == Some(&Token::Or) {
            self.at += 1;
            left = Expr::Or(Box::new(left), Box::new(self.and()?));
        }
        Ok(left)
    }

    fn and(&mut self) -> Result<Expr, String> {
        let mut left = self.unary()?;
        while self.peek() == Some(&Token::And) {
            self.at += 1;
            left = Expr::And(Box::new(left), Box::new(self.unary()?));
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Expr, String> {
        match self.next() {
            Some(Token::Open) => {
                let inner = self.or()?;
                if self.next() != Some(Token::Close) {
                    return Err("a ( isn't closed".into());
                }
                Ok(inner)
            }
            Some(Token::Selector(selector)) => {
                let steps = selector_steps(&selector)
                    .ok_or_else(|| format!("${selector} isn't a selector"))?;
                match self.next() {
                    Some(Token::Op(op)) => {
                        let literal = match self.next() {
                            Some(Token::Number(n)) => Literal::Number(n),
                            Some(Token::Text(t) | Token::Word(t)) => Literal::Text(t),
                            Some(Token::Regex(r)) => Literal::Regex(Regex::new(&r, false)?),
                            other => return Err(format!("expected a value, found {other:?}")),
                        };
                        Ok(Expr::Compare(steps, op, literal))
                    }
                    Some(Token::Word(word)) if word.eq_ignore_ascii_case("IS") => {
                        let is = match self.next() {
                            Some(Token::Word(w)) if w.eq_ignore_ascii_case("TRUE") => Is::True,
                            Some(Token::Word(w)) if w.eq_ignore_ascii_case("FALSE") => Is::False,
                            Some(Token::Word(w)) if w.eq_ignore_ascii_case("NULL") => Is::Null,
                            other => return Err(format!("IS what? found {other:?}")),
                        };
                        Ok(Expr::Is(steps, is))
                    }
                    Some(Token::Word(word)) if word.eq_ignore_ascii_case("NOT") => {
                        match self.next() {
                            Some(Token::Word(w)) if w.eq_ignore_ascii_case("EXISTS") => {
                                Ok(Expr::Is(steps, Is::Missing))
                            }
                            other => Err(format!("NOT what? found {other:?}")),
                        }
                    }
                    Some(Token::Word(word)) if word.eq_ignore_ascii_case("EXISTS") => {
                        Ok(Expr::Is(steps, Is::There))
                    }
                    other => Err(format!("expected a comparison, found {other:?}")),
                }
            }
            other => Err(format!("expected $.field or (, found {other:?}")),
        }
    }
}

/// The words of a terms pattern, a quoted phrase as one.
fn words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for c in text.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                current.push(c);
            }
            c if c.is_whitespace() && !quoted => {
                if !current.is_empty() {
                    out.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

fn unquote(word: &str) -> String {
    word.strip_prefix('"')
        .and_then(|w| w.strip_suffix('"'))
        .unwrap_or(word)
        .to_owned()
}

fn fields(text: &str) -> Result<Vec<Field>, String> {
    let mut out = Vec::new();
    for part in text.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if part == "..." {
            out.push(Field {
                name: String::new(),
                rest: true,
                condition: None,
            });
            continue;
        }
        let tokens = lex(part)?;
        let name = match tokens.first() {
            Some(Token::Word(w)) => w.clone(),
            other => return Err(format!("expected a field's name, found {other:?}")),
        };
        let condition = match (tokens.get(1), tokens.get(2)) {
            (None, _) => None,
            (Some(Token::Op(op)), Some(value)) => Some((
                *op,
                match value {
                    Token::Number(n) => Literal::Number(*n),
                    Token::Text(t) | Token::Word(t) => Literal::Text(t.clone()),
                    Token::Regex(r) => Literal::Regex(Regex::new(r, false)?),
                    other => return Err(format!("expected a value, found {other:?}")),
                },
            )),
            _ => return Err(format!("can't read the field '{part}'")),
        };
        out.push(Field {
            name,
            rest: false,
            condition,
        });
    }
    Ok(out)
}

/// A line's words, split by spaces; a "quoted" or [bracketed] run is one.
fn line_words(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut closing: Option<char> = None;
    for c in line.chars() {
        match closing {
            Some(end) if c == end => {
                closing = None;
                out.push(std::mem::take(&mut current));
            }
            Some(_) => current.push(c),
            None if c == '"' && current.is_empty() => closing = Some('"'),
            None if c == '[' && current.is_empty() => closing = Some(']'),
            None if c.is_whitespace() => {
                if !current.is_empty() {
                    out.push(std::mem::take(&mut current));
                }
            }
            None => current.push(c),
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// The line's words named by the fields, when the line matches them.
fn bind(fields: &[Field], line: &str) -> Option<Vec<(String, String)>> {
    let words = line_words(line);
    let rest = fields.iter().position(|f| f.rest);
    let pairs: Vec<(&Field, String)> = match rest {
        None => {
            if words.len() < fields.len() {
                return None;
            }
            // More words than fields: the last field takes the rest.
            let mut pairs: Vec<(&Field, String)> =
                fields.iter().zip(words.iter().cloned()).collect();
            if let Some(last) = pairs.last_mut()
                && words.len() > fields.len()
            {
                last.1 = words[fields.len() - 1..].join(" ");
            }
            pairs
        }
        Some(at) => {
            let after = fields.len() - at - 1;
            if words.len() < at + after {
                return None;
            }
            let mut pairs: Vec<(&Field, String)> =
                fields[..at].iter().zip(words.iter().cloned()).collect();
            let tail = &words[words.len() - after..];
            pairs.extend(fields[at + 1..].iter().zip(tail.iter().cloned()));
            pairs
        }
    };
    for (field, word) in &pairs {
        if let Some((op, literal)) = &field.condition
            && !compare(&Value::String(word.clone()), *op, literal)
        {
            return None;
        }
    }
    Some(
        pairs
            .into_iter()
            .map(|(field, word)| (field.name.clone(), word))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(pattern: &str, line: &str) -> bool {
        Pattern::parse(pattern).unwrap().matches(line)
    }

    #[test]
    fn terms() {
        assert!(m("", "anything"));
        assert!(m("ERROR", "an ERROR here"));
        assert!(!m("ERROR", "an error here"));
        assert!(m("ERROR timeout", "ERROR: timeout"));
        assert!(!m("ERROR timeout", "ERROR: refused"));
        assert!(m("?ERROR ?WARN", "WARN low disk"));
        assert!(!m("?ERROR ?WARN", "INFO ok"));
        assert!(m("ERROR -retry", "ERROR gave up"));
        assert!(!m("ERROR -retry", "ERROR will retry"));
        assert!(m("\"timed out\"", "the call timed out"));
        assert!(!m("\"timed out\"", "timed and out"));
    }

    #[test]
    fn json() {
        let line = r#"{"level":"error","ms":250,"user":{"id":"u-1"},"tags":["a","b"],"ok":false}"#;
        assert!(m(r#"{ $.level = "error" }"#, line));
        assert!(m(r#"{ $.level = err* }"#, line));
        assert!(m(r#"{ $.level != "info" }"#, line));
        assert!(m("{ $.ms > 100 && $.ms <= 250 }", line));
        assert!(!m("{ $.ms > 300 }", line));
        assert!(m(r#"{ $.user.id = "u-1" || $.ms < 0 }"#, line));
        assert!(m(
            r#"{ ($.ms < 0 || $.level = "error") && $.tags[1] = "b" }"#,
            line
        ));
        assert!(m("{ $.ok IS FALSE }", line));
        assert!(m("{ $.missing NOT EXISTS }", line));
        assert!(m("{ $.level = %^err% }", line));
        assert!(!m(r#"{ $.level = "error" }"#, "not json"));
        assert!(Pattern::parse("{ $.a = }").is_err());
    }

    #[test]
    fn fields_and_values() {
        let line =
            r#"127.0.0.1 - frank [10/Oct/2000:13:25:15 -0700] "GET /index.html HTTP/1.0" 404 1534"#;
        assert!(m(
            "[ip, user, username, timestamp, request, status, bytes]",
            line
        ));
        assert!(m("[ip, ..., status = 404, bytes]", line));
        assert!(m("[ip, ..., status = 4*, bytes > 1000]", line));
        assert!(!m("[ip, ..., status = 2*, bytes]", line));
        let pattern = Pattern::parse("[ip, ..., status, bytes]").unwrap();
        assert_eq!(pattern.value(line, "$bytes"), Some(1534.0));
        assert_eq!(pattern.value(line, "1"), Some(1.0));
        let json = Pattern::parse("{ $.ms > 0 }").unwrap();
        assert_eq!(json.value(r#"{"ms": 12.5}"#, "$.ms"), Some(12.5));
    }

    #[test]
    fn globs() {
        assert!(glob("a*c", "abbc"));
        assert!(glob("*", ""));
        assert!(glob("a*b*c", "a-b-c"));
        assert!(!glob("a*b*c", "a-c-b"));
        assert!(!glob("ab*ba", "aba"));
    }
}
