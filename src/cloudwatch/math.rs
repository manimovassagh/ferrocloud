//! Metric math, kept simple: `+ - * /` between time series and numbers,
//! brackets, lists `[m1, m2]`, `METRICS()`, and `SUM`, `AVG`, `MIN`,
//! `MAX` and `ABS`. Between two series, only the times both have count.

use std::collections::BTreeMap;

/// One series: a value per period start, in seconds since 1970.
pub type Series = BTreeMap<u64, f64>;

#[derive(Debug, Clone, PartialEq)]
pub enum Val {
    Number(f64),
    Series(Series),
    Many(Vec<Series>),
}

/// Where an expression finds the series it names.
pub trait Lookup {
    /// The series a query's ID names.
    fn series(&self, id: &str) -> Result<Series, String>;
    /// Every metric the request asked for: `METRICS()`.
    fn all(&self) -> Vec<Series>;
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Number(f64),
    Word(String),
    Symbol(char),
}

fn tokens(text: &str) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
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
            let text: String = chars[start..i].iter().collect();
            out.push(Token::Number(
                text.parse().map_err(|_| format!("bad number {text}"))?,
            ));
        } else if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            out.push(Token::Word(chars[start..i].iter().collect()));
        } else if "+-*/()[],".contains(c) {
            out.push(Token::Symbol(c));
            i += 1;
        } else if c == '"' || c == '\'' {
            // A filter inside METRICS("…"): skipped, as every metric is
            // given.
            i += 1;
            while i < chars.len() && chars[i] != c {
                i += 1;
            }
            i += 1;
        } else {
            return Err(format!("Unexpected character '{c}' in the expression"));
        }
    }
    Ok(out)
}

struct Parser<'a> {
    tokens: Vec<Token>,
    at: usize,
    lookup: &'a dyn Lookup,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    fn is(&self, c: char) -> bool {
        self.peek() == Some(&Token::Symbol(c))
    }

    fn expect(&mut self, c: char) -> Result<(), String> {
        if self.is(c) {
            self.at += 1;
            Ok(())
        } else {
            Err(format!("Expected '{c}' in the expression"))
        }
    }

    fn expression(&mut self) -> Result<Val, String> {
        let mut left = self.term()?;
        while let Some(Token::Symbol(op @ ('+' | '-'))) = self.peek().cloned() {
            self.at += 1;
            left = combine(left, self.term()?, op)?;
        }
        Ok(left)
    }

    fn term(&mut self) -> Result<Val, String> {
        let mut left = self.factor()?;
        while let Some(Token::Symbol(op @ ('*' | '/'))) = self.peek().cloned() {
            self.at += 1;
            left = combine(left, self.factor()?, op)?;
        }
        Ok(left)
    }

    fn factor(&mut self) -> Result<Val, String> {
        match self.peek().cloned() {
            Some(Token::Number(n)) => {
                self.at += 1;
                Ok(Val::Number(n))
            }
            Some(Token::Symbol('-')) => {
                self.at += 1;
                combine(Val::Number(-1.0), self.factor()?, '*')
            }
            Some(Token::Symbol('(')) => {
                self.at += 1;
                let inner = self.expression()?;
                self.expect(')')?;
                Ok(inner)
            }
            Some(Token::Symbol('[')) => {
                self.at += 1;
                let mut many = Vec::new();
                loop {
                    match self.expression()? {
                        Val::Series(s) => many.push(s),
                        Val::Many(more) => many.extend(more),
                        Val::Number(_) => {
                            return Err("A list holds time series, not numbers".into());
                        }
                    }
                    if self.is(',') {
                        self.at += 1;
                    } else {
                        break;
                    }
                }
                self.expect(']')?;
                Ok(Val::Many(many))
            }
            Some(Token::Word(word)) => {
                self.at += 1;
                if self.is('(') {
                    self.at += 1;
                    let argument = if self.is(')') {
                        None
                    } else {
                        Some(self.expression()?)
                    };
                    self.expect(')')?;
                    function(&word, argument, self.lookup)
                } else {
                    Ok(Val::Series(self.lookup.series(&word)?))
                }
            }
            _ => Err("The expression ends too soon".into()),
        }
    }
}

fn apply(a: f64, b: f64, op: char) -> Option<f64> {
    match op {
        '+' => Some(a + b),
        '-' => Some(a - b),
        '*' => Some(a * b),
        _ if b == 0.0 => None,
        _ => Some(a / b),
    }
}

fn combine(left: Val, right: Val, op: char) -> Result<Val, String> {
    let map = |s: Series, f: &dyn Fn(f64) -> Option<f64>| -> Series {
        s.into_iter()
            .filter_map(|(t, v)| f(v).map(|v| (t, v)))
            .collect()
    };
    Ok(match (left, right) {
        (Val::Number(a), Val::Number(b)) => Val::Number(apply(a, b, op).unwrap_or(f64::NAN)),
        (Val::Series(s), Val::Number(n)) => Val::Series(map(s, &|v| apply(v, n, op))),
        (Val::Number(n), Val::Series(s)) => Val::Series(map(s, &|v| apply(n, v, op))),
        (Val::Series(a), Val::Series(b)) => Val::Series(
            a.into_iter()
                .filter_map(|(t, x)| b.get(&t).and_then(|y| apply(x, *y, op)).map(|v| (t, v)))
                .collect(),
        ),
        (Val::Many(many), Val::Number(n)) => Val::Many(
            many.into_iter()
                .map(|s| map(s, &|v| apply(v, n, op)))
                .collect(),
        ),
        (Val::Number(n), Val::Many(many)) => Val::Many(
            many.into_iter()
                .map(|s| map(s, &|v| apply(n, v, op)))
                .collect(),
        ),
        _ => return Err("Math between two lists of time series isn't supported".into()),
    })
}

fn function(name: &str, argument: Option<Val>, lookup: &dyn Lookup) -> Result<Val, String> {
    let name = name.to_ascii_uppercase();
    if name == "METRICS" {
        return Ok(Val::Many(lookup.all()));
    }
    let argument = argument.ok_or_else(|| format!("{name} needs an argument"))?;
    let reduce = |values: &[f64]| -> Option<f64> {
        if values.is_empty() {
            return None;
        }
        Some(match name.as_str() {
            "SUM" => values.iter().sum(),
            "AVG" => values.iter().sum::<f64>() / values.len() as f64,
            "MIN" => values.iter().copied().fold(f64::INFINITY, f64::min),
            _ => values.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        })
    };
    match (name.as_str(), argument) {
        ("ABS", Val::Number(n)) => Ok(Val::Number(n.abs())),
        ("ABS", Val::Series(s)) => Ok(Val::Series(
            s.into_iter().map(|(t, v)| (t, v.abs())).collect(),
        )),
        ("ABS", Val::Many(many)) => Ok(Val::Many(
            many.into_iter()
                .map(|s| s.into_iter().map(|(t, v)| (t, v.abs())).collect())
                .collect(),
        )),
        ("SUM" | "AVG" | "MIN" | "MAX", Val::Many(many)) => {
            let mut at: BTreeMap<u64, Vec<f64>> = BTreeMap::new();
            for series in many {
                for (t, v) in series {
                    at.entry(t).or_default().push(v);
                }
            }
            Ok(Val::Series(
                at.into_iter()
                    .filter_map(|(t, values)| reduce(&values).map(|v| (t, v)))
                    .collect(),
            ))
        }
        ("SUM" | "AVG" | "MIN" | "MAX", Val::Series(s)) => {
            let values: Vec<f64> = s.values().copied().collect();
            Ok(Val::Number(reduce(&values).unwrap_or(0.0)))
        }
        ("SUM" | "AVG" | "MIN" | "MAX", Val::Number(n)) => Ok(Val::Number(n)),
        (other, _) => Err(format!(
            "Unknown function {other}: ferrocloud's metric math has SUM, AVG, MIN, MAX, ABS and METRICS"
        )),
    }
}

/// Works out an expression.
pub fn evaluate(text: &str, lookup: &dyn Lookup) -> Result<Val, String> {
    let mut parser = Parser {
        tokens: tokens(text)?,
        at: 0,
        lookup,
    };
    let value = parser.expression()?;
    if parser.at != parser.tokens.len() {
        return Err("Unexpected text after the expression".into());
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Two;
    impl Lookup for Two {
        fn series(&self, id: &str) -> Result<Series, String> {
            match id {
                "errors" => Ok([(60, 1.0), (120, 3.0)].into()),
                "requests" => Ok([(60, 10.0), (120, 0.0), (180, 5.0)].into()),
                other => Err(format!("No metric with the ID {other}")),
            }
        }
        fn all(&self) -> Vec<Series> {
            vec![
                self.series("errors").unwrap(),
                self.series("requests").unwrap(),
            ]
        }
    }

    #[test]
    fn works_out_expressions() {
        let rate = evaluate("100 * errors / requests", &Two).unwrap();
        assert_eq!(rate, Val::Series([(60, 10.0)].into()));
        assert_eq!(
            evaluate("SUM(METRICS())", &Two).unwrap(),
            Val::Series([(60, 11.0), (120, 3.0), (180, 5.0)].into())
        );
        assert_eq!(evaluate("MAX(requests)", &Two).unwrap(), Val::Number(10.0));
        assert_eq!(
            evaluate("AVG([errors, requests])", &Two).unwrap(),
            Val::Series([(60, 5.5), (120, 1.5), (180, 5.0)].into())
        );
        assert_eq!(evaluate("-(2 + 1) * 2", &Two).unwrap(), Val::Number(-6.0));
        assert!(evaluate("nope + 1", &Two).is_err());
        assert!(evaluate("RATE(errors)", &Two).is_err());
        assert!(evaluate("errors +", &Two).is_err());
    }
}
