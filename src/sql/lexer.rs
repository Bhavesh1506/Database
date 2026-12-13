use super::{SqlResult, syntax};
#[derive(Debug, PartialEq)]
pub enum Kind {
    Word,
    Quoted,
    Text,
    Number,
    Symbol,
    End,
}
#[derive(Debug)]
pub struct Token {
    pub kind: Kind,
    pub text: String,
    pub at: usize,
}
pub fn tokens(input: &str) -> SqlResult<Vec<Token>> {
    if input.len() > 1_048_576 {
        return Err(syntax(0, "SQL input exceeds 1 MiB"));
    }
    let mut it = input.char_indices().peekable();
    let mut out = Vec::new();
    while let Some((at, c)) = it.next() {
        if c.is_whitespace() {
            continue;
        }
        if c == '-' && it.next_if(|x| x.1 == '-').is_some() {
            for (_, x) in it.by_ref() {
                if x == '\n' {
                    break;
                }
            }
            continue;
        }
        if c == '/' && it.next_if(|x| x.1 == '*').is_some() {
            loop {
                match it.next() {
                    None => return Err(syntax(at, "unfinished comment")),
                    Some((_, '*')) if it.next_if(|x| x.1 == '/').is_some() => break,
                    _ => {}
                }
            }
            continue;
        }
        let mut text = String::new();
        let kind = if c == '\'' || c == '"' {
            loop {
                let Some((_, ch)) = it.next() else {
                    return Err(syntax(at, "unfinished quote"));
                };
                if ch == c && it.next_if(|x| x.1 == c).is_none() {
                    break;
                }
                text.push(ch);
            }
            if c == '"' { Kind::Quoted } else { Kind::Text }
        } else if c == '_' || c.is_alphabetic() {
            text.push(c);
            while let Some((_, x)) = it.next_if(|x| x.1 == '_' || x.1.is_alphanumeric()) {
                text.push(x);
            }
            text.make_ascii_lowercase();
            Kind::Word
        } else if c.is_ascii_digit() {
            text.push(c);
            while let Some((_, x)) = it.next_if(|x| x.1.is_ascii_digit()) {
                text.push(x);
            }
            Kind::Number
        } else if "(),.;=<>!+-*/%".contains(c) {
            text.push(c);
            if "<>!".contains(c)
                && let Some((_, x)) = it.next_if(|x| x.1 == '=' || c == '<' && x.1 == '>')
            {
                text.push(x);
            }
            Kind::Symbol
        } else {
            return Err(syntax(at, format!("unexpected character {c:?}")));
        };
        if out.len() >= 65536 {
            return Err(syntax(at, "too many SQL tokens"));
        }
        out.push(Token { kind, text, at });
    }
    out.push(Token {
        kind: Kind::End,
        text: String::new(),
        at: input.len(),
    });
    Ok(out)
}

/// Interactive input is complete only at a real terminator or a blank/comment line.
pub fn complete(input: &str) -> SqlResult<bool> {
    match tokens(input) {
        Err(super::SqlError::Syntax { message, .. }) if message.starts_with("unfinished") => {
            Ok(false)
        }
        Err(e) => Err(e),
        Ok(ts) => Ok(ts.len() == 1
            || (ts[ts.len() - 2].kind == Kind::Symbol && ts[ts.len() - 2].text == ";")),
    }
}

/// Split a script using the same quote and comment rules as parsing.
pub fn statements(input: &str) -> SqlResult<Vec<&str>> {
    let mut parts = Vec::new();
    let mut start = None;
    for t in tokens(input)? {
        if t.kind == Kind::End || t.kind == Kind::Symbol && t.text == ";" {
            if let Some(begin) = start.take() {
                parts.push(&input[begin..t.at]);
            }
        } else if start.is_none() {
            start = Some(t.at);
        }
    }
    Ok(parts)
}
