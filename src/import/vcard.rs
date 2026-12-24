//! vCard（2.1 / 3.0 / 4.0）パーサ・インポート・重複判定。

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use thiserror::Error;

use crate::model::{Contact, new_uuid_v4};
use crate::validation::{
    is_valid_email_or_empty, normalize_for_search_and_sort, trim_and_sanitize,
};

/// 読み込み許可する `.vcf` ファイルの最大サイズ（32 MiB）。
pub const MAX_VCARD_FILE_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum VCardImportError {
    #[error("ファイルの読み込みに失敗しました: {0}")]
    Io(#[from] std::io::Error),
    #[error("ファイルサイズが大きすぎます（上限 32 MB）。")]
    FileTooLarge,
    #[error(
        "UTF-8 テキストとして読み込めませんでした。UTF-8 形式の vCard ファイルを選択してください。"
    )]
    InvalidUtf8,
}

/// パース済みの連絡先ドラフト（保存前にカテゴリー・ID・日時を付与する前段階）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportedContactDraft {
    pub last_name: String,
    pub first_name: String,
    pub last_name_kana: String,
    pub first_name_kana: String,
    pub email: String,
    pub phone: String,
    pub postal_code: String,
    pub prefecture: String,
    pub city: String,
    pub street: String,
    pub building: String,
}

impl ImportedContactDraft {
    /// 表示名（姓・名両方ありなら半角スペース 1 つで結合、姓のみなら姓）。
    pub fn display_name(&self) -> String {
        match (self.last_name.is_empty(), self.first_name.is_empty()) {
            (true, true) => String::new(),
            (false, true) => self.last_name.clone(),
            (true, false) => self.first_name.clone(),
            (false, false) => format!("{} {}", self.last_name, self.first_name),
        }
    }

    /// 確定保存用の `Contact` へ変換する。
    pub fn into_contact(self, category_id: &str, now_iso: &str) -> Contact {
        Contact {
            id: new_uuid_v4(),
            category_id: category_id.to_string(),
            last_name: self.last_name,
            first_name: self.first_name,
            last_name_kana: self.last_name_kana,
            first_name_kana: self.first_name_kana,
            email: self.email,
            phone: self.phone,
            postal_code: self.postal_code,
            prefecture: self.prefecture,
            city: self.city,
            street: self.street,
            building: self.building,
            created_at: now_iso.to_string(),
            updated_at: now_iso.to_string(),
        }
    }
}

/// vCard パース結果の集計レポート。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VCardParseReport {
    pub entries: Vec<ImportedContactDraft>,
    pub total_cards: usize,
    pub skipped_empty_name: usize,
    pub invalid_email_cleared: usize,
}

/// 重複判定結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuplicateAnalysis {
    /// 各ドラフトが既存連絡先または先行ドラフトと重複しているか。
    pub is_duplicate: Vec<bool>,
    pub duplicate_count: usize,
    pub unique_count: usize,
}

/// `.vcf` ファイルを UTF-8 として読み込みパースする（UTF-8 BOM 自動除去・32 MiB 上限）。
pub fn parse_vcard_file(path: &Path) -> Result<VCardParseReport, VCardImportError> {
    let meta = fs::metadata(path)?;
    if meta.len() > MAX_VCARD_FILE_BYTES {
        return Err(VCardImportError::FileTooLarge);
    }
    let bytes = fs::read(path)?;
    let text = std::str::from_utf8(&bytes).map_err(|_| VCardImportError::InvalidUtf8)?;
    let without_bom = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    Ok(parse_vcard_str(without_bom))
}

/// vCard テキスト（単一または複数連結）をパースし、連絡先ドラフト一覧を返す。
pub fn parse_vcard_str(input: &str) -> VCardParseReport {
    let lines = unfold_vcard_lines(input);
    let mut report = VCardParseReport::default();
    let mut in_card = false;
    let mut card_lines: Vec<String> = Vec::new();

    for line in lines {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.eq_ignore_ascii_case("BEGIN:VCARD") {
            in_card = true;
            card_lines.clear();
            continue;
        }
        if trimmed.eq_ignore_ascii_case("END:VCARD") {
            if in_card {
                report.total_cards += 1;
                parse_single_card(&card_lines, &mut report);
                card_lines.clear();
                in_card = false;
            }
            continue;
        }
        if in_card {
            card_lines.push(line);
        }
    }

    report
}

/// RFC 2426 / 6350 の行折り返し展開および vCard 2.1 Quoted-Printable ソフト改行の結合。
fn unfold_vcard_lines(input: &str) -> Vec<String> {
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
            // 末尾の '=' のみがソフト改行。直前がさらに '=' でエスケープされている場合は稀だが、
            // RFC 2045 では '=' は '=3D' で表現されるため末尾 '=' は常にソフト改行。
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

struct ParsedProperty {
    name: String,
    params: Vec<String>,
    raw_value: String,
    is_quoted_printable: bool,
    is_base64: bool,
}

impl ParsedProperty {
    fn has_param_token(&self, token_upper: &str) -> bool {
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

fn parse_property_line(line: &str) -> Option<ParsedProperty> {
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

fn decode_scalar_value(prop: &ParsedProperty) -> Option<String> {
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

fn decode_structured_value(prop: &ParsedProperty) -> Option<Vec<String>> {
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

fn split_two_by_space(s: &str) -> (String, String) {
    let trimmed = trim_and_sanitize(s);
    if trimmed.is_empty() {
        return (String::new(), String::new());
    }
    if let Some(pos) = trimmed.find([' ', '\u{3000}']) {
        let left = trim_and_sanitize(&trimmed[..pos]);
        let right = trim_and_sanitize(&trimmed[pos..]);
        if !left.is_empty() && !right.is_empty() {
            return (left, right);
        }
    }
    (trimmed, String::new())
}

fn parse_single_card(lines: &[String], report: &mut VCardParseReport) {
    let mut n_last = String::new();
    let mut n_first = String::new();
    let mut fn_val = String::new();
    let mut org_val = String::new();
    let mut kana_last = String::new();
    let mut kana_first = String::new();
    let mut sound_kana_last = String::new();
    let mut sound_kana_first = String::new();
    let mut sort_string = String::new();

    // (優先度スコア, 値)
    let mut emails: Vec<(u8, String)> = Vec::new();
    let mut phones: Vec<(u8, String)> = Vec::new();
    let mut addresses: Vec<(u8, Vec<String>)> = Vec::new();

    for line in lines {
        let Some(prop) = parse_property_line(line) else {
            continue;
        };
        match prop.name.as_str() {
            "N" => {
                if let Some(parts) = decode_structured_value(&prop) {
                    let l = parts
                        .first()
                        .map(|s| trim_and_sanitize(s))
                        .unwrap_or_default();
                    let f = parts
                        .get(1)
                        .map(|s| trim_and_sanitize(s))
                        .unwrap_or_default();
                    if !l.is_empty() || !f.is_empty() {
                        n_last = l;
                        n_first = f;
                    }
                }
            }
            "FN" => {
                if let Some(v) = decode_scalar_value(&prop) {
                    let t = trim_and_sanitize(&v);
                    if !t.is_empty() {
                        fn_val = t;
                    }
                }
            }
            "ORG" => {
                if let Some(parts) = decode_structured_value(&prop) {
                    let joined: Vec<String> = parts
                        .into_iter()
                        .map(|s| trim_and_sanitize(&s))
                        .filter(|s| !s.is_empty())
                        .collect();
                    if !joined.is_empty() && org_val.is_empty() {
                        org_val = joined.join(" ");
                    }
                }
            }
            "X-PHONETIC-LAST-NAME" => {
                if let Some(v) = decode_scalar_value(&prop) {
                    let t = trim_and_sanitize(&v);
                    if !t.is_empty() {
                        kana_last = t;
                    }
                }
            }
            "X-PHONETIC-FIRST-NAME" => {
                if let Some(v) = decode_scalar_value(&prop) {
                    let t = trim_and_sanitize(&v);
                    if !t.is_empty() {
                        kana_first = t;
                    }
                }
            }
            "SOUND" => {
                if prop.has_param_token("X-IRMC-N")
                    && let Some(parts) = decode_structured_value(&prop)
                {
                    let l = parts
                        .first()
                        .map(|s| trim_and_sanitize(s))
                        .unwrap_or_default();
                    let f = parts
                        .get(1)
                        .map(|s| trim_and_sanitize(s))
                        .unwrap_or_default();
                    if !l.is_empty() || !f.is_empty() {
                        sound_kana_last = l;
                        sound_kana_first = f;
                    }
                }
            }
            "SORT-STRING" => {
                if let Some(v) = decode_scalar_value(&prop) {
                    let t = trim_and_sanitize(&v);
                    if !t.is_empty() {
                        sort_string = t;
                    }
                }
            }
            "EMAIL" => {
                if let Some(v) = decode_scalar_value(&prop) {
                    let t = trim_and_sanitize(&v);
                    if !t.is_empty() {
                        let prio = if prop.has_param_token("PREF") { 0 } else { 1 };
                        emails.push((prio, t));
                    }
                }
            }
            "TEL" => {
                if let Some(v) = decode_scalar_value(&prop) {
                    let t = trim_and_sanitize(&v);
                    if !t.is_empty() {
                        let prio = if prop.has_param_token("PREF") {
                            0
                        } else if prop.has_param_token("CELL") || prop.has_param_token("VOICE") {
                            1
                        } else {
                            2
                        };
                        phones.push((prio, t));
                    }
                }
            }
            "ADR" => {
                if let Some(parts) = decode_structured_value(&prop) {
                    let has_any = parts.iter().any(|s| !trim_and_sanitize(s).is_empty());
                    if has_any {
                        let prio = if prop.has_param_token("PREF") {
                            0
                        } else if prop.has_param_token("HOME") {
                            1
                        } else {
                            2
                        };
                        addresses.push((prio, parts));
                    }
                }
            }
            _ => {}
        }
    }

    // 姓・名の決定（N → FN → ORG の優先順）
    let (last_name, first_name) = if !n_last.is_empty() {
        (n_last, n_first)
    } else if !n_first.is_empty() {
        (n_first, String::new())
    } else if !fn_val.is_empty() {
        split_two_by_space(&fn_val)
    } else if !org_val.is_empty() {
        (org_val, String::new())
    } else {
        report.skipped_empty_name += 1;
        return;
    };

    // フリガナの決定（X-PHONETIC-* → SOUND;X-IRMC-N → SORT-STRING）
    let (last_name_kana, first_name_kana) = if !kana_last.is_empty() || !kana_first.is_empty() {
        (kana_last, kana_first)
    } else if !sound_kana_last.is_empty() || !sound_kana_first.is_empty() {
        (sound_kana_last, sound_kana_first)
    } else if !sort_string.is_empty() {
        split_two_by_space(&sort_string)
    } else {
        (String::new(), String::new())
    };

    // メールアドレスの決定（優先度順で最初の有効メールを採用、不正メールのみなら空にして警告計上）
    emails.sort_by_key(|(prio, _)| *prio);
    let mut chosen_email = String::new();
    let mut saw_invalid_email = false;
    for (_, candidate) in &emails {
        if is_valid_email_or_empty(candidate) {
            chosen_email = candidate.clone();
            break;
        } else {
            saw_invalid_email = true;
        }
    }
    if chosen_email.is_empty() && saw_invalid_email {
        report.invalid_email_cleared += 1;
    }

    // 電話番号の決定
    phones.sort_by_key(|(prio, _)| *prio);
    let phone = phones
        .into_iter()
        .next()
        .map(|(_, v)| v)
        .unwrap_or_default();

    // 住所の決定（ADR: [0]=私書箱, [1]=拡張住所, [2]=番地, [3]=市区町村, [4]=都道府県, [5]=郵便番号, [6]=国）
    addresses.sort_by_key(|(prio, _)| *prio);
    let (mut postal_code, mut prefecture, mut city, mut street, mut building) = (
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
    );
    if let Some((_, parts)) = addresses.into_iter().next() {
        let ext = parts
            .get(1)
            .map(|s| trim_and_sanitize(s))
            .unwrap_or_default();
        let raw_street = parts.get(2).cloned().unwrap_or_default();
        city = parts
            .get(3)
            .map(|s| trim_and_sanitize(s))
            .unwrap_or_default();
        prefecture = parts
            .get(4)
            .map(|s| trim_and_sanitize(s))
            .unwrap_or_default();
        postal_code = parts
            .get(5)
            .map(|s| trim_and_sanitize(s))
            .unwrap_or_default();

        if !ext.is_empty() {
            street = trim_and_sanitize(&raw_street);
            building = ext;
        } else if raw_street.contains('\n') {
            let mut segs = raw_street
                .split('\n')
                .map(trim_and_sanitize)
                .filter(|s| !s.is_empty());
            street = segs.next().unwrap_or_default();
            building = segs.collect::<Vec<_>>().join(" ");
        } else {
            street = trim_and_sanitize(&raw_street);
        }
    }

    report.entries.push(ImportedContactDraft {
        last_name,
        first_name,
        last_name_kana,
        first_name_kana,
        email: chosen_email,
        phone,
        postal_code,
        prefecture,
        city,
        street,
        building,
    });
}

fn normalized_phone_digits(phone: &str) -> String {
    phone
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '+')
        .collect()
}

fn dedup_key(display_name: &str, email: &str, phone: &str) -> (String, String, String) {
    (
        normalize_for_search_and_sort(display_name),
        email.trim().to_ascii_lowercase(),
        normalized_phone_digits(phone),
    )
}

/// 既存連絡先および同一インポートファイル内の重複を判定する。
/// 正規化表示名・小文字メール・数字正規化電話番号の 3 つ組が一致する場合を重複とみなす。
pub fn analyze_duplicates(
    existing: &[Contact],
    drafts: &[ImportedContactDraft],
) -> DuplicateAnalysis {
    let mut seen: HashSet<(String, String, String)> = HashSet::with_capacity(existing.len());
    for c in existing {
        seen.insert(dedup_key(&c.display_name(), &c.email, &c.phone));
    }

    let mut is_duplicate = Vec::with_capacity(drafts.len());
    let mut duplicate_count = 0usize;
    let mut unique_count = 0usize;

    for d in drafts {
        let key = dedup_key(&d.display_name(), &d.email, &d.phone);
        if seen.contains(&key) {
            is_duplicate.push(true);
            duplicate_count += 1;
        } else {
            seen.insert(key);
            is_duplicate.push(false);
            unique_count += 1;
        }
    }

    DuplicateAnalysis {
        is_duplicate,
        duplicate_count,
        unique_count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::vcard::{VCardOptions, format_contacts_vcard};

    #[test]
    fn test_roundtrip_quickcard_vcard_export_and_import() {
        let c1 = Contact {
            id: "1".into(),
            category_id: "uncategorized".into(),
            last_name: "山田;家".into(),
            first_name: "太郎,Jr".into(),
            last_name_kana: "ヤマダ".into(),
            first_name_kana: "タロウ".into(),
            email: "yamada@example.com".into(),
            phone: "090-1234-5678".into(),
            postal_code: "750-0001".into(),
            prefecture: "山口県".into(),
            city: "下関市".into(),
            street: "○○町1-2-3".into(),
            building: String::new(),
            ..Default::default()
        };
        let c2 = Contact {
            id: "2".into(),
            category_id: "uncategorized".into(),
            last_name: "鈴木".into(),
            first_name: "花子".into(),
            last_name_kana: "スズキ".into(),
            first_name_kana: "ハナコ".into(),
            email: "suzuki@example.co.jp".into(),
            ..Default::default()
        };
        let vcf = format_contacts_vcard(&[&c1, &c2], VCardOptions::default());
        let report = parse_vcard_str(&vcf);
        assert_eq!(report.total_cards, 2);
        assert_eq!(report.skipped_empty_name, 0);
        assert_eq!(report.invalid_email_cleared, 0);
        assert_eq!(report.entries.len(), 2);

        let d1 = &report.entries[0];
        assert_eq!(d1.last_name, "山田;家");
        assert_eq!(d1.first_name, "太郎,Jr");
        assert_eq!(d1.last_name_kana, "ヤマダ");
        assert_eq!(d1.first_name_kana, "タロウ");
        assert_eq!(d1.email, "yamada@example.com");
        assert_eq!(d1.phone, "090-1234-5678");
        assert_eq!(d1.postal_code, "750-0001");
        assert_eq!(d1.prefecture, "山口県");
        assert_eq!(d1.city, "下関市");
        assert_eq!(d1.street, "○○町1-2-3");

        let d2 = &report.entries[1];
        assert_eq!(d2.last_name, "鈴木");
        assert_eq!(d2.first_name, "花子");
    }

    #[test]
    fn test_vcard_21_quoted_printable_and_soft_wrap() {
        // 「山田」「太郎」の UTF-8 Quoted-Printable + ソフト改行 + SOUND;X-IRMC-N
        let vcf = concat!(
            "BEGIN:VCARD\r\n",
            "VERSION:2.1\r\n",
            "N;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:=E5=B1=B1=\r\n",
            "=E7=94=B0;=E5=A4=AA=E9=83=8E;;;\r\n",
            "SOUND;X-IRMC-N;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:=E3=83=A4=E3=83=9E=E3=83=80;=E3=82=BF=E3=83=AD=E3=82=A6;;;\r\n",
            "TEL;CELL:080-0000-1111\r\n",
            "END:VCARD\r\n"
        );
        let report = parse_vcard_str(vcf);
        assert_eq!(report.entries.len(), 1);
        let d = &report.entries[0];
        assert_eq!(d.last_name, "山田");
        assert_eq!(d.first_name, "太郎");
        assert_eq!(d.last_name_kana, "ヤマダ");
        assert_eq!(d.first_name_kana, "タロウ");
        assert_eq!(d.phone, "080-0000-1111");
    }

    #[test]
    fn test_ios_group_prefix_pref_priority_and_address_split() {
        let vcf = concat!(
            "BEGIN:VCARD\n",
            "VERSION:3.0\n",
            "FN:佐藤 一郎\n",
            "SORT-STRING:サトウ イチロウ\n",
            "item1.EMAIL;TYPE=HOME:old@example.com\n",
            "item2.EMAIL;TYPE=WORK,PREF:pref@example.com\n",
            "TEL;TYPE=HOME:03-1111-2222\n",
            "TEL;TYPE=CELL,PREF:090-9999-8888\n",
            "item1.ADR;TYPE=HOME:;;1-2-3\\nコーポ202;渋谷区;東京都;150-0001;日本\n",
            "END:VCARD\n"
        );
        let report = parse_vcard_str(vcf);
        assert_eq!(report.entries.len(), 1);
        let d = &report.entries[0];
        assert_eq!(d.last_name, "佐藤");
        assert_eq!(d.first_name, "一郎");
        assert_eq!(d.last_name_kana, "サトウ");
        assert_eq!(d.first_name_kana, "イチロウ");
        assert_eq!(d.email, "pref@example.com");
        assert_eq!(d.phone, "090-9999-8888");
        assert_eq!(d.prefecture, "東京都");
        assert_eq!(d.city, "渋谷区");
        assert_eq!(d.street, "1-2-3");
        assert_eq!(d.building, "コーポ202");
        assert_eq!(d.postal_code, "150-0001");
    }

    #[test]
    fn test_invalid_email_cleared_and_empty_name_skipped_and_org_fallback() {
        let vcf = concat!(
            "BEGIN:VCARD\r\n",
            "VERSION:3.0\r\n",
            "EMAIL:bad-email-without-at\r\n",
            "END:VCARD\r\n",
            "BEGIN:VCARD\r\n",
            "VERSION:3.0\r\n",
            "ORG:株式会社サンプル;営業部\r\n",
            "EMAIL:not-an-email\r\n",
            "END:VCARD\r\n"
        );
        let report = parse_vcard_str(vcf);
        assert_eq!(report.total_cards, 2);
        assert_eq!(report.skipped_empty_name, 1);
        assert_eq!(report.invalid_email_cleared, 1);
        assert_eq!(report.entries.len(), 1);
        assert_eq!(report.entries[0].last_name, "株式会社サンプル 営業部");
        assert_eq!(report.entries[0].email, "");
    }

    #[test]
    fn test_analyze_duplicates_existing_and_within_batch() {
        let existing = vec![Contact {
            last_name: "山田".into(),
            first_name: "太郎".into(),
            email: "Yamada@Example.com".into(),
            phone: "090-1234-5678".into(),
            ..Default::default()
        }];
        let drafts = vec![
            ImportedContactDraft {
                last_name: "山田".into(),
                first_name: "太郎".into(),
                email: "yamada@example.com".into(),
                phone: "09012345678".into(),
                ..Default::default()
            },
            ImportedContactDraft {
                last_name: "鈴木".into(),
                first_name: "花子".into(),
                email: "suzuki@example.com".into(),
                ..Default::default()
            },
            ImportedContactDraft {
                last_name: "鈴木".into(),
                first_name: "花子".into(),
                email: "suzuki@example.com".into(),
                ..Default::default()
            },
        ];
        let dup = analyze_duplicates(&existing, &drafts);
        assert_eq!(dup.is_duplicate, vec![true, false, true]);
        assert_eq!(dup.duplicate_count, 2);
        assert_eq!(dup.unique_count, 1);
    }

    #[test]
    fn test_parse_vcard_file_utf8_bom_and_invalid_utf8() {
        let dir = std::env::temp_dir();
        let ok_path = dir.join(format!("qc_imp_ok_{}.vcf", new_uuid_v4()));
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(
            b"BEGIN:VCARD\r\nVERSION:3.0\r\nN:\xE4\xBD\x90\xE8\x97\xA4;;;\r\nEND:VCARD\r\n",
        );
        fs::write(&ok_path, bytes).expect("write bom vcf");
        let rep = parse_vcard_file(&ok_path).expect("parse bom vcf");
        assert_eq!(rep.entries.len(), 1);
        assert_eq!(rep.entries[0].last_name, "佐藤");
        let _ = fs::remove_file(&ok_path);

        let bad_path = dir.join(format!("qc_imp_bad_{}.vcf", new_uuid_v4()));
        fs::write(&bad_path, [0xFF, 0xFE, 0x80]).expect("write bad bytes");
        assert!(matches!(
            parse_vcard_file(&bad_path),
            Err(VCardImportError::InvalidUtf8)
        ));
        let _ = fs::remove_file(&bad_path);

        let missing_path = dir.join(format!("qc_imp_missing_{}.vcf", new_uuid_v4()));
        assert!(matches!(
            parse_vcard_file(&missing_path),
            Err(VCardImportError::Io(_))
        ));
    }

    #[test]
    fn test_vcard_40_pref1_extended_address_n_first_only_and_base64_skip() {
        let vcf = concat!(
            "BEGIN:VCARD\r\n",
            "VERSION:4.0\r\n",
            "N:;花子;;;\r\n",
            "EMAIL;PREF=2:second@example.com\r\n",
            "EMAIL;PREF=1:first@example.com\r\n",
            "ADR;TYPE=HOME:;マンション303;中央町4-5;下関市;山口県;750-0002;日本\r\n",
            "PHOTO;ENCODING=B;TYPE=JPEG:AAAA\r\n",
            "END:VCARD\r\n"
        );
        let report = parse_vcard_str(vcf);
        assert_eq!(report.entries.len(), 1);
        let d = &report.entries[0];
        assert_eq!(d.last_name, "花子");
        assert_eq!(d.first_name, "");
        assert_eq!(d.email, "first@example.com");
        assert_eq!(d.postal_code, "750-0002");
        assert_eq!(d.prefecture, "山口県");
        assert_eq!(d.city, "下関市");
        assert_eq!(d.street, "中央町4-5");
        assert_eq!(d.building, "マンション303");
    }
}
