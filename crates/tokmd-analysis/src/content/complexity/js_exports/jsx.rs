//! Skip JSX text, including apostrophes, URLs and comment-like prose.
//! Embedded expressions return to the normal JS token scanner.

pub(super) struct Markup {
    typescript: bool,
    member_start: bool,
    block_next: bool,
    after_contextual_name: bool,
    groups: Vec<Group>,
    stack: Vec<Part>,
}

enum Group {
    Members,
    JsxExpression { assertion: bool },
    ExpressionsOrStatements,
}

enum Part {
    Tag(usize),
    Text,
    Closing,
    Expr(usize),
}

impl Part {
    // A component can take type arguments, as in <Select<Item> />.
    fn type_argument(&mut self, ch: u8, input: &mut &[u8]) -> bool {
        let Self::Tag(depth) = self else { return false };
        match ch {
            b'<' => *depth += 1,
            // An arrow inside a type argument does not end its list.
            b'=' if *depth > 0 => {
                if let Some(after) = input.strip_prefix(b">") {
                    *input = after;
                }
            }
            b'>' if *depth > 0 => *depth -= 1,
            _ => return false,
        }
        true
    }
}

impl Markup {
    pub(super) fn new(language: &str) -> Option<Self> {
        matches!(language, "jsx" | "tsx").then_some(Self {
            typescript: language == "tsx",
            member_start: false,
            block_next: false,
            after_contextual_name: false,
            groups: Vec::new(),
            stack: Vec::new(),
        })
    }

    pub(super) fn observe(&mut self, token: &[u8]) {
        if !self.typescript {
            return;
        }
        self.observe_group(token);
        // A type assertion in an attribute can itself be a function type.
        // Keep it scoped to this expression and this conditional arm.
        if let Some(Group::JsxExpression { assertion }) = self.groups.last_mut() {
            match token {
                b"as" | b"satisfies" => *assertion = true,
                // An arrow immediately after either word makes it a
                // parameter name. Comments between tokens are allowed.
                b"=>" if self.after_contextual_name => *assertion = false,
                b"?" | b":" | b"," | b";" => *assertion = false,
                _ => {}
            }
        }
        self.after_contextual_name = matches!(token, b"as" | b"satisfies");
        // A direct JSX callback starts a statement block. A nested arrow
        // in its parameter type may instead return an object type.
        self.block_next = matches!(token, b")" | b"do" | b"else" | b"try" | b"finally")
            || (token == b"=>"
                && matches!(
                    self.groups.last(),
                    Some(Group::JsxExpression { assertion: false })
                ));
        self.member_start = matches!(self.groups.last(), Some(Group::Members))
            && matches!(token, b"{" | b"," | b";" | b"new");
    }

    fn observe_group(&mut self, token: &[u8]) {
        // In TSX a colon can finish a call or construct signature inside
        // a type member list. A comma in an array or call cannot introduce
        // such a member. Restore the enclosing group on every close.
        match token {
            b"(" | b"[" => self.groups.push(Group::ExpressionsOrStatements),
            b"{" if matches!(self.stack.last(), Some(Part::Expr(1))) => {
                self.groups.push(Group::JsxExpression { assertion: false })
            }
            b"{" if self.block_next => self.groups.push(Group::ExpressionsOrStatements),
            b"{" => self.groups.push(Group::Members),
            b")" | b"]" | b"}" => {
                self.groups.pop();
            }
            _ => {}
        }
    }

    pub(super) fn enter_body(&mut self) {
        // A return annotation can separate the parameter list and body.
        if let Some(group) = self.groups.last_mut() {
            *group = Group::ExpressionsOrStatements;
        }
        self.member_start = false;
    }

    pub(super) fn outside_code(&self) -> bool {
        matches!(
            self.stack.last(),
            Some(Part::Tag(_) | Part::Text | Part::Closing)
        )
    }

    // Consume only markup. Keep the braces around embedded JS visible
    // to the enclosing function, and let the caller process quotes in tags.
    pub(super) fn skip(
        &mut self,
        ch: u8,
        input: &mut &[u8],
        expression: bool,
        following: &[&str],
    ) -> bool {
        let tail = *input;
        match self.stack.last_mut() {
            Some(Part::Closing) => {
                if ch == b'>' {
                    self.stack.pop();
                }
            }
            Some(Part::Tag(_)) => return self.in_tag(ch, input),
            Some(part @ Part::Text) => match ch {
                b'<' if tail.starts_with(b"/") => *part = Part::Closing,
                b'<' => self.stack.push(Part::Tag(0)),
                b'{' => return self.begin_expression(),
                _ => {}
            },
            Some(Part::Expr(_)) | None => {
                return self.embedded_code(ch, tail, expression, following);
            }
        }
        true
    }

    fn in_tag(&mut self, ch: u8, input: &mut &[u8]) -> bool {
        let Some(part) = self.stack.last_mut() else {
            return false;
        };
        if part.type_argument(ch, input) {
            return true;
        }
        match ch {
            b'/' if input.starts_with(b">") => *part = Part::Closing,
            b'>' => *part = Part::Text,
            b'{' => return self.begin_expression(),
            b'\'' | b'"' => return false,
            _ => {}
        }
        true
    }

    fn embedded_code(&mut self, ch: u8, tail: &[u8], expression: bool, following: &[&str]) -> bool {
        match self.stack.last_mut() {
            Some(Part::Expr(depth)) if ch == b'{' => {
                *depth += 1;
                return false;
            }
            Some(Part::Expr(depth)) if ch == b'}' => {
                *depth -= 1;
                if *depth == 0 {
                    self.stack.pop();
                }
                return false;
            }
            _ if ch == b'<'
                && expression
                && starts_tag(tail, following, self.typescript, self.member_start) =>
            {
                self.stack.push(Part::Tag(0))
            }
            _ => return false,
        }
        true
    }

    fn begin_expression(&mut self) -> bool {
        self.stack.push(Part::Expr(1));
        false
    }
}

fn tag_name(tail: &[u8]) -> &[u8] {
    tail.split(|ch| {
        !ch.is_ascii_alphanumeric() && !matches!(ch, b'_' | b'$' | b'.' | b':' | b'-' | 128..)
    })
    .next()
    .unwrap_or_default()
}

fn starts_tag(tail: &[u8], following: &[&str], typescript: bool, member_start: bool) -> bool {
    if tail.starts_with(b">") {
        return true;
    }
    let name = tag_name(tail);
    if name.is_empty() {
        return false;
    }
    // JSX has no type parameters. Text such as (12:00): is ordinary prose.
    if !typescript {
        return true;
    }
    let mut chunks = std::iter::once(tail.strip_prefix(name).unwrap_or_default())
        .chain(following.iter().map(|line| line.as_bytes()))
        .map(<[u8]>::trim_ascii_start)
        .filter(|chunk| !chunk.is_empty());
    let Some(rest) = chunks.next() else {
        return false;
    };
    // Generic arrows can use <T,>, <T = U> or <T extends U>.
    if rest.starts_with(b",")
        || rest.starts_with(b"=")
        || rest
            .strip_prefix(b"extends")
            .is_some_and(|s| s.is_empty() || s.first().is_some_and(u8::is_ascii_whitespace))
    {
        return false;
    }
    let Some(after) = rest.strip_prefix(b">") else {
        return true;
    };
    // A bare <T> may introduce a call signature. Look only at its
    // immediate argument list, never at unrelated closing tags in the file.
    let text = std::iter::once(after)
        .chain(chunks)
        .flatten()
        .copied()
        .filter(|ch| !ch.is_ascii_whitespace());
    !call_signature(text, member_start)
}

fn call_signature(mut text: impl Iterator<Item = u8>, member_start: bool) -> bool {
    if text.next() != Some(b'(') {
        return false;
    }
    let mut depth = 1usize;
    let mut typed = false;
    for ch in text.by_ref() {
        match ch {
            b'(' => depth += 1,
            b')' if depth == 1 => {
                return signature_suffix(text, member_start);
            }
            b')' => depth -= 1,
            b':' => typed = true,
            // Stop at the next angle delimiter, even on malformed input.
            // A parameter type may itself be generic, as in (arg: Box<T>).
            b'<' => return typed,
            b'>' => return true,
            _ => {}
        }
    }
    false
}

fn signature_suffix(mut text: impl Iterator<Item = u8>, member_start: bool) -> bool {
    match text.next() {
        Some(b'=') => text.next() == Some(b'>'),
        Some(b':') => member_start,
        _ => false,
    }
}
