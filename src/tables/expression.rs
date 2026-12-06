//! The expression language: conditions (and the filters and key
//! conditions written the same way), updates (`SET`, `REMOVE`, `ADD`,
//! `DELETE`) and projections, parsed into trees with their `#name` and
//! `:value` placeholders already filled in.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};

use super::value::Value;

/// One step down a document path: an attribute or a list element.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    Name(String),
    Index(usize),
}

pub type Path = Vec<Step>;

/// A path written back as text, for messages: `a.b[2]`.
pub fn path_text(path: &Path) -> String {
    let mut out = String::new();
    for step in path {
        match step {
            Step::Name(name) if out.is_empty() => out.push_str(name),
            Step::Name(name) => {
                out.push('.');
                out.push_str(name);
            }
            Step::Index(i) => out.push_str(&format!("[{i}]")),
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
pub enum Operand {
    Path(Path),
    Value(Value),
    Size(Path),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Comparison {
    Equal,
    NotEqual,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Condition {
    Compare(Operand, Comparison, Operand),
    Between(Operand, Operand, Operand),
    In(Operand, Vec<Operand>),
    Exists(Path),
    NotExists(Path),
    Type(Path, Operand),
    BeginsWith(Operand, Operand),
    Contains(Operand, Operand),
    And(Box<Condition>, Box<Condition>),
    Or(Box<Condition>, Box<Condition>),
    Not(Box<Condition>),
}

/// What `SET` gives a path.
#[derive(Debug, Clone, PartialEq)]
pub enum SetValue {
    Plain(SetOperand),
    Plus(SetOperand, SetOperand),
    Minus(SetOperand, SetOperand),
}

#[derive(Debug, Clone, PartialEq)]
pub enum SetOperand {
    Path(Path),
    Value(Value),
    IfNotExists(Path, Box<SetOperand>),
    ListAppend(Box<SetOperand>, Box<SetOperand>),
}

/// An update expression's actions, in the order written.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Update {
    pub set: Vec<(Path, SetValue)>,
    pub remove: Vec<Path>,
    pub add: Vec<(Path, Value)>,
    pub delete: Vec<(Path, Value)>,
}

impl Update {
    /// Every path the update changes.
    pub fn paths(&self) -> Vec<&Path> {
        self.set
            .iter()
            .map(|(p, _)| p)
            .chain(&self.remove)
            .chain(self.add.iter().map(|(p, _)| p))
            .chain(self.delete.iter().map(|(p, _)| p))
            .collect()
    }
}

/// A request's `#name` and `:value` placeholders, and which were used:
/// one left unused is an error, as it is on the API.
pub struct Placeholders {
    names: HashMap<String, String>,
    values: HashMap<String, Value>,
    used_names: RefCell<BTreeSet<String>>,
    used_values: RefCell<BTreeSet<String>>,
}

impl Placeholders {
    pub fn new(names: HashMap<String, String>, values: HashMap<String, Value>) -> Self {
        Self {
            names,
            values,
            used_names: RefCell::default(),
            used_values: RefCell::default(),
        }
    }

    pub fn none() -> Self {
        Self::new(HashMap::new(), HashMap::new())
    }

    fn name(&self, token: &str) -> Result<String, String> {
        self.used_names.borrow_mut().insert(token.to_owned());
        self.names.get(token).cloned().ok_or_else(|| {
            format!("An expression attribute name used in the document path is not defined; attribute name: {token}")
        })
    }

    fn value(&self, token: &str) -> Result<Value, String> {
        self.used_values.borrow_mut().insert(token.to_owned());
        self.values.get(token).cloned().ok_or_else(|| {
            format!("An expression attribute value used in expression is not defined; attribute value: {token}")
        })
    }

    /// An error naming the placeholders no expression used.
    pub fn check_all_used(&self) -> Result<(), String> {
        let unused = |given: Vec<&String>, used: &BTreeSet<String>| -> Vec<String> {
            let mut left: Vec<String> = given
                .into_iter()
                .filter(|k| !used.contains(*k))
                .cloned()
                .collect();
            left.sort();
            left
        };
        let names = unused(self.names.keys().collect(), &self.used_names.borrow());
        if !names.is_empty() {
            return Err(format!(
                "Value provided in ExpressionAttributeNames unused in expressions: keys: {{{}}}",
                names.join(", ")
            ));
        }
        let values = unused(self.values.keys().collect(), &self.used_values.borrow());
        if !values.is_empty() {
            return Err(format!(
                "Value provided in ExpressionAttributeValues unused in expressions: keys: {{{}}}",
                values.join(", ")
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Word(String),
    Name(String),
    Value(String),
    Number(usize),
    Symbol(&'static str),
}

fn tokens(text: &str) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let word_char = |c: char| c.is_alphanumeric() || c == '_';
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        let start = i;
        if c == '#' || c == ':' {
            i += 1;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let token: String = chars[start..i].iter().collect();
            if token.len() == 1 {
                return Err(format!("Syntax error; token: \"{c}\""));
            }
            out.push(if c == '#' {
                Token::Name(token)
            } else {
                Token::Value(token)
            });
        } else if c.is_ascii_digit() {
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            let digits: String = chars[start..i].iter().collect();
            out.push(Token::Number(
                digits.parse().map_err(|_| "list index too large")?,
            ));
        } else if c.is_alphabetic() || c == '_' {
            while i < chars.len() && word_char(chars[i]) {
                i += 1;
            }
            out.push(Token::Word(chars[start..i].iter().collect()));
        } else {
            let two: String = chars[i..(i + 2).min(chars.len())].iter().collect();
            let symbol = match two.as_str() {
                "<>" => Some("<>"),
                "<=" => Some("<="),
                ">=" => Some(">="),
                _ => None,
            };
            if let Some(symbol) = symbol {
                out.push(Token::Symbol(symbol));
                i += 2;
                continue;
            }
            let symbol = match c {
                '(' => "(",
                ')' => ")",
                '[' => "[",
                ']' => "]",
                ',' => ",",
                '.' => ".",
                '=' => "=",
                '<' => "<",
                '>' => ">",
                '+' => "+",
                '-' => "-",
                other => {
                    return Err(format!(
                        "Invalid character encountered; character: \"{other}\""
                    ));
                }
            };
            out.push(Token::Symbol(symbol));
            i += 1;
        }
    }
    Ok(out)
}

struct Parser<'a> {
    tokens: Vec<Token>,
    at: usize,
    places: &'a Placeholders,
}

impl<'a> Parser<'a> {
    fn new(text: &str, places: &'a Placeholders) -> Result<Self, String> {
        let tokens = tokens(text)?;
        if tokens.is_empty() {
            return Err("Invalid expression: The expression can not be empty;".into());
        }
        Ok(Self {
            tokens,
            at: 0,
            places,
        })
    }

    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    fn peek_at(&self, ahead: usize) -> Option<&Token> {
        self.tokens.get(self.at + ahead)
    }

    fn next(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.at).cloned();
        self.at += 1;
        token
    }

    fn is_symbol(&self, symbol: &str) -> bool {
        matches!(self.peek(), Some(Token::Symbol(s)) if *s == symbol)
    }

    fn is_word(&self, word: &str) -> bool {
        matches!(self.peek(), Some(Token::Word(w)) if w.eq_ignore_ascii_case(word))
    }

    fn unexpected(&self) -> String {
        match self.peek() {
            None => "Syntax error; token: \"<EOF>\"".into(),
            Some(token) => format!("Syntax error; token: \"{}\"", shown(token)),
        }
    }

    fn expect(&mut self, symbol: &str) -> Result<(), String> {
        if self.is_symbol(symbol) {
            self.at += 1;
            Ok(())
        } else {
            Err(self.unexpected())
        }
    }

    fn done(&self) -> Result<(), String> {
        if self.at < self.tokens.len() {
            return Err(self.unexpected());
        }
        Ok(())
    }

    fn path(&mut self) -> Result<Path, String> {
        let mut path = vec![Step::Name(self.path_name()?)];
        loop {
            if self.is_symbol(".") {
                self.at += 1;
                path.push(Step::Name(self.path_name()?));
            } else if self.is_symbol("[") {
                self.at += 1;
                match self.next() {
                    Some(Token::Number(i)) => path.push(Step::Index(i)),
                    _ => {
                        self.at -= 1;
                        return Err(self.unexpected());
                    }
                }
                self.expect("]")?;
            } else {
                return Ok(path);
            }
        }
    }

    fn path_name(&mut self) -> Result<String, String> {
        match self.next() {
            Some(Token::Word(word)) => Ok(word),
            Some(Token::Name(token)) => self.places.name(&token),
            _ => {
                self.at -= 1;
                Err(self.unexpected())
            }
        }
    }

    fn function_is(&self, name: &str) -> bool {
        self.is_word(name) && matches!(self.peek_at(1), Some(Token::Symbol("(")))
    }

    fn operand(&mut self) -> Result<Operand, String> {
        if self.function_is("size") {
            self.at += 2;
            let path = self.path()?;
            self.expect(")")?;
            return Ok(Operand::Size(path));
        }
        match self.peek() {
            Some(Token::Value(token)) => {
                let token = token.clone();
                self.at += 1;
                Ok(Operand::Value(self.places.value(&token)?))
            }
            Some(Token::Word(_) | Token::Name(_)) => Ok(Operand::Path(self.path()?)),
            _ => Err(self.unexpected()),
        }
    }

    fn condition(&mut self) -> Result<Condition, String> {
        let mut left = self.and()?;
        while self.is_word("OR") {
            self.at += 1;
            left = Condition::Or(Box::new(left), Box::new(self.and()?));
        }
        Ok(left)
    }

    fn and(&mut self) -> Result<Condition, String> {
        let mut left = self.not()?;
        while self.is_word("AND") {
            self.at += 1;
            left = Condition::And(Box::new(left), Box::new(self.not()?));
        }
        Ok(left)
    }

    fn not(&mut self) -> Result<Condition, String> {
        if self.is_word("NOT") {
            self.at += 1;
            return Ok(Condition::Not(Box::new(self.not()?)));
        }
        self.primary()
    }

    fn primary(&mut self) -> Result<Condition, String> {
        if self.is_symbol("(") {
            self.at += 1;
            let inner = self.condition()?;
            self.expect(")")?;
            return Ok(inner);
        }
        for function in [
            "attribute_exists",
            "attribute_not_exists",
            "attribute_type",
            "begins_with",
            "contains",
        ] {
            if self.function_is(function) {
                self.at += 2;
                return self.function(function);
            }
        }
        let left = self.operand()?;
        let comparison = match self.peek() {
            Some(Token::Symbol("=")) => Some(Comparison::Equal),
            Some(Token::Symbol("<>")) => Some(Comparison::NotEqual),
            Some(Token::Symbol("<")) => Some(Comparison::Less),
            Some(Token::Symbol("<=")) => Some(Comparison::LessOrEqual),
            Some(Token::Symbol(">")) => Some(Comparison::Greater),
            Some(Token::Symbol(">=")) => Some(Comparison::GreaterOrEqual),
            _ => None,
        };
        if let Some(comparison) = comparison {
            self.at += 1;
            return Ok(Condition::Compare(left, comparison, self.operand()?));
        }
        if self.is_word("BETWEEN") {
            self.at += 1;
            let low = self.operand()?;
            if !self.is_word("AND") {
                return Err(self.unexpected());
            }
            self.at += 1;
            return Ok(Condition::Between(left, low, self.operand()?));
        }
        if self.is_word("IN") {
            self.at += 1;
            self.expect("(")?;
            let mut options = vec![self.operand()?];
            while self.is_symbol(",") {
                self.at += 1;
                options.push(self.operand()?);
            }
            self.expect(")")?;
            return Ok(Condition::In(left, options));
        }
        Err(self.unexpected())
    }

    fn function(&mut self, name: &str) -> Result<Condition, String> {
        let condition = match name {
            "attribute_exists" => Condition::Exists(self.path()?),
            "attribute_not_exists" => Condition::NotExists(self.path()?),
            _ => {
                let first = self.operand()?;
                self.expect(",")?;
                let second = self.operand()?;
                match (name, first) {
                    ("attribute_type", Operand::Path(path)) => Condition::Type(path, second),
                    ("attribute_type", _) => {
                        return Err("Invalid ConditionExpression: Incorrect operand type for operator or function; operator or function: attribute_type".into());
                    }
                    ("begins_with", first) => Condition::BeginsWith(first, second),
                    (_, first) => Condition::Contains(first, second),
                }
            }
        };
        self.expect(")")?;
        Ok(condition)
    }

    fn update(&mut self) -> Result<Update, String> {
        let mut update = Update::default();
        let mut seen = BTreeSet::new();
        while let Some(token) = self.next() {
            let Token::Word(word) = &token else {
                self.at -= 1;
                return Err(self.unexpected());
            };
            let clause = word.to_ascii_uppercase();
            if !seen.insert(clause.clone()) {
                return Err(format!(
                    "Invalid UpdateExpression: The \"{clause}\" section can only be used once in an update expression;"
                ));
            }
            loop {
                match clause.as_str() {
                    "SET" => {
                        let path = self.path()?;
                        self.expect("=")?;
                        let value = self.set_value()?;
                        update.set.push((path, value));
                    }
                    "REMOVE" => update.remove.push(self.path()?),
                    "ADD" | "DELETE" => {
                        let path = self.path()?;
                        let value = match self.next() {
                            Some(Token::Value(token)) => self.places.value(&token)?,
                            _ => {
                                self.at -= 1;
                                return Err(self.unexpected());
                            }
                        };
                        if clause == "ADD" {
                            update.add.push((path, value));
                        } else {
                            update.delete.push((path, value));
                        }
                    }
                    _ => {
                        self.at -= 1;
                        return Err(self.unexpected());
                    }
                }
                if !self.is_symbol(",") {
                    break;
                }
                self.at += 1;
            }
        }
        Ok(update)
    }

    fn set_value(&mut self) -> Result<SetValue, String> {
        let first = self.set_operand()?;
        if self.is_symbol("+") {
            self.at += 1;
            return Ok(SetValue::Plus(first, self.set_operand()?));
        }
        if self.is_symbol("-") {
            self.at += 1;
            return Ok(SetValue::Minus(first, self.set_operand()?));
        }
        Ok(SetValue::Plain(first))
    }

    fn set_operand(&mut self) -> Result<SetOperand, String> {
        if self.function_is("if_not_exists") {
            self.at += 2;
            let path = self.path()?;
            self.expect(",")?;
            let fallback = self.set_operand()?;
            self.expect(")")?;
            return Ok(SetOperand::IfNotExists(path, Box::new(fallback)));
        }
        if self.function_is("list_append") {
            self.at += 2;
            let first = self.set_operand()?;
            self.expect(",")?;
            let second = self.set_operand()?;
            self.expect(")")?;
            return Ok(SetOperand::ListAppend(Box::new(first), Box::new(second)));
        }
        match self.peek() {
            Some(Token::Value(token)) => {
                let token = token.clone();
                self.at += 1;
                Ok(SetOperand::Value(self.places.value(&token)?))
            }
            Some(Token::Word(word)) if matches!(self.peek_at(1), Some(Token::Symbol("("))) => Err(
                format!("Invalid UpdateExpression: Invalid function name; function: {word}"),
            ),
            Some(Token::Word(_) | Token::Name(_)) => Ok(SetOperand::Path(self.path()?)),
            _ => Err(self.unexpected()),
        }
    }
}

fn shown(token: &Token) -> String {
    match token {
        Token::Word(w) | Token::Name(w) | Token::Value(w) => w.clone(),
        Token::Number(n) => n.to_string(),
        Token::Symbol(s) => (*s).to_owned(),
    }
}

/// A condition, filter or key condition.
pub fn condition(text: &str, places: &Placeholders) -> Result<Condition, String> {
    let mut parser = Parser::new(text, places)?;
    let condition = parser.condition()?;
    parser.done()?;
    Ok(condition)
}

pub fn update(text: &str, places: &Placeholders) -> Result<Update, String> {
    let mut parser = Parser::new(text, places)?;
    let update = parser.update()?;
    parser.done()?;
    let paths = update.paths();
    for (i, a) in paths.iter().enumerate() {
        for b in &paths[i + 1..] {
            if a.starts_with(b) || b.starts_with(a) {
                return Err(format!(
                    "Invalid UpdateExpression: Two document paths overlap with each other; must remove or rewrite one of these paths; path one: [{}], path two: [{}]",
                    path_text(a),
                    path_text(b)
                ));
            }
        }
    }
    Ok(update)
}

/// A projection: the paths to give back.
pub fn projection(text: &str, places: &Placeholders) -> Result<Vec<Path>, String> {
    let mut parser = Parser::new(text, places)?;
    let mut paths = vec![parser.path()?];
    while parser.is_symbol(",") {
        parser.at += 1;
        paths.push(parser.path()?);
    }
    parser.done()?;
    Ok(paths)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tables::number::Number;

    fn places() -> Placeholders {
        Placeholders::new(
            [("#n".to_owned(), "name".to_owned())].into(),
            [
                (":a".to_owned(), Value::N(Number::from_i64(1))),
                (":b".to_owned(), Value::S("x".into())),
            ]
            .into(),
        )
    }

    #[test]
    fn parses_conditions_with_precedence() {
        let p = places();
        let c = condition("a = :a OR #n = :b AND NOT attribute_exists(c.d[2])", &p).unwrap();
        let Condition::Or(_, right) = c else {
            panic!("{c:?}")
        };
        assert!(matches!(*right, Condition::And(_, _)));
        assert!(p.check_all_used().is_ok());
        assert!(condition("size(a) BETWEEN :a AND :a", &p).is_ok());
        assert!(condition("a IN (:a, :b)", &p).is_ok());
        assert!(condition("a = ", &p).is_err());
        assert!(condition("a = :missing", &p).is_err());
    }

    #[test]
    fn parses_updates() {
        let p = places();
        let u = update(
            "SET a = a + :a, b = if_not_exists(b, :b), l = list_append(l, :a) REMOVE c[1] ADD n :a",
            &p,
        )
        .unwrap();
        assert_eq!(u.set.len(), 3);
        assert_eq!(u.remove, vec![vec![Step::Name("c".into()), Step::Index(1)]]);
        assert!(update("SET a = :a SET b = :a", &p).is_err());
        assert!(update("SET a = :a REMOVE a", &p).is_err());
    }

    #[test]
    fn notices_unused_placeholders() {
        let p = places();
        condition("a = :a", &p).unwrap();
        let error = p.check_all_used().unwrap_err();
        assert!(error.contains("#n"), "{error}");
    }

    #[test]
    fn parses_projections() {
        let p = Placeholders::none();
        let paths = projection("a, b.c, d[0]", &p).unwrap();
        assert_eq!(paths.len(), 3);
    }
}
