//! Queries over lines, a useful part of the Logs Insights language:
//!
//! ```text
//! fields @timestamp, @message, level
//! | filter level = "error" and ms > 100 or @message like /timeout/
//! | stats count(*) as errors, avg(ms) by bin(1m), level
//! | sort errors desc
//! | limit 20
//! ```
//!
//! Commands: `fields` (with `as`), `display`, `filter` (`and`, `or`,
//! `not`, comparisons, `like`, `=~`, `in`, `ispresent`, `isempty`), `stats`
//! (`count`, `count_distinct`, `sum`, `avg`, `min`, `max`, by fields and
//! `bin(…)`), `sort` and `limit`. A line that's JSON has its fields found,
//! `a.b` for nested ones.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use super::regex::Regex;

/// One line as a query sees it: its fields.
pub type Row = Map<String, Value>;

/// A query, read.
#[derive(Debug, Clone)]
pub struct Query {
    commands: Vec<Command>,
}

#[derive(Debug, Clone)]
enum Command {
    Fields(Vec<(Expr, String)>),
    Display(Vec<String>),
    Filter(Cond),
    Stats {
        aggregates: Vec<(Aggregate, String)>,
        by: Vec<(Expr, String)>,
    },
    Sort(Vec<(String, bool)>),
    Limit(usize),
}

#[derive(Debug, Clone)]
enum Expr {
    Field(String),
    Text(String),
    Number(f64),
    /// `bin(5m)`: the time, down to a multiple of this many ms.
    Bin(u64),
}

#[derive(Debug, Clone)]
enum Cond {
    And(Box<Cond>, Box<Cond>),
    Or(Box<Cond>, Box<Cond>),
    Not(Box<Cond>),
    Compare(Expr, Op, Expr),
    Like(Expr, Like),
    In(Expr, Vec<Expr>),
    Present(Expr),
    Empty(Expr),
}

#[derive(Debug, Clone)]
enum Like {
    Regex(Regex),
    Contains(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Debug, Clone)]
enum Aggregate {
    Count(Option<Expr>),
    CountDistinct(Expr),
    Sum(Expr),
    Avg(Expr),
    Min(Expr),
    Max(Expr),
}

/// What a query gives back: rows of named values, in order.
#[derive(Debug, Clone, PartialEq)]
pub struct Results {
    pub rows: Vec<Vec<(String, String)>>,
    pub matched: usize,
}

impl Query {
    pub fn parse(text: &str) -> Result<Self, String> {
        let tokens = lex(text)?;
        let mut commands = Vec::new();
        for part in tokens.split(|t| *t == Token::Pipe) {
            if part.is_empty() {
                continue;
            }
            let mut parser = Parser {
                tokens: part,
                at: 0,
            };
            commands.push(parser.command()?);
            if parser.at < part.len() {
                return Err(format!("unexpected {}", part[parser.at]));
            }
        }
        if commands.is_empty() {
            return Err("the query is empty".into());
        }
        Ok(Self { commands })
    }

    /// Runs it over `rows`, each one line's fields.
    pub fn run(&self, mut rows: Vec<Row>) -> Results {
        let mut shown: Option<Vec<String>> = None;
        let mut stats = false;
        let mut limit = None;
        let mut matched = rows.len();
        for command in &self.commands {
            match command {
                Command::Filter(cond) => {
                    rows.retain(|row| cond.holds(row));
                    if !stats {
                        matched = rows.len();
                    }
                }
                Command::Fields(fields) => {
                    for row in &mut rows {
                        for (expr, name) in fields {
                            if let Some(value) = expr.value(row) {
                                row.insert(name.clone(), value);
                            }
                        }
                    }
                    let names = fields.iter().map(|(_, name)| name.clone());
                    let list = shown.get_or_insert_with(Vec::new);
                    for name in names {
                        if !list.contains(&name) {
                            list.push(name);
                        }
                    }
                }
                Command::Display(names) => shown = Some(names.clone()),
                Command::Stats { aggregates, by } => {
                    rows = group(&rows, aggregates, by);
                    shown = Some(
                        by.iter()
                            .map(|(_, n)| n.clone())
                            .chain(aggregates.iter().map(|(_, n)| n.clone()))
                            .collect(),
                    );
                    stats = true;
                }
                Command::Sort(keys) => rows.sort_by(|a, b| {
                    keys.iter()
                        .map(|(key, descending)| {
                            let order = order(a.get(key), b.get(key));
                            if *descending { order.reverse() } else { order }
                        })
                        .find(|o| o.is_ne())
                        .unwrap_or(std::cmp::Ordering::Equal)
                }),
                Command::Limit(n) => limit = Some(*n),
            }
        }
        let has_sort = self.commands.iter().any(|c| matches!(c, Command::Sort(_)));
        if !stats && !has_sort {
            // Newest first, as Insights shows them.
            rows.sort_by(|a, b| order(b.get("@timestamp"), a.get("@timestamp")));
        }
        rows.truncate(limit.unwrap_or(1000).min(10_000));
        let names = shown.unwrap_or_else(|| vec!["@timestamp".into(), "@message".into()]);
        let rows = rows
            .iter()
            .map(|row| {
                let mut out: Vec<(String, String)> = names
                    .iter()
                    .filter_map(|name| Some((name.clone(), text(name, row.get(name)?))))
                    .collect();
                if !stats && let Some(ptr) = row.get("@ptr") {
                    out.push(("@ptr".into(), text("@ptr", ptr)));
                }
                out
            })
            .collect();
        Results { rows, matched }
    }
}

/// A line's fields: what every line has, and the fields of one that's
/// JSON, nested ones as `a.b`.
pub fn row(fields: &[(&str, Value)], message: &str) -> Row {
    let mut row: Row = fields
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect();
    row.insert("@message".into(), json!(message));
    // A Lambda's lines start with a time, an ID and a level before the
    // JSON; Insights finds the JSON anyway.
    let start = message.find('{');
    if let Some(start) = start
        && let Ok(Value::Object(object)) = serde_json::from_str(message[start..].trim_end())
    {
        flatten("", &Value::Object(object), &mut row);
    }
    row
}

fn flatten(prefix: &str, value: &Value, row: &mut Row) {
    match value {
        Value::Object(object) => {
            for (key, value) in object {
                let name = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                flatten(&name, value, row);
            }
        }
        Value::Array(items) => {
            for (i, value) in items.iter().enumerate() {
                flatten(&format!("{prefix}.{i}"), value, row);
            }
        }
        _ if !row.contains_key(prefix) => {
            row.insert(prefix.to_owned(), value.clone());
        }
        _ => {}
    }
}

/// A value as results give it: times as `2026-12-13 14:22:04.123`.
fn text(name: &str, value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Number(n) if name == "@timestamp" || name == "@ingestionTime" => {
            time(n.as_u64().unwrap_or(0))
        }
        Value::Number(n) => match n.as_f64() {
            Some(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{}", f as i64),
            Some(f) => format!("{f}"),
            None => n.to_string(),
        },
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn time(ms: u64) -> String {
    crate::clock::iso8601_millis(ms)
        .replace('T', " ")
        .trim_end_matches('Z')
        .to_owned()
}

fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        _ => None,
    }
}

fn order(a: Option<&Value>, b: Option<&Value>) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    match (a, b) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Less,
        (Some(_), None) => Ordering::Greater,
        (Some(a), Some(b)) => match (number(a), number(b)) {
            (Some(x), Some(y)) => x.partial_cmp(&y).unwrap_or(Ordering::Equal),
            _ => text("", a).cmp(&text("", b)),
        },
    }
}

impl Expr {
    fn value(&self, row: &Row) -> Option<Value> {
        match self {
            Expr::Field(name) => row.get(name).cloned(),
            Expr::Text(t) => Some(json!(t)),
            Expr::Number(n) => Some(json!(n)),
            Expr::Bin(width) => {
                let at = row.get("@timestamp")?.as_u64()?;
                Some(json!(time(at - at % width)))
            }
        }
    }
}

impl Cond {
    fn holds(&self, row: &Row) -> bool {
        match self {
            Cond::And(a, b) => a.holds(row) && b.holds(row),
            Cond::Or(a, b) => a.holds(row) || b.holds(row),
            Cond::Not(c) => !c.holds(row),
            Cond::Present(e) => e.value(row).is_some(),
            Cond::Empty(e) => e
                .value(row)
                .is_none_or(|v| v.is_null() || v.as_str() == Some("")),
            Cond::Like(e, like) => e.value(row).is_some_and(|v| {
                let t = text("", &v);
                match like {
                    Like::Regex(r) => r.is_match(&t),
                    Like::Contains(s) => t.contains(s.as_str()),
                }
            }),
            Cond::In(e, list) => e.value(row).is_some_and(|v| {
                list.iter()
                    .filter_map(|item| item.value(row))
                    .any(|item| order(Some(&v), Some(&item)).is_eq())
            }),
            Cond::Compare(a, op, b) => {
                let (Some(a), Some(b)) = (a.value(row), b.value(row)) else {
                    return *op == Op::Ne;
                };
                let ordering = order(Some(&a), Some(&b));
                match op {
                    Op::Eq => ordering.is_eq(),
                    Op::Ne => ordering.is_ne(),
                    Op::Lt => ordering.is_lt(),
                    Op::Le => ordering.is_le(),
                    Op::Gt => ordering.is_gt(),
                    Op::Ge => ordering.is_ge(),
                }
            }
        }
    }
}

/// The rows of one group: its keys' values, and the rows.
type Gathered<'a> = (Vec<Option<Value>>, Vec<&'a Row>);

fn group(rows: &[Row], aggregates: &[(Aggregate, String)], by: &[(Expr, String)]) -> Vec<Row> {
    let mut groups: BTreeMap<Vec<String>, Gathered> = BTreeMap::new();
    for row in rows {
        let keys: Vec<Option<Value>> = by.iter().map(|(e, _)| e.value(row)).collect();
        let id = keys
            .iter()
            .map(|k| k.as_ref().map(|v| text("", v)).unwrap_or_default())
            .collect();
        groups
            .entry(id)
            .or_insert_with(|| (keys, Vec::new()))
            .1
            .push(row);
    }
    if groups.is_empty() && by.is_empty() {
        groups.insert(Vec::new(), (Vec::new(), Vec::new()));
    }
    groups
        .into_values()
        .map(|(keys, members)| {
            let mut out = Row::new();
            for ((_, name), key) in by.iter().zip(keys) {
                if let Some(key) = key {
                    out.insert(name.clone(), key);
                }
            }
            for (aggregate, name) in aggregates {
                if let Some(value) = aggregate.over(&members) {
                    out.insert(name.clone(), value);
                }
            }
            out
        })
        .collect()
}

impl Aggregate {
    fn over(&self, rows: &[&Row]) -> Option<Value> {
        let numbers = |e: &Expr| -> Vec<f64> {
            rows.iter()
                .filter_map(|r| e.value(r).as_ref().and_then(number))
                .collect()
        };
        match self {
            Aggregate::Count(None) => Some(json!(rows.len())),
            Aggregate::Count(Some(e)) => {
                Some(json!(rows.iter().filter(|r| e.value(r).is_some()).count()))
            }
            Aggregate::CountDistinct(e) => {
                let distinct: std::collections::BTreeSet<String> = rows
                    .iter()
                    .filter_map(|r| e.value(r).map(|v| text("", &v)))
                    .collect();
                Some(json!(distinct.len()))
            }
            Aggregate::Sum(e) => Some(json!(numbers(e).iter().sum::<f64>())),
            Aggregate::Avg(e) => {
                let n = numbers(e);
                (!n.is_empty()).then(|| json!(n.iter().sum::<f64>() / n.len() as f64))
            }
            Aggregate::Min(e) => numbers(e).into_iter().reduce(f64::min).map(|v| json!(v)),
            Aggregate::Max(e) => numbers(e).into_iter().reduce(f64::max).map(|v| json!(v)),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Word(String),
    Text(String),
    Number(f64),
    Regex(String, bool),
    Op(Op),
    Like,
    Open,
    Close,
    OpenList,
    CloseList,
    Comma,
    Star,
    Pipe,
}

impl std::fmt::Display for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Token::Word(w) => write!(f, "'{w}'"),
            Token::Text(t) => write!(f, "\"{t}\""),
            Token::Number(n) => write!(f, "{n}"),
            Token::Regex(r, _) => write!(f, "/{r}/"),
            Token::Op(op) => write!(f, "{op:?}"),
            Token::Like => write!(f, "=~"),
            Token::Open => write!(f, "("),
            Token::Close => write!(f, ")"),
            Token::OpenList => write!(f, "["),
            Token::CloseList => write!(f, "]"),
            Token::Comma => write!(f, ","),
            Token::Star => write!(f, "*"),
            Token::Pipe => write!(f, "|"),
        }
    }
}

fn lex(text: &str) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        let mut one = |token| {
            out.push(token);
            1
        };
        i += match c {
            c if c.is_whitespace() => 1,
            '#' => {
                // A comment, to the end of the line.
                let end = chars[i..].iter().position(|&c| c == '\n');
                end.unwrap_or(chars.len() - i)
            }
            '|' => one(Token::Pipe),
            '(' => one(Token::Open),
            ')' => one(Token::Close),
            '[' => one(Token::OpenList),
            ']' => one(Token::CloseList),
            ',' => one(Token::Comma),
            '*' => one(Token::Star),
            '=' if next == Some('~') => {
                out.push(Token::Like);
                2
            }
            '=' => {
                out.push(Token::Op(Op::Eq));
                if next == Some('=') { 2 } else { 1 }
            }
            '!' if next == Some('=') => {
                out.push(Token::Op(Op::Ne));
                2
            }
            '<' | '>' => {
                let or_equal = next == Some('=');
                out.push(Token::Op(match (c, or_equal) {
                    ('<', false) => Op::Lt,
                    ('<', true) => Op::Le,
                    ('>', false) => Op::Gt,
                    _ => Op::Ge,
                }));
                if or_equal { 2 } else { 1 }
            }
            '"' | '\'' => {
                let mut s = String::new();
                let mut j = i + 1;
                while j < chars.len() && chars[j] != c {
                    if chars[j] == '\\' && j + 1 < chars.len() {
                        j += 1;
                    }
                    s.push(chars[j]);
                    j += 1;
                }
                if j >= chars.len() {
                    return Err("a quoted value isn't closed".into());
                }
                out.push(Token::Text(s));
                j + 1 - i
            }
            '/' => {
                let mut s = String::new();
                let mut j = i + 1;
                while j < chars.len() && chars[j] != '/' {
                    if chars[j] == '\\' && j + 1 < chars.len() && chars[j + 1] == '/' {
                        j += 1;
                    } else if chars[j] == '\\' && j + 1 < chars.len() {
                        s.push('\\');
                        j += 1;
                    }
                    s.push(chars[j]);
                    j += 1;
                }
                if j >= chars.len() {
                    return Err("a /regular expression/ isn't closed".into());
                }
                let ignore_case = chars.get(j + 1) == Some(&'i');
                out.push(Token::Regex(s, ignore_case));
                j + 1 + usize::from(ignore_case) - i
            }
            '`' => {
                let end = chars[i + 1..]
                    .iter()
                    .position(|&c| c == '`')
                    .ok_or("a `name` isn't closed")?;
                out.push(Token::Word(chars[i + 1..i + 1 + end].iter().collect()));
                end + 2
            }
            _ => {
                let start = i;
                let mut j = i;
                while j < chars.len() && (chars[j].is_alphanumeric() || "_.@$-".contains(chars[j]))
                {
                    j += 1;
                }
                if j == start {
                    return Err(format!("unexpected '{c}'"));
                }
                let word: String = chars[start..j].iter().collect();
                out.push(match word.parse() {
                    Ok(n) => Token::Number(n),
                    Err(_) => Token::Word(word),
                });
                j - i
            }
        };
    }
    Ok(out)
}

struct Parser<'a> {
    tokens: &'a [Token],
    at: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    fn next(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.at).cloned();
        self.at += 1;
        token
    }

    fn keyword(&mut self, word: &str) -> bool {
        if matches!(self.peek(), Some(Token::Word(w)) if w.eq_ignore_ascii_case(word)) {
            self.at += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, want: &Token) -> Result<(), String> {
        match self.next() {
            Some(t) if &t == want => Ok(()),
            Some(t) => Err(format!("expected {want}, found {t}")),
            None => Err(format!("expected {want}")),
        }
    }

    fn command(&mut self) -> Result<Command, String> {
        let Some(Token::Word(name)) = self.next() else {
            return Err("each part of a query starts with a command".into());
        };
        match name.to_ascii_lowercase().as_str() {
            "fields" => Ok(Command::Fields(self.named_list()?)),
            "display" => Ok(Command::Display(
                self.named_list()?.into_iter().map(|(_, n)| n).collect(),
            )),
            "filter" => Ok(Command::Filter(self.or()?)),
            "stats" => {
                let mut aggregates = Vec::new();
                loop {
                    let start = self.at;
                    let aggregate = self.aggregate()?;
                    let name = self.alias(start)?;
                    aggregates.push((aggregate, name));
                    if self.peek() == Some(&Token::Comma) {
                        self.at += 1;
                    } else {
                        break;
                    }
                }
                let by = if self.keyword("by") {
                    self.named_list()?
                } else {
                    Vec::new()
                };
                Ok(Command::Stats { aggregates, by })
            }
            "sort" => {
                let mut keys = Vec::new();
                loop {
                    let Some(Token::Word(field)) = self.next() else {
                        return Err("sort takes a field".into());
                    };
                    let descending = if self.keyword("desc") {
                        true
                    } else {
                        self.keyword("asc");
                        false
                    };
                    keys.push((field, descending));
                    if self.peek() == Some(&Token::Comma) {
                        self.at += 1;
                    } else {
                        break;
                    }
                }
                Ok(Command::Sort(keys))
            }
            "limit" | "head" => match self.next() {
                Some(Token::Number(n)) if n >= 1.0 => Ok(Command::Limit(n as usize)),
                _ => Err("limit takes a number".into()),
            },
            other => Err(format!(
                "ferrocloud's Logs Insights doesn't know the command '{other}' yet; it knows fields, display, filter, stats, sort and limit"
            )),
        }
    }

    /// `expr [as name], …`
    fn named_list(&mut self) -> Result<Vec<(Expr, String)>, String> {
        let mut out = Vec::new();
        loop {
            let start = self.at;
            let expr = self.term()?;
            let name = self.alias(start)?;
            out.push((expr, name));
            if self.peek() == Some(&Token::Comma) {
                self.at += 1;
            } else {
                return Ok(out);
            }
        }
    }

    /// The name after `as`, or the words since `start` as written.
    fn alias(&mut self, start: usize) -> Result<String, String> {
        if self.keyword("as") {
            return match self.next() {
                Some(Token::Word(name)) => Ok(name),
                _ => Err("as takes a name".into()),
            };
        }
        let mut name = String::new();
        for token in &self.tokens[start..self.at] {
            match token {
                Token::Word(w) => name.push_str(w),
                Token::Number(n) => name.push_str(&n.to_string()),
                Token::Open => name.push('('),
                Token::Close => name.push(')'),
                Token::Star => name.push('*'),
                Token::Comma => name.push_str(", "),
                other => name.push_str(&other.to_string()),
            }
        }
        Ok(name)
    }

    fn aggregate(&mut self) -> Result<Aggregate, String> {
        let Some(Token::Word(function)) = self.next() else {
            return Err(
                "stats takes count(), sum(), avg(), min(), max() or count_distinct()".into(),
            );
        };
        self.expect(&Token::Open)?;
        let arg = match self.peek() {
            Some(Token::Close) => None,
            Some(Token::Star) => {
                self.at += 1;
                None
            }
            _ => Some(self.term()?),
        };
        self.expect(&Token::Close)?;
        let need = |arg: Option<Expr>| arg.ok_or(format!("{function}() takes a field"));
        Ok(match function.to_ascii_lowercase().as_str() {
            "count" => Aggregate::Count(arg),
            "count_distinct" => Aggregate::CountDistinct(need(arg)?),
            "sum" => Aggregate::Sum(need(arg)?),
            "avg" => Aggregate::Avg(need(arg)?),
            "min" => Aggregate::Min(need(arg)?),
            "max" => Aggregate::Max(need(arg)?),
            other => {
                return Err(format!(
                    "ferrocloud's Logs Insights doesn't know {other}() yet"
                ));
            }
        })
    }

    fn term(&mut self) -> Result<Expr, String> {
        match self.next() {
            Some(Token::Text(t)) => Ok(Expr::Text(t)),
            Some(Token::Number(n)) => Ok(Expr::Number(n)),
            Some(Token::Word(w)) if w.eq_ignore_ascii_case("bin") => {
                self.expect(&Token::Open)?;
                let width = match self.next() {
                    Some(Token::Word(w)) => duration(&w),
                    Some(Token::Number(n)) => Some(n as u64 * 1000),
                    _ => None,
                }
                .ok_or("bin() takes a period such as 5m")?;
                self.expect(&Token::Close)?;
                Ok(Expr::Bin(width))
            }
            Some(Token::Word(w)) => Ok(Expr::Field(w)),
            Some(t) => Err(format!("expected a field or a value, found {t}")),
            None => Err("expected a field or a value".into()),
        }
    }

    fn or(&mut self) -> Result<Cond, String> {
        let mut left = self.and()?;
        while self.keyword("or") {
            left = Cond::Or(Box::new(left), Box::new(self.and()?));
        }
        Ok(left)
    }

    fn and(&mut self) -> Result<Cond, String> {
        let mut left = self.not()?;
        while self.keyword("and") {
            left = Cond::And(Box::new(left), Box::new(self.not()?));
        }
        Ok(left)
    }

    fn not(&mut self) -> Result<Cond, String> {
        if self.keyword("not") {
            return Ok(Cond::Not(Box::new(self.not()?)));
        }
        if self.peek() == Some(&Token::Open) {
            self.at += 1;
            let inner = self.or()?;
            self.expect(&Token::Close)?;
            return Ok(inner);
        }
        for (name, make) in [
            ("ispresent", Cond::Present as fn(Expr) -> Cond),
            ("isempty", Cond::Empty),
            ("isblank", Cond::Empty),
        ] {
            if matches!(self.peek(), Some(Token::Word(w)) if w.eq_ignore_ascii_case(name))
                && self.tokens.get(self.at + 1) == Some(&Token::Open)
            {
                self.at += 2;
                let arg = self.term()?;
                self.expect(&Token::Close)?;
                return Ok(make(arg));
            }
        }
        let left = self.term()?;
        let negated = self.keyword("not");
        let cond = match self.next() {
            Some(Token::Op(op)) => Cond::Compare(left, op, self.term()?),
            Some(Token::Like) => Cond::Like(left, self.like()?),
            Some(Token::Word(w)) if w.eq_ignore_ascii_case("like") => {
                Cond::Like(left, self.like()?)
            }
            Some(Token::Word(w)) if w.eq_ignore_ascii_case("in") => {
                self.expect(&Token::OpenList)?;
                let mut items = Vec::new();
                while self.peek() != Some(&Token::CloseList) {
                    items.push(self.term()?);
                    if self.peek() == Some(&Token::Comma) {
                        self.at += 1;
                    }
                }
                self.at += 1;
                Cond::In(left, items)
            }
            other => {
                return Err(format!(
                    "expected a comparison, like or in, found {}",
                    other.map(|t| t.to_string()).unwrap_or_default()
                ));
            }
        };
        Ok(if negated {
            Cond::Not(Box::new(cond))
        } else {
            cond
        })
    }

    fn like(&mut self) -> Result<Like, String> {
        match self.next() {
            Some(Token::Regex(r, ignore_case)) => Ok(Like::Regex(Regex::new(&r, ignore_case)?)),
            Some(Token::Text(t)) => Ok(Like::Contains(t)),
            _ => Err("like takes /a regular expression/ or \"text\"".into()),
        }
    }
}

/// `5m`, `30s`, `1h`, `1d` in ms.
fn duration(text: &str) -> Option<u64> {
    let split = text.find(|c: char| !c.is_ascii_digit())?;
    let (n, unit) = text.split_at(split);
    let n: u64 = n.parse().ok()?;
    let unit = match unit {
        "ms" => 1,
        "s" | "sec" | "second" | "seconds" => 1000,
        "m" | "min" | "minute" | "minutes" => 60_000,
        "h" | "hr" | "hour" | "hours" => 3_600_000,
        "d" | "day" | "days" => 86_400_000,
        "w" | "week" | "weeks" => 7 * 86_400_000,
        _ => return None,
    };
    Some(n * unit).filter(|&ms| ms > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows() -> Vec<Row> {
        [
            (60_000, r#"{"level":"error","ms":300}"#),
            (61_000, r#"{"level":"info","ms":100}"#),
            (125_000, r#"{"level":"error","ms":100}"#),
            (126_000, "plain text, a timeout"),
        ]
        .iter()
        .enumerate()
        .map(|(i, (at, message))| {
            row(
                &[("@timestamp", json!(at)), ("@ptr", json!(format!("p{i}")))],
                message,
            )
        })
        .collect()
    }

    fn run(query: &str) -> Results {
        Query::parse(query).unwrap().run(rows())
    }

    #[test]
    fn counts_errors_by_minute() {
        let results = run(r#"filter level = "error" | stats count(*) as errors by bin(1m)"#);
        assert_eq!(
            results.rows,
            vec![
                vec![
                    ("bin(1m)".to_owned(), "1970-01-01 00:01:00.000".to_owned()),
                    ("errors".to_owned(), "1".to_owned())
                ],
                vec![
                    ("bin(1m)".to_owned(), "1970-01-01 00:02:00.000".to_owned()),
                    ("errors".to_owned(), "1".to_owned())
                ],
            ]
        );
        assert_eq!(results.matched, 2);
    }

    #[test]
    fn fields_filters_sorts_and_limits() {
        let results = run("fields @timestamp, ms | filter ms >= 100 | sort ms desc | limit 2");
        assert_eq!(results.rows.len(), 2);
        assert_eq!(results.rows[0][1], ("ms".to_owned(), "300".to_owned()));
        assert_eq!(results.rows[0][2].0, "@ptr");

        let results = run("filter @message like /time(out)?/");
        assert_eq!(results.rows.len(), 1);
        assert_eq!(results.rows[0][1].1, "plain text, a timeout");

        let results = run(r#"filter level in ["info", "warn"] or ms > 200 | display level"#);
        assert_eq!(results.rows.len(), 2);

        let results = run("filter not ispresent(level)");
        assert_eq!(results.rows.len(), 1);

        // Newest first when nothing says otherwise.
        let results = run("fields @timestamp");
        assert_eq!(results.rows[0][0].1, "1970-01-01 00:02:06.000");
    }

    #[test]
    fn statistics() {
        let results = run("stats avg(ms), max(ms), count_distinct(level) as kinds, count(level)");
        assert_eq!(
            results.rows,
            vec![vec![
                ("avg(ms)".to_owned(), "166.66666666666666".to_owned()),
                ("max(ms)".to_owned(), "300".to_owned()),
                ("kinds".to_owned(), "2".to_owned()),
                ("count(level)".to_owned(), "3".to_owned()),
            ]]
        );
        // A line without the field is a group of its own.
        let results = run("stats count() by level | sort level");
        assert_eq!(results.rows.len(), 3);
        assert_eq!(
            results.rows[0],
            vec![("count()".to_owned(), "1".to_owned())]
        );
        assert_eq!(results.rows[1][0], ("level".to_owned(), "error".to_owned()));
    }

    #[test]
    fn refuses_what_it_cant_read() {
        assert!(Query::parse("").is_err());
        assert!(Query::parse("parse @message 'a * b' as x").is_err());
        assert!(Query::parse("filter level = ").is_err());
        assert!(Query::parse("stats median(ms)").is_err());
    }
}
