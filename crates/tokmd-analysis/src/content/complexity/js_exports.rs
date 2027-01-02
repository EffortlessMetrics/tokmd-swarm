//! Line-oriented JavaScript and TypeScript export heuristics.
//!
//! Count the implementation once. The first brace can belong to parameter
//! destructuring, a default value, a generic constraint or a return type.
//! File totals, function details and complexity scores share these bounds.

mod jsx;

/// A declaration (or an example in a comment) consumes lines but has no body.
pub(crate) struct Export<'a> {
    pub(crate) name: Option<&'a str>,
    pub(crate) end: usize,
}

/// The line cursor preserves multiline comments and template strings between
/// exports. Each caller walks forward, skipping the lines it has consumed.
#[derive(Default)]
pub(crate) struct Exports {
    next: usize,
    typescript: bool,
    lexer: Lexer,
}

impl Exports {
    pub(crate) fn new(language: &str) -> Self {
        let mut exports = Self {
            typescript: matches!(language, "typescript" | "tsx"),
            ..Self::default()
        };
        exports.lexer.jsx = jsx::Markup::new(language);
        exports
    }

    pub(crate) fn at<'a>(&mut self, lines: &[&'a str], start: usize) -> Option<Export<'a>> {
        let line = lines.get(start)?;
        // An arrow returning an object type has no implementation. Keep the
        // alias out of the ordinary JavaScript arrow fallback. The lexer still
        // reads this line on its way to the next function export.
        if self.typescript && type_alias(line) {
            return Some(Export {
                name: None,
                end: start,
            });
        }
        let name = export_name(line)?;
        for (offset, text) in lines.get(self.next..start)?.iter().enumerate() {
            let following = lines.get(self.next + offset + 1..).unwrap_or_default();
            self.lexer.finish(text.as_bytes(), following);
        }
        self.next = start;
        if self.lexer.outside_code() {
            return Some(Export {
                name: None,
                end: start,
            });
        }

        let mut signature = Signature::default();
        let mut depth = 0usize;
        for (i, text) in lines.iter().enumerate().skip(start) {
            // Semicolon-free overloads cannot borrow another function's body.
            if i > start
                && !self.lexer.outside_code()
                && (export_name(text).is_some()
                    || depth == 0
                        && signature.nested.is_empty()
                        && signature.can_end
                        && matches!(
                            text.split_whitespace().next(),
                            Some(
                                "export"
                                    | "function"
                                    | "class"
                                    | "const"
                                    | "let"
                                    | "var"
                                    | "interface"
                                    | "type"
                            )
                        ))
            {
                return Some(Export {
                    name: None,
                    end: i - 1,
                });
            }
            self.next = i + 1;
            let following = lines.get(i + 1..).unwrap_or_default();
            let mut input = text.as_bytes();
            while let Some(token) = self.lexer.token(&mut input, following) {
                if depth == 0 {
                    if signature.opens_body(token) {
                        if let Some(jsx) = &mut self.lexer.jsx {
                            jsx.enter_body();
                        }
                        depth = 1;
                    } else if token == b";" && signature.nested.is_empty() {
                        self.lexer.finish(input, following);
                        return Some(Export { name: None, end: i });
                    }
                } else if token == b"{" {
                    depth += 1;
                } else if token == b"}" {
                    depth -= 1;
                    if depth == 0 {
                        self.lexer.finish(input, following);
                        return Some(Export {
                            name: Some(name),
                            end: i,
                        });
                    }
                }
            }
        }
        // An incomplete declaration is not an implementation. Consume the
        // rest once, including pathological unterminated input.
        Some(Export {
            name: None,
            end: lines.len().saturating_sub(1),
        })
    }
}

fn type_alias(text: &str) -> bool {
    let mut words = text.split_whitespace();
    let mut first = words.next();
    if first == Some("export") {
        first = words.next();
    }
    if first == Some("declare") {
        first = words.next();
    }
    first == Some("type")
        && words
            .next()
            .and_then(|word| word.chars().next())
            .is_some_and(|c| c.is_alphabetic() || matches!(c, '_' | '$'))
        && text.contains('=')
}

pub(crate) fn export_name(text: &str) -> Option<&str> {
    let mut tokens = text.split_whitespace();
    if tokens.next()? != "export" {
        return None;
    }
    let mut word = tokens.next()?;
    if word == "default" {
        word = tokens.next()?;
    }
    if word == "async" {
        word = tokens.next()?;
    }
    let ident = match word {
        "function" | "function*" => tokens.next()?,
        _ => word.strip_prefix("function*")?,
    };
    let ident = match ident {
        "*" => tokens.next()?,
        _ => ident.trim_start_matches('*'),
    };
    let first = ident.chars().next()?;
    if !first.is_alphabetic() && !matches!(first, '_' | '$') {
        return None;
    }
    ident
        .split(|c: char| !c.is_alphanumeric() && !matches!(c, '_' | '$'))
        .next()
}

#[derive(Default)]
struct Signature {
    nested: Vec<u8>,
    parameters: bool,
    can_end: bool,
}

impl Signature {
    fn opens_body(&mut self, token: &[u8]) -> bool {
        if self.nested.is_empty() {
            if token == b"{" && self.parameters && self.can_end {
                return true;
            }
            if token == b"(" {
                self.parameters = true;
            }
        }
        match token {
            b"(" => self.nested.push(b')'),
            b"[" => self.nested.push(b']'),
            b"{" => self.nested.push(b'}'),
            b"<" if self.nested.is_empty() || self.nested.last() == Some(&b'>') => {
                self.nested.push(b'>')
            }
            [end] if self.nested.last() == Some(end) => {
                self.nested.pop();
            }
            _ => {}
        }
        self.can_end = !matches!(
            token,
            b":" | b"|" | b"&" | b"?" | b"," | b"=>" | b"is" | b"keyof" | b"extends" | b"readonly"
        );
        false
    }
}

#[derive(Default)]
struct Lexer {
    // Block comments and quoted text can span physical lines.
    open: Option<u8>,
    pattern_allowed: bool,
    after_dot: bool,
    jsx: Option<jsx::Markup>,
    // A failed search exhausted this line. Don't rescan the same suffix
    // for each escaped quote in JSX text or slash in an open class.
    unmatched: Vec<u8>,
}

impl Lexer {
    fn outside_code(&self) -> bool {
        self.open.is_some() || self.jsx.as_ref().is_some_and(jsx::Markup::outside_code)
    }

    fn finish(&mut self, mut line: &[u8], following: &[&str]) {
        while self.token(&mut line, following).is_some() {}
    }

    // Non-ASCII identifier bytes remain together. Only ASCII delimiters are
    // structural, so positions never require indexing a UTF-8 string.
    fn token<'a>(&mut self, input: &mut &'a [u8], following: &[&str]) -> Option<&'a [u8]> {
        while let Some((&ch, tail)) = input.split_first() {
            let source = *input;
            *input = tail;
            if let Some(open) = self.open {
                if open == b'*' {
                    if ch == b'*'
                        && let Some(end) = tail.strip_prefix(b"/")
                    {
                        *input = end;
                        self.open = None;
                    }
                } else if ch == b'\\' {
                    *input = tail.get(1..).unwrap_or_default();
                } else if ch == open {
                    self.open = None;
                    self.pattern_allowed = false;
                    // A string may itself be the complete return type.
                    return Some(b"literal");
                }
                continue;
            }
            if ch.is_ascii_whitespace() {
                continue;
            }
            if let Some(jsx) = &mut self.jsx
                && jsx.skip(ch, input, self.pattern_allowed, following)
            {
                self.pattern_allowed = false;
                self.after_dot = false;
                continue;
            }
            if ch == b'/' {
                if tail.starts_with(b"/") {
                    *input = &[];
                    break;
                }
                if let Some(rest) = tail.strip_prefix(b"*") {
                    self.open = Some(b'*');
                    *input = rest;
                    continue;
                }
                if self.pattern_allowed && !self.unmatched.contains(&ch) {
                    if let Some(rest) = after_pattern(tail) {
                        *input = rest;
                        self.pattern_allowed = false;
                        return Some(b"literal");
                    }
                    self.unmatched.push(ch);
                }
            }
            if matches!(ch, b'\'' | b'"' | b'\x60') {
                // A stray apostrophe in JSX text cannot start a quoted
                // string that crosses an unescaped line break.
                if ch != b'\x60' {
                    if self.unmatched.contains(&ch) {
                        continue;
                    }
                    if !ends_or_continues(ch, tail) {
                        self.unmatched.push(ch);
                        continue;
                    }
                }
                self.open = Some(ch);
                continue;
            }
            let n = if source.starts_with(b"...") {
                3
            } else if source.starts_with(b"=>")
                || source.starts_with(b"++")
                || source.starts_with(b"--")
            {
                2
            } else {
                source
                    .iter()
                    .take_while(|c| c.is_ascii_alphanumeric() || matches!(**c, b'_' | b'$' | 128..))
                    .count()
                    .max(1)
            };
            let (token, rest) = source.split_at_checked(n)?;
            *input = rest;
            // Treat "readonly" after a property access as a member name.
            let member =
                self.after_dot && (ch.is_ascii_alphabetic() || matches!(ch, b'_' | b'$' | 128..));
            self.after_dot = token == b".";
            let token = if member { b"member".as_slice() } else { token };
            // Prefix negation and increment preserve an expression start.
            // TS postfix assertions and postfix increments preserve a value.
            if !matches!(token, b"!" | b"++" | b"--") {
                self.pattern_allowed = starts_expression(token);
            }
            if let Some(jsx) = &mut self.jsx {
                jsx.observe(token);
            }
            return Some(token);
        }
        self.unmatched.clear();
        None
    }
}

fn starts_expression(token: &[u8]) -> bool {
    matches!(
        token,
        b"=" | b"("
            | b":"
            | b","
            | b"["
            | b"{"
            | b"?"
            | b";"
            | b"&"
            | b"|"
            | b"=>"
            | b"..."
            | b"+"
            | b"-"
            | b"*"
            | b"/"
            | b"%"
            | b"^"
            | b"~"
            | b"<"
            | b">"
            | b"return"
            | b"case"
            | b"throw"
            | b"yield"
            | b"void"
            | b"typeof"
            | b"await"
            | b"delete"
            | b"instanceof"
            | b"in"
            | b"new"
    )
}

fn ends_or_continues(quote: u8, line: &[u8]) -> bool {
    let mut escaped = false;
    for &ch in line {
        if !escaped && ch == quote {
            return true;
        }
        escaped = !escaped && ch == b'\\';
    }
    escaped
}

/// Recognize a same-line regex after an expression introducer. Ignore
/// escaped delimiters and slashes inside character classes.
fn after_pattern(mut rest: &[u8]) -> Option<&[u8]> {
    let mut class = false;
    while let Some((&ch, tail)) = rest.split_first() {
        rest = tail;
        match ch {
            b'\\' => rest = tail.get(1..)?,
            b'[' => class = true,
            b']' => class = false,
            b'/' if !class => return Some(rest),
            _ => {}
        }
    }
    None
}
