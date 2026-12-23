//! URLs, exactly as Dart reads them.

use std::borrow::Cow;

struct Parts<'t> {
    scheme: Option<&'t str>,
    /// What is between `//` and the path.
    authority: Option<&'t str>,
    path: &'t str,
    /// The query and the fragment, each with its first character.
    query: &'t str,
    fragment: &'t str,
}

fn parts(url: &str) -> Parts<'_> {
    if url.bytes().all(is_plain) && !url.starts_with('/') {
        return Parts { scheme: None, authority: None, path: url, query: "", fragment: "" };
    }
    let (rest, fragment) = url.split_at(url.find('#').unwrap_or(url.len()));
    let (rest, query) = rest.split_at(rest.find('?').unwrap_or(rest.len()));
    let (scheme, rest) = match rest.find([':', '/', '\\']) {
        Some(end) if rest[end..].starts_with(':') => (Some(&rest[..end]), &rest[end + 1..]),
        _ => (None, rest),
    };
    let (authority, path) = match rest.strip_prefix("//") {
        Some(rest) => {
            let (authority, path) = rest.split_at(rest.find(['/', '\\']).unwrap_or(rest.len()));
            (Some(authority), path)
        }
        None => (None, rest),
    };
    Parts { scheme, authority, path, query, fragment }
}

/// Whether this means only itself anywhere in a URL.
fn is_plain(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'/' | b'.')
}

/// The scheme of a URL in its usual form, if it is not relative.
pub fn scheme(url: &str) -> Option<&str> {
    parts(url).scheme
}

/// The path of the file that a URL names.
pub fn path(url: &str) -> Cow<'_, str> {
    decode(parts(url).path)
}

/// The last part of its path.
pub fn last_part(url: &str) -> Cow<'_, str> {
    decode(parts(url).path.rsplit('/').next().unwrap())
}

/// The URL of a file with this path. The path of one that is no file on disk is
/// a URL already.
pub fn of_path(path: &str) -> String {
    if !path.starts_with('/') {
        return path.to_owned();
    }
    let mut out = "file://".to_owned();
    for b in path.bytes() {
        put(&mut out, b, in_path(b));
    }
    out
}

/// A URL that holds a whole text.
pub fn of_text(text: &str) -> String {
    let mut out = "data:;charset=utf-8,".to_owned();
    for b in text.bytes() {
        put(&mut out, b, b.is_ascii_alphanumeric() || b"-_.!~*'();/?:@&=+$,".contains(&b));
    }
    out
}

/// The usual form of a URL, or what is wrong with it.
pub fn normal(url: &str) -> Result<Cow<'_, str>, &'static str> {
    let clean = url.trim_start_matches("../");
    if clean.bytes().all(is_plain) && !clean.starts_with(['.', '/']) && !clean.contains("/.") && !clean.is_empty() {
        return Ok(Cow::Borrowed(url));
    }
    let Parts { scheme, authority, path, query, fragment } = parts(url);
    let mut out = String::with_capacity(url.len() + 8);
    if let Some(scheme) = scheme {
        match scheme.bytes().next() {
            None => return Err("Invalid empty scheme"),
            Some(c) if !c.is_ascii_alphabetic() => return Err("Scheme not starting with alphabetic character"),
            Some(_) if !scheme.bytes().all(in_scheme) => return Err("Illegal scheme character"),
            Some(_) if scheme == "data" => return Ok(Cow::Borrowed(url)),
            Some(_) => out.push_str(&scheme.to_ascii_lowercase()),
        }
        out.push(':');
    }
    let file = out == "file:";
    if let Some(authority) = authority {
        let (user, rest) = authority.rsplit_once('@').map_or(("", authority), |(user, rest)| (user, rest));
        let ends = rest.rfind(':').filter(|&at| !rest[at..].contains(']'));
        let (host, port) = ends.map_or((rest, ""), |at| (&rest[..at], &rest[at + 1..]));
        let usual = match &out[..] {
            "http:" => "80",
            "https:" => "443",
            _ => "",
        };
        out.push_str("//");
        if !user.is_empty() {
            escape(&mut out, user, in_path, false);
            out.push('@');
        }
        if host.starts_with('[') && !host.ends_with(']') {
            return Err("Missing end `]` to match `[` in host");
        }
        if !host.starts_with('[') && host.contains(['[', ']', '@']) {
            return Err("Invalid character");
        }
        escape(&mut out, &host.to_ascii_lowercase(), |c| in_path(c) || matches!(c, b'[' | b']'), false);
        if !port.is_empty() && port != usual {
            let port = port.trim().parse::<i64>().map_err(|_| "Invalid port")?;
            out.push_str(&format!(":{port}"));
        }
    } else if file {
        out.push_str("//");
    }
    let mut clean = String::with_capacity(path.len() + 8);
    escape(&mut clean, path, in_path, true);
    let rooted = file || authority.is_some();
    if rooted && !clean.starts_with('/') && (file || !clean.is_empty()) {
        clean.insert(0, '/');
    }
    let relative = scheme.is_none() && !rooted && !clean.starts_with('/');
    let clean = without_dots(&clean, relative);
    let colon = clean
        .find(|c: char| !c.is_ascii() || !in_scheme(c as u8))
        .filter(|&at| relative && clean[at..].starts_with(':'));
    match colon {
        // It would look like a scheme.
        Some(at) => out.extend([&clean[..at], "%3A", &clean[at + 1..]]),
        None => out.push_str(&clean),
    }
    for part in [query, fragment].into_iter().filter(|part| !part.is_empty()) {
        out.push_str(&part[..1]);
        escape(&mut out, &part[1..], |c| in_path(c) || c == b'?', false);
    }
    Ok(Cow::Owned(out))
}

/// A relative URL seen from another URL.
pub fn resolve(from: &str, url: &str) -> String {
    if url.is_empty() {
        return from.split('#').next().unwrap().to_owned();
    }
    let base = parts(from);
    let start = base.scheme.map_or(0, |s| s.len() + 1);
    if url.starts_with("//") {
        return format!("{}{url}", &from[..start]);
    }
    let root = start + base.authority.map_or(0, |authority| authority.len() + 2);
    let (mut rest, mut end) = (url, base.path.rfind('/'));
    if url.starts_with('/') {
        end = None;
    }
    // Each `../` takes one directory away, but not the last one.
    while let (Some(at), Some(shorter)) = (end.filter(|&at| at > 0), rest.strip_prefix("../")) {
        let Some(before) = base.path[..at].rfind('/') else { break };
        (rest, end) = (shorter, Some(before));
    }
    let merged = format!("{}{rest}", end.map_or("", |at| &base.path[..=at]));
    let (path, query) = merged.split_at(merged.find(['?', '#']).unwrap_or(merged.len()));
    format!("{}{}{query}", &from[..root], without_dots(path, false))
}

fn without_dots(path: &str, relative: bool) -> Cow<'_, str> {
    if !path.starts_with('.') && !path.contains("/.") {
        return Cow::Borrowed(path);
    }
    let mut parts: Vec<&str> = Vec::new();
    let mut slash = false;
    for part in path.split('/') {
        slash = matches!(part, "." | "..");
        match part {
            "." => {}
            ".." if relative && parts.last().is_none_or(|p| *p == "..") => parts.push(part),
            ".." => {
                if parts.pop().is_some() && parts.is_empty() && !relative {
                    parts.push("");
                }
            }
            "" if relative && parts.is_empty() => parts.push("./"),
            _ => parts.push(part),
        }
    }
    if relative && parts.is_empty() {
        return Cow::Borrowed("./");
    }
    if slash {
        parts.push("");
    }
    Cow::Owned(parts.join("/"))
}

fn in_scheme(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'+' | b'-' | b'.')
}

/// Whether a path has this character as it is.
fn in_path(c: u8) -> bool {
    c.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@/".contains(&c)
}

fn put(out: &mut String, byte: u8, plain: bool) {
    if plain { out.push(byte as char) } else { out.push_str(&format!("%{byte:02X}")) }
}

/// The byte that `%41` at this place stands for.
fn escaped_byte(text: &[u8], at: usize) -> Option<u8> {
    let digit = |i: usize| Some((*text.get(at + i)? as char).to_digit(16)? as u8);
    if text[at] == b'%' { Some(digit(1)? * 16 + digit(2)?) } else { None }
}

/// Writes a part of a URL. Every character that is not `plain` gets escaped, and
/// others don't stay so.
fn escape(out: &mut String, text: &str, plain: impl Fn(u8) -> bool, path: bool) {
    let text = text.as_bytes();
    let mut at = 0;
    while at < text.len() {
        match (text[at], escaped_byte(text, at)) {
            (_, Some(byte)) => {
                put(out, byte, byte.is_ascii_alphanumeric() || b"-._~".contains(&byte));
                at += 2;
            }
            (b'\\', _) if path => out.push('/'),
            (byte, _) => put(out, byte, plain(byte)),
        }
        at += 1;
    }
}

fn decode(text: &str) -> Cow<'_, str> {
    if !text.contains('%') {
        return Cow::Borrowed(text);
    }
    let (text, mut out, mut at) = (text.as_bytes(), Vec::new(), 0);
    while at < text.len() {
        let byte = escaped_byte(text, at);
        out.push(byte.unwrap_or(text[at]));
        at += if byte.is_some() { 3 } else { 1 };
    }
    Cow::Owned(String::from_utf8_lossy(&out).into_owned())
}
