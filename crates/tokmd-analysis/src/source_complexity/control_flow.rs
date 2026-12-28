//! Rust signature and control-flow heuristics over masked source lines.

/// Functions and impl blocks both permit const expressions inside their
/// headers. A brace inside such an expression does not open the body.
#[derive(Default)]
pub(super) struct Header {
    parameters: usize,
    generics: usize,
    const_braces: usize,
    tail: HeaderTail,
}

/// Keep type macros such as "ty! { u8 }" inside the signature. The never
/// type "-> !" has no identifier before its bang.
#[derive(Default)]
enum HeaderTail {
    #[default]
    Other,
    Identifier,
    Macro,
}

impl Header {
    pub(super) fn ends_at(&mut self, ch: char, previous: Option<char>) -> bool {
        let macro_group = matches!(self.tail, HeaderTail::Macro);
        if !ch.is_whitespace() {
            self.tail = match ch {
                '!' if matches!(self.tail, HeaderTail::Identifier) => HeaderTail::Macro,
                _ if unicode_ident::is_xid_continue(ch) => HeaderTail::Identifier,
                _ => HeaderTail::Other,
            };
        }
        if self.const_braces > 0 {
            match ch {
                '{' => self.const_braces += 1,
                '}' => self.const_braces -= 1,
                _ => {}
            }
        } else {
            match ch {
                '(' | '[' => self.parameters += 1,
                ')' | ']' => self.parameters = self.parameters.saturating_sub(1),
                '<' if self.parameters == 0 => self.generics += 1,
                '>' if self.parameters == 0 && previous != Some('-') => {
                    self.generics = self.generics.saturating_sub(1);
                }
                '{' if self.parameters > 0 || self.generics > 0 || macro_group => {
                    self.const_braces = 1;
                }
                '{' | ';' if self.parameters == 0 && self.generics == 0 => return true,
                _ => {}
            }
        }
        false
    }
}

/// Inspect the next token even if a line break or a masked comment
/// separates it from the operator. Only a line's last token looks ahead.
fn next_code<'a>(rest: &'a str, following: &[&'a str]) -> &'a str {
    std::iter::once(rest)
        .chain(following.iter().copied())
        .map(str::trim_start)
        .find(|s| !s.is_empty())
        .unwrap_or_default()
}

fn starts_with_word(text: &str, word: &str) -> bool {
    text.strip_prefix(word)
        .is_some_and(|tail| !tail.starts_with(unicode_ident::is_xid_continue))
}

/// Rust can use "for" both to introduce a loop and to name the target
/// of a trait implementation. The latter can span several source lines.
#[derive(Default)]
pub(crate) struct RustControlFlow {
    impl_header: Option<Header>,
    expects_expression: bool,
}

impl RustControlFlow {
    /// Count whole words on a masked line. A literal or a comment may leave
    /// a keyword as the last token, and whitespace after it is optional.
    pub(crate) fn count(&mut self, line: &str, following: &[&str]) -> usize {
        let mut count = 0;
        let mut chars = line.char_indices().peekable();
        let mut previous = None;
        while let Some((start, ch)) = chars.next() {
            if let Some(header) = &mut self.impl_header
                && header.ends_at(ch, previous)
            {
                self.impl_header = None;
            }
            previous = Some(ch);
            if !unicode_ident::is_xid_continue(ch) {
                continue;
            }

            while chars
                .next_if(|&(_, c)| unicode_ident::is_xid_continue(c))
                .is_some()
            {}
            let end = chars.peek().map_or(line.len(), |&(offset, _)| offset);
            let (before, tail) = line.split_at(start);
            let (word, after) = tail.split_at(end - start);
            if before.ends_with("r#")
                || !matches!(word, "impl" | "if" | "for" | "while" | "match" | "loop")
            {
                continue;
            }
            // A bare macro argument such as stringify!(impl) is just a token.
            let next = next_code(after, following);
            if next.starts_with([')', ']', '}', ',', ';']) {
                continue;
            }
            match word {
                "impl" => {
                    self.impl_header.get_or_insert_with(Header::default);
                }
                // 'for' in a trait implementation or a higher-ranked bound.
                "for" if self.impl_header.is_some() || next.starts_with('<') => {}
                _ => count += 1,
            }
        }
        count
    }

    /// Distinguish an empty closure parameter list from a logical OR. Keep
    /// the previous token for operators at the start of a continuation line.
    pub(crate) fn logical_ors(&mut self, line: &str) -> usize {
        let count = line
            .match_indices("||")
            .filter(|&(offset, _)| {
                let before = line.split_at(offset).0.trim_end();
                if before.is_empty() {
                    !self.expects_expression
                } else {
                    !expects_expression(before)
                }
            })
            .count();
        let end = line.trim_end();
        if !end.is_empty() {
            self.expects_expression = expects_expression(end);
        }
        count
    }

    /// Function scores also count each match arm.
    pub(crate) fn cyclomatic(&mut self, line: &str, following: &[&str]) -> usize {
        self.decisions(line, following) + line.matches("=>").count()
    }

    /// The clipped-file fallback has the same weights except for match arms.
    pub(crate) fn decisions(&mut self, line: &str, following: &[&str]) -> usize {
        self.count(line, following)
            + line.matches("&&").count()
            + self.logical_ors(line)
            + rust_try_operators(line, following)
    }
}

fn expects_expression(prefix: &str) -> bool {
    match prefix.as_bytes().last() {
        Some(b'(' | b'[' | b'{' | b',' | b';' | b':') => true,
        // A masked comparison operand can leave just the operator before
        // a logical OR. Only a standalone assignment can start a closure.
        Some(b'=') => prefix
            .strip_suffix('=')
            .is_some_and(|s| !s.ends_with(['=', '!', '<', '>'])),
        Some(b'>') => prefix.ends_with("=>"),
        Some(b'|') => prefix.ends_with("||"),
        Some(b'e' | b'n' | b'c') => ["move", "return", "async"].iter().any(|word| {
            prefix.strip_suffix(word).is_some_and(|leading| {
                !leading.ends_with(unicode_ident::is_xid_continue) && !leading.ends_with("r#")
            })
        }),
        _ => false,
    }
}

/// Rust's postfix `?` can precede a method, an index, another try or an
/// operator. Skip relaxed bounds such as `T: ?Sized` and `T: Send + ? Sized`.
fn rust_try_operators(line: &str, following: &[&str]) -> usize {
    line.match_indices('?')
        .filter(|&(offset, _)| {
            let (before, rest) = line.split_at(offset);
            let (_, after) = rest.split_at(1);
            // A cast can be adjacent to the operator, as in x?as u16.
            !before.trim_end().ends_with([':', '#', '+'])
                && !starts_with_word(next_code(after, following), "Sized")
                && (!after.starts_with(unicode_ident::is_xid_continue)
                    || starts_with_word(after, "as")
                    || starts_with_word(after, "else"))
        })
        .count()
}
