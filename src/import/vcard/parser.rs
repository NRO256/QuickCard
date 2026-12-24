//! vCard（2.1 / 3.0 / 4.0）低レベル字句解析（行展開・Quoted-Printable・プロパティ分割・エスケープ解除）。

/// 1 行分の vCard プロパティ解析結果。
pub(crate) struct ParsedProperty {
    pub(crate) name: String,
    pub(crate) params: Vec<String>,
    pub(crate) raw_value: String,
    pub(crate) is_quoted_printable: bool,
    pub(crate) is_base64: bool,
}

impl ParsedProperty {
    pub(crate) fn has_param_token(&self, token_upper: &str) -> bool {
        self.params.iter().any(|p| {
            let up = p.to_ascii_uppercase();
            if up == token_upper {
                return true;
            }
            if let Some(rest) = up.strip_prefix("TYPE=") {
                return rest
                    .split(',')
                    .any(|v| v.trim().trim_matches('"') == token_upper);
            }
            if token_upper == "PREF" && up.starts_with("PREF=") {
                let val = up.trim_start_matches("PREF=").trim_matches('"');
                return val == "1";
            }
            false
        })
    }
}

/// RFC 2426 / 6350 の行折り返し展開および vCard 2.1 Quoted-Printable ソフト改行の結合。
pub(crate) fn unfold_vcard_lines(input: &str) -> Vec<String> {
    let mut raw_lines: Vec<&str> = Vec::new();
    let mut start = 0usize;
    let bytes = input.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\r' {
            raw_lines.push(&input[start..i]);
            if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                i += 2;
            } else {
                i += 1;
            }
            start = i;
        } else if bytes[i] == b'\n' {
            raw_lines.push(&input[start..i]);
            i += 1;
            start = i;
        } else {
            i += 1;
        }
    }
    if start < bytes.len() {
        raw_lines.push(&input[start..]);
    }

    let mut unfolded: Vec<String> = Vec::with_capacity(raw_lines.len());
    let mut continuing_qp = false;

    for raw in raw_lines {
        if continuing_qp {
            if let Some(last) = unfolded.last_mut() {
                if let Some(stripped) = raw.strip_suffix('=') {
                    last.push_str(stripped);
                    continuing_qp = true;
                } else {
                    last.push_str(raw);
                    continuing_qp = false;
                }
                continue;
            }
            continuing_qp = false;
        }

        if let Some(cont) = raw.strip_prefix(' ').or_else(|| raw.strip_prefix('\t'))
            && let Some(last) = unfolded.last_mut()
        {
            last.push_str(cont);
            continue;
        }

        if is_qp_line_header(raw) && raw.ends_with('=') {
            let mut s = raw[..raw.len() - 1].to_string();
            s.shrink_to_fit();
            unfolded.push(s);
            continuing_qp = true;
        } else {
            unfolded.push(raw.to_string());
        }
    }

    unfolded
}

fn is_qp_line_header(line: &str) -> bool {
    let Some((header, _)) = split_property_header_and_value(line) else {
        return false;
    };
    header.to_ascii_uppercase().contains("QUOTED-PRINTABLE")
}

/// クォート外の最初の `:` でプロパティヘッダと値を分割する。
fn split_property_header_and_value(line: &str) -> Option<(&str, &str)> {
    let mut in_quotes = false;
    for (idx, ch) in line.char_indices() {
        match ch {
            '"' => in_quotes = !in_quotes,
            ':' if !in_quotes => return Some((&line[..idx], &line[idx + 1..])),
            _ => {}
        }
    }
    None
}

pub(crate) fn parse_property_line(line: &str) -> Option<ParsedProperty> {
    let (header, value) = split_property_header_and_value(line)?;
    let mut parts: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    for ch in header.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                cur.push(ch);
            }
            ';' if !in_quotes => {
                parts.push(core::mem::take(&mut cur));
            }
            _ => cur.push(ch),
        }
    }
    parts.push(cur);

    let first = parts.first()?.trim();
    if first.is_empty() {
        return None;
    }
    // iOS 等のグループプレフィックス（例: item1.EMAIL）を除去
    let prop_name = first
        .rsplit_once('.')
        .map_or(first, |(_, name)| name)
        .to_ascii_uppercase();
    let params: Vec<String> = parts[1..].iter().map(|s| s.trim().to_string()).collect();

    let mut is_qp = false;
    let mut is_b64 = false;
    for p in &params {
        let up = p.to_ascii_uppercase();
        if up == "QUOTED-PRINTABLE" || up == "ENCODING=QUOTED-PRINTABLE" {
            is_qp = true;
        } else if up == "BASE64" || up == "B" || up == "ENCODING=B" || up == "ENCODING=BASE64" {
            is_b64 = true;
        }
    }

    Some(ParsedProperty {
        name: prop_name,
        params,
        raw_value: value.to_string(),
        is_quoted_printable: is_qp,
        is_base64: is_b64,
    })
}

/// Quoted-Printable（UTF-8 バイト列）をデコードする。
fn decode_quoted_printable(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'='
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'A'..=b'F' => Some(b - b'A' + 10),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    }
}

/// vCard 3.0/4.0 の値エスケープを復元する。
/// `\n` / `\N` は改行（`'\n'`）へ復元する。
pub fn unescape_vcard_value(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') | Some('N') => out.push('\n'),
                Some('\\') => out.push('\\'),
                Some(',') => out.push(','),
                Some(';') => out.push(';'),
                Some(':') => out.push(':'),
                Some(other) => out.push(other),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// エスケープされていない `;` で複合プロパティ（`N`, `ADR`, `SOUND` 等）を分割する。
fn split_unescaped_semicolons(s: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut escaped = false;
    for c in s.chars() {
        if escaped {
            cur.push('\\');
            cur.push(c);
            escaped = false;
            continue;
        }
        if c == '\\' {
            escaped = true;
            continue;
        }
        if c == ';' {
            parts.push(core::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    if escaped {
        cur.push('\\');
    }
    parts.push(cur);
    parts
}

pub(crate) fn decode_scalar_value(prop: &ParsedProperty) -> Option<String> {
    if prop.is_base64 {
        return None;
    }
    let decoded = if prop.is_quoted_printable {
        decode_quoted_printable(&prop.raw_value)
    } else {
        prop.raw_value.clone()
    };
    Some(unescape_vcard_value(&decoded))
}

pub(crate) fn decode_structured_value(prop: &ParsedProperty) -> Option<Vec<String>> {
    if prop.is_base64 {
        return None;
    }
    let parts = split_unescaped_semicolons(&prop.raw_value);
    let mut out = Vec::with_capacity(parts.len());
    for part in parts {
        let decoded = if prop.is_quoted_printable {
            decode_quoted_printable(&part)
        } else {
            part
        };
        out.push(unescape_vcard_value(&decoded));
    }
    Some(out)
}
