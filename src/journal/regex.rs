//! Regular expressions, enough for log searches: literals, `.`, classes
//! (`[a-z]`, `[^0-9]`, `\d`, `\w`, `\s`), anchors (`^`, `$`, `\b`),
//! groups, `|`, and the repeats `*`, `+`, `?`, `{n,m}`. Matched by
//! running every way through at once (a Pike machine), so a long line
//! costs time in proportion to its length, never a deep stack.

/// A compiled expression.
#[derive(Debug, Clone)]
pub struct Regex {
    program: Vec<Inst>,
    ignore_case: bool,
}

#[derive(Debug, Clone)]
enum Node {
    Char(char),
    Any,
    Class(Class),
    Start,
    End,
    Boundary,
    Concat(Vec<Node>),
    Alt(Vec<Node>),
    Repeat(Box<Node>, usize, Option<usize>),
}

#[derive(Debug, Clone)]
struct Class {
    negated: bool,
    items: Vec<Item>,
}

#[derive(Debug, Clone)]
enum Item {
    Range(char, char),
    Digit(bool),
    Word(bool),
    Space(bool),
}

#[derive(Debug, Clone)]
enum Inst {
    Char(char),
    Any,
    Class(Class),
    Start,
    End,
    Boundary,
    Split(usize, usize),
    Jump(usize),
    Match,
}

impl Regex {
    /// Compiles `pattern`; `ignore_case` for `/…/i`.
    pub fn new(pattern: &str, ignore_case: bool) -> Result<Self, String> {
        let chars: Vec<char> = pattern.chars().collect();
        let mut parser = Parser {
            chars: &chars,
            at: 0,
        };
        let node = parser.alternation()?;
        if parser.at < chars.len() {
            return Err(format!("unexpected '{}' in /{pattern}/", chars[parser.at]));
        }
        let mut program = Vec::new();
        compile(&node, &mut program);
        program.push(Inst::Match);
        Ok(Self {
            program,
            ignore_case,
        })
    }

    /// Whether it matches anywhere in `text`.
    pub fn is_match(&self, text: &str) -> bool {
        let text: Vec<char> = text.chars().collect();
        let size = self.program.len();
        let mut current: Vec<usize> = Vec::with_capacity(size);
        let mut next: Vec<usize> = Vec::with_capacity(size);
        let mut seen = vec![usize::MAX; size];
        for at in 0..=text.len() {
            // A new start at every position: it may match anywhere.
            if self.add(&mut current, &mut seen, 0, at, &text) {
                return true;
            }
            if at == text.len() {
                break;
            }
            let c = text[at];
            next.clear();
            for &pc in &current {
                let advance = match &self.program[pc] {
                    Inst::Char(want) => self.same(c, *want),
                    Inst::Any => c != '\n',
                    Inst::Class(class) => class.has(c, self.ignore_case),
                    _ => false,
                };
                if advance && self.add(&mut next, &mut seen, pc + 1, at + 1, &text) {
                    return true;
                }
            }
            std::mem::swap(&mut current, &mut next);
        }
        false
    }

    /// Adds the thread at `pc` and those it leads to without reading a
    /// character; true when one of them is a match.
    fn add(
        &self,
        list: &mut Vec<usize>,
        seen: &mut [usize],
        pc: usize,
        at: usize,
        text: &[char],
    ) -> bool {
        let mut stack = vec![pc];
        while let Some(pc) = stack.pop() {
            // `seen` holds the position each instruction was last added
            // at: once per position is enough.
            if seen[pc] == at {
                continue;
            }
            seen[pc] = at;
            match &self.program[pc] {
                Inst::Match => return true,
                Inst::Jump(to) => stack.push(*to),
                Inst::Split(a, b) => {
                    stack.push(*b);
                    stack.push(*a);
                }
                Inst::Start => {
                    if at == 0 {
                        stack.push(pc + 1);
                    }
                }
                Inst::End => {
                    if at == text.len() {
                        stack.push(pc + 1);
                    }
                }
                Inst::Boundary => {
                    let before = at > 0 && is_word(text[at - 1]);
                    let after = at < text.len() && is_word(text[at]);
                    if before != after {
                        stack.push(pc + 1);
                    }
                }
                _ => list.push(pc),
            }
        }
        false
    }

    fn same(&self, a: char, b: char) -> bool {
        a == b || (self.ignore_case && a.to_lowercase().eq(b.to_lowercase()))
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl Class {
    fn has(&self, c: char, ignore_case: bool) -> bool {
        let one = |c: char| {
            self.items.iter().any(|item| match *item {
                Item::Range(lo, hi) => (lo..=hi).contains(&c),
                Item::Digit(yes) => c.is_ascii_digit() == yes,
                Item::Word(yes) => is_word(c) == yes,
                Item::Space(yes) => c.is_whitespace() == yes,
            })
        };
        let found =
            one(c) || (ignore_case && (c.to_lowercase().any(&one) || c.to_uppercase().any(&one)));
        found != self.negated
    }
}

fn compile(node: &Node, out: &mut Vec<Inst>) {
    match node {
        Node::Char(c) => out.push(Inst::Char(*c)),
        Node::Any => out.push(Inst::Any),
        Node::Class(class) => out.push(Inst::Class(class.clone())),
        Node::Start => out.push(Inst::Start),
        Node::End => out.push(Inst::End),
        Node::Boundary => out.push(Inst::Boundary),
        Node::Concat(nodes) => nodes.iter().for_each(|n| compile(n, out)),
        Node::Alt(options) => {
            // split a, next; a; jump end; next: split b, …
            let mut jumps = Vec::new();
            for (i, option) in options.iter().enumerate() {
                if i + 1 < options.len() {
                    let split = out.len();
                    out.push(Inst::Split(split + 1, 0));
                    compile(option, out);
                    jumps.push(out.len());
                    out.push(Inst::Jump(0));
                    let next = out.len();
                    out[split] = Inst::Split(split + 1, next);
                } else {
                    compile(option, out);
                }
            }
            let end = out.len();
            for jump in jumps {
                out[jump] = Inst::Jump(end);
            }
        }
        Node::Repeat(inner, min, max) => {
            for _ in 0..*min {
                compile(inner, out);
            }
            match max {
                None => {
                    // loop: split body, end; body; jump loop
                    let start = out.len();
                    out.push(Inst::Split(start + 1, 0));
                    compile(inner, out);
                    out.push(Inst::Jump(start));
                    let end = out.len();
                    out[start] = Inst::Split(start + 1, end);
                }
                Some(max) => {
                    let mut splits = Vec::new();
                    for _ in *min..*max {
                        splits.push(out.len());
                        out.push(Inst::Split(out.len() + 1, 0));
                        compile(inner, out);
                    }
                    let end = out.len();
                    for split in splits {
                        out[split] = Inst::Split(split + 1, end);
                    }
                }
            }
        }
    }
}

struct Parser<'a> {
    chars: &'a [char],
    at: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn alternation(&mut self) -> Result<Node, String> {
        let mut options = vec![self.concat()?];
        while self.peek() == Some('|') {
            self.at += 1;
            options.push(self.concat()?);
        }
        Ok(if options.len() == 1 {
            options.remove(0)
        } else {
            Node::Alt(options)
        })
    }

    fn concat(&mut self) -> Result<Node, String> {
        let mut nodes = Vec::new();
        while let Some(c) = self.peek() {
            if c == '|' || c == ')' {
                break;
            }
            let atom = self.atom()?;
            nodes.push(self.repeats(atom)?);
        }
        Ok(Node::Concat(nodes))
    }

    fn repeats(&mut self, mut node: Node) -> Result<Node, String> {
        loop {
            let (min, max) = match self.peek() {
                Some('*') => (0, None),
                Some('+') => (1, None),
                Some('?') => (0, Some(1)),
                // `counts` moves past the braces itself.
                Some('{') => match self.counts() {
                    Some(counts) => {
                        self.at -= 1;
                        counts
                    }
                    None => return Ok(node),
                },
                _ => return Ok(node),
            };
            self.at += 1;
            // Lazy and possessive marks change nothing for a yes or no.
            if matches!(self.peek(), Some('?' | '+')) {
                self.at += 1;
            }
            if max.is_some_and(|max| max < min) || min > 1000 || max.is_some_and(|m| m > 1000) {
                return Err("a repeat's counts are out of order or too large".into());
            }
            node = Node::Repeat(Box::new(node), min, max);
        }
    }

    /// `{n}`, `{n,}`, `{n,m}`, read when it's one; the position moves
    /// past it.
    fn counts(&mut self) -> Option<(usize, Option<usize>)> {
        let rest: String = self.chars[self.at + 1..].iter().collect();
        let close = rest.find('}')?;
        let inside = &rest[..close];
        let (min, max) = match inside.split_once(',') {
            Some((min, "")) => (min.trim().parse().ok()?, None),
            Some((min, max)) => (min.trim().parse().ok()?, Some(max.trim().parse().ok()?)),
            None => {
                let n = inside.trim().parse().ok()?;
                (n, Some(n))
            }
        };
        self.at += 1 + inside.chars().count() + 1;
        Some((min, max))
    }

    fn atom(&mut self) -> Result<Node, String> {
        let c = self.peek().ok_or("the expression ends too soon")?;
        self.at += 1;
        Ok(match c {
            '(' => {
                if self.chars[self.at..].starts_with(&['?', ':']) {
                    self.at += 2;
                } else if self.chars[self.at..].starts_with(&['?', '<']) {
                    // A named group: the name doesn't matter here.
                    while let Some(c) = self.peek() {
                        self.at += 1;
                        if c == '>' {
                            break;
                        }
                    }
                }
                let inner = self.alternation()?;
                if self.peek() != Some(')') {
                    return Err("a group isn't closed".into());
                }
                self.at += 1;
                inner
            }
            '[' => Node::Class(self.class()?),
            '.' => Node::Any,
            '^' => Node::Start,
            '$' => Node::End,
            '\\' => self.escape()?,
            '*' | '+' | '?' => return Err(format!("nothing to repeat before '{c}'")),
            c => Node::Char(c),
        })
    }

    fn escape(&mut self) -> Result<Node, String> {
        let c = self.peek().ok_or("the expression ends with \\")?;
        self.at += 1;
        let class = |item| {
            Node::Class(Class {
                negated: false,
                items: vec![item],
            })
        };
        Ok(match c {
            'd' => class(Item::Digit(true)),
            'D' => class(Item::Digit(false)),
            'w' => class(Item::Word(true)),
            'W' => class(Item::Word(false)),
            's' => class(Item::Space(true)),
            'S' => class(Item::Space(false)),
            'b' => Node::Boundary,
            'n' => Node::Char('\n'),
            't' => Node::Char('\t'),
            'r' => Node::Char('\r'),
            c => Node::Char(c),
        })
    }

    fn class(&mut self) -> Result<Class, String> {
        let mut class = Class {
            negated: false,
            items: Vec::new(),
        };
        if self.peek() == Some('^') {
            class.negated = true;
            self.at += 1;
        }
        let mut first = true;
        loop {
            let c = self.peek().ok_or("a [class] isn't closed")?;
            self.at += 1;
            if c == ']' && !first {
                return Ok(class);
            }
            first = false;
            let lo = if c == '\\' {
                let e = self.peek().ok_or("a [class] isn't closed")?;
                self.at += 1;
                match e {
                    'd' | 'D' | 'w' | 'W' | 's' | 'S' => {
                        let yes = e.is_lowercase();
                        class.items.push(match e.to_ascii_lowercase() {
                            'd' => Item::Digit(yes),
                            'w' => Item::Word(yes),
                            _ => Item::Space(yes),
                        });
                        continue;
                    }
                    'n' => '\n',
                    't' => '\t',
                    e => e,
                }
            } else {
                c
            };
            if self.peek() == Some('-') && self.chars.get(self.at + 1).is_some_and(|&n| n != ']') {
                self.at += 1;
                let mut hi = self.peek().ok_or("a [class] isn't closed")?;
                self.at += 1;
                if hi == '\\' {
                    hi = self.peek().ok_or("a [class] isn't closed")?;
                    self.at += 1;
                }
                class.items.push(Item::Range(lo, hi));
            } else {
                class.items.push(Item::Range(lo, lo));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(pattern: &str, text: &str) -> bool {
        Regex::new(pattern, false).unwrap().is_match(text)
    }

    #[test]
    fn matches_what_log_searches_use() {
        assert!(m("error", "an error here"));
        assert!(!m("error", "an Error here"));
        assert!(Regex::new("error", true).unwrap().is_match("an ERROR"));
        assert!(m("^GET /api", "GET /api/users"));
        assert!(!m("^GET", " GET"));
        assert!(m("ms$", "took 12ms"));
        assert!(m(r"\d{3} \d+ms", "200 12ms"));
        assert!(!m(r"^\d{3}$", "2000"));
        assert!(m("(timeout|refused)", "connection refused"));
        assert!(m("a.*b", "a xyz b"));
        assert!(m("colou?r", "color"));
        assert!(m("[A-Z]{2,3}-[0-9]+", "ticket AB-12"));
        assert!(m("[^a-z ]", "abc 1"));
        assert!(!m("[^a-z ]", "abc d"));
        assert!(m(r"\bid\b", "the id is"));
        assert!(!m(r"\bid\b", "idle"));
        assert!(m("(?:ab)+c", "xxababc"));
        assert!(m("", "anything"));
        assert!(m(r"a\.b", "a.b") && !m(r"a\.b", "axb"));
    }

    #[test]
    fn long_lines_dont_hurt() {
        let line = "a".repeat(200_000) + "b";
        assert!(m("(a|aa)*b", &line));
        assert!(!m("(a|aa)*c$", &line));
    }

    #[test]
    fn refuses_what_isnt_an_expression() {
        assert!(Regex::new("(open", false).is_err());
        assert!(Regex::new("*a", false).is_err());
        assert!(Regex::new("[abc", false).is_err());
    }
}
