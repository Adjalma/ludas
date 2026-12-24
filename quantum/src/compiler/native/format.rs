//! Formatação conservadora do núcleo nativo, sem carregar módulos ou executar código.
use super::{parse_unit, Checked, Parser};

fn flush(out: &mut String, line: &mut String, depth: usize) {
    if !line.is_empty() {
        out.extend(std::iter::repeat_n(' ', depth * 4));
        out.push_str(line);
        out.push('\n');
        line.clear();
    }
}

fn token(s: &str) -> &str {
    if s.starts_with("//") {
        return s;
    }
    if let Some(body) = s.strip_prefix("e\"") {
        let mut stream = serde_json::Deserializer::from_str(&s[1..]).into_iter::<String>();
        if let Some(Ok(_)) = stream.next() {
            return &s[..1 + stream.byte_offset()];
        }
        return &s[..s.len() - body.len()];
    }
    if let Some(body) = s.strip_prefix('"') {
        return &s[..body.find('"').map_or(s.len(), |n| n + 2)];
    }
    for pair in ["::", "==", "!=", ">=", "<=", "->", "&&", "||", ".."] {
        if s.starts_with(pair) {
            return &s[..2];
        }
    }
    let word = |c: char| c == '_' || c.is_alphanumeric();
    let first = s.chars().next().unwrap();
    if word(first) {
        &s[..s.find(|c| !word(c)).unwrap_or(s.len())]
    } else {
        &s[..first.len_utf8()]
    }
}

pub fn format_source(source: &str) -> Checked<String> {
    let before = parse_unit(source, None)?;
    let mut out = String::with_capacity(source.len());
    let mut depth = 0usize;
    let mut line = String::new();
    for raw in source.lines() {
        let mut rest = raw.trim();
        if rest.is_empty() && !out.is_empty() && !out.ends_with("\n\n") {
            out.push('\n');
        }
        let mut prev = "";
        while !rest.is_empty() {
            let s = rest.trim_start();
            let next = token(s);
            let comment = next.starts_with("//");
            if next == "}" {
                flush(&mut out, &mut line, depth);
                depth = depth.saturating_sub(1);
            } else if !comment && matches!(prev, "{" | ";") {
                flush(&mut out, &mut line, depth);
            }
            let spaced = s.len() < rest.len()
                || comment
                || matches!(next, "{" | "=" | "->" | "else")
                || matches!(prev, "," | ":" | "=" | "->");
            if spaced && !line.is_empty() && !matches!(next, "," | ";" | ":" | ")" | "]") {
                line.push(' ');
            }
            line.push_str(next);
            rest = &s[next.len()..];
            if next == "{" {
                if rest.trim_start().starts_with("//") {
                    line.push(' ');
                    line.push_str(rest.trim_start());
                    rest = "";
                }
                flush(&mut out, &mut line, depth);
                depth += 1;
            }
            prev = next;
        }
        flush(&mut out, &mut line, depth);
    }
    if out.ends_with("\n\n") {
        out.pop();
    }
    let after = parse_unit(&out, None)?;
    if before.code != after.code
        || before.interfaces != after.interfaces
        || !before
            .imports
            .iter()
            .map(|p| &p.0)
            .eq(after.imports.iter().map(|p| &p.0))
    {
        return Err(Parser {
            source,
            offset: 0,
            emit_positions: false,
        }
        .error("Formatação alteraria o programa"));
    }
    Ok(out)
}
