//! vCard（2.1 / 3.0 / 4.0）インポート・フィールドマッピング・重複判定。

mod parser;

use std::collections::HashSet;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use thiserror::Error;

use crate::model::{Contact, new_uuid_v4};
use crate::validation::{
    is_valid_email_or_empty, normalize_for_search_and_sort, trim_and_sanitize,
};

pub use parser::unescape_vcard_value;

use parser::{
    decode_scalar_value, decode_structured_value, parse_property_line, unfold_vcard_lines,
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
            category_ids: vec![category_id.to_string()],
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
            memo: String::new(),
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
    let file = File::open(path)?;
    if let Ok(meta) = file.metadata()
        && meta.len() > MAX_VCARD_FILE_BYTES
    {
        return Err(VCardImportError::FileTooLarge);
    }
    parse_vcard_reader_with_limit(file, MAX_VCARD_FILE_BYTES)
}

fn parse_vcard_reader_with_limit<R: Read>(
    reader: R,
    max_bytes: u64,
) -> Result<VCardParseReport, VCardImportError> {
    let mut bytes = Vec::new();
    reader.take(max_bytes + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max_bytes {
        return Err(VCardImportError::FileTooLarge);
    }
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

#[derive(Default)]
struct RawCardFields {
    n_last: String,
    n_first: String,
    fn_val: String,
    org_val: String,
    kana_last: String,
    kana_first: String,
    sound_kana_last: String,
    sound_kana_first: String,
    sort_string: String,
    // (優先度スコア, 値)
    emails: Vec<(u8, String)>,
    phones: Vec<(u8, String)>,
    addresses: Vec<(u8, Vec<String>)>,
}

fn collect_card_fields(lines: &[String]) -> RawCardFields {
    let mut f = RawCardFields::default();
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
                    let first = parts
                        .get(1)
                        .map(|s| trim_and_sanitize(s))
                        .unwrap_or_default();
                    if !l.is_empty() || !first.is_empty() {
                        f.n_last = l;
                        f.n_first = first;
                    }
                }
            }
            "FN" => {
                if let Some(v) = decode_scalar_value(&prop) {
                    let t = trim_and_sanitize(&v);
                    if !t.is_empty() {
                        f.fn_val = t;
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
                    if !joined.is_empty() && f.org_val.is_empty() {
                        f.org_val = joined.join(" ");
                    }
                }
            }
            "X-PHONETIC-LAST-NAME" => {
                if let Some(v) = decode_scalar_value(&prop) {
                    let t = trim_and_sanitize(&v);
                    if !t.is_empty() {
                        f.kana_last = t;
                    }
                }
            }
            "X-PHONETIC-FIRST-NAME" => {
                if let Some(v) = decode_scalar_value(&prop) {
                    let t = trim_and_sanitize(&v);
                    if !t.is_empty() {
                        f.kana_first = t;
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
                    let first = parts
                        .get(1)
                        .map(|s| trim_and_sanitize(s))
                        .unwrap_or_default();
                    if !l.is_empty() || !first.is_empty() {
                        f.sound_kana_last = l;
                        f.sound_kana_first = first;
                    }
                }
            }
            "SORT-STRING" => {
                if let Some(v) = decode_scalar_value(&prop) {
                    let t = trim_and_sanitize(&v);
                    if !t.is_empty() {
                        f.sort_string = t;
                    }
                }
            }
            "EMAIL" => {
                if let Some(v) = decode_scalar_value(&prop) {
                    let t = trim_and_sanitize(&v);
                    if !t.is_empty() {
                        let prio = prop.pref_rank().unwrap_or(101);
                        f.emails.push((prio, t));
                    }
                }
            }
            "TEL" => {
                if let Some(v) = decode_scalar_value(&prop) {
                    let t = trim_and_sanitize(&v);
                    if !t.is_empty() {
                        let prio = if let Some(rank) = prop.pref_rank() {
                            rank
                        } else if prop.has_param_token("CELL") || prop.has_param_token("VOICE") {
                            101
                        } else {
                            102
                        };
                        f.phones.push((prio, t));
                    }
                }
            }
            "ADR" => {
                if let Some(parts) = decode_structured_value(&prop) {
                    let has_any = parts.iter().any(|s| !trim_and_sanitize(s).is_empty());
                    if has_any {
                        let prio = if let Some(rank) = prop.pref_rank() {
                            rank
                        } else if prop.has_param_token("HOME") {
                            101
                        } else {
                            102
                        };
                        f.addresses.push((prio, parts));
                    }
                }
            }
            _ => {}
        }
    }
    f
}

/// 姓・名の決定（N → FN → ORG の優先順）。
fn resolve_name(f: &RawCardFields) -> Option<(String, String)> {
    if !f.n_last.is_empty() {
        Some((f.n_last.clone(), f.n_first.clone()))
    } else if !f.n_first.is_empty() {
        Some((f.n_first.clone(), String::new()))
    } else if !f.fn_val.is_empty() {
        Some(split_two_by_space(&f.fn_val))
    } else if !f.org_val.is_empty() {
        Some((f.org_val.clone(), String::new()))
    } else {
        None
    }
}

/// フリガナの決定（X-PHONETIC-* → SOUND;X-IRMC-N → SORT-STRING）。
fn resolve_kana(f: &RawCardFields) -> (String, String) {
    if !f.kana_last.is_empty() || !f.kana_first.is_empty() {
        (f.kana_last.clone(), f.kana_first.clone())
    } else if !f.sound_kana_last.is_empty() || !f.sound_kana_first.is_empty() {
        (f.sound_kana_last.clone(), f.sound_kana_first.clone())
    } else if !f.sort_string.is_empty() {
        split_two_by_space(&f.sort_string)
    } else {
        (String::new(), String::new())
    }
}

/// メールアドレスの決定（優先度順で最初の有効メールを採用、不正メールのみなら空にして警告計上）。
fn resolve_email(mut emails: Vec<(u8, String)>, report: &mut VCardParseReport) -> String {
    emails.sort_by_key(|(prio, _)| *prio);
    let mut saw_invalid_email = false;
    for (_, candidate) in emails {
        if is_valid_email_or_empty(&candidate) {
            return candidate;
        }
        saw_invalid_email = true;
    }
    if saw_invalid_email {
        report.invalid_email_cleared += 1;
    }
    String::new()
}

/// 住所の決定（ADR: [0]=私書箱, [1]=拡張住所, [2]=番地, [3]=市区町村, [4]=都道府県, [5]=郵便番号, [6]=国）。
fn resolve_address(
    mut addresses: Vec<(u8, Vec<String>)>,
) -> (String, String, String, String, String) {
    addresses.sort_by_key(|(prio, _)| *prio);
    let Some((_, parts)) = addresses.into_iter().next() else {
        return (
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        );
    };
    let ext = parts
        .get(1)
        .map(|s| trim_and_sanitize(s))
        .unwrap_or_default();
    let raw_street = parts.get(2).cloned().unwrap_or_default();
    let city = parts
        .get(3)
        .map(|s| trim_and_sanitize(s))
        .unwrap_or_default();
    let prefecture = parts
        .get(4)
        .map(|s| trim_and_sanitize(s))
        .unwrap_or_default();
    let postal_code = parts
        .get(5)
        .map(|s| trim_and_sanitize(s))
        .unwrap_or_default();

    let (street, building) = if !ext.is_empty() {
        let joined_street = raw_street
            .split(['\r', '\n'])
            .map(trim_and_sanitize)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        (joined_street, ext)
    } else if raw_street.contains('\n') {
        let mut segs = raw_street
            .split(['\r', '\n'])
            .map(trim_and_sanitize)
            .filter(|s| !s.is_empty());
        let st = segs.next().unwrap_or_default();
        let bld = segs.collect::<Vec<_>>().join(" ");
        (st, bld)
    } else {
        (trim_and_sanitize(&raw_street), String::new())
    };
    (postal_code, prefecture, city, street, building)
}

fn parse_single_card(lines: &[String], report: &mut VCardParseReport) {
    let mut fields = collect_card_fields(lines);

    let Some((last_name, first_name)) = resolve_name(&fields) else {
        report.skipped_empty_name += 1;
        return;
    };
    let (last_name_kana, first_name_kana) = resolve_kana(&fields);
    let chosen_email = resolve_email(fields.emails, report);

    fields.phones.sort_by_key(|(prio, _)| *prio);
    let phone = fields
        .phones
        .into_iter()
        .next()
        .map(|(_, v)| v)
        .unwrap_or_default();

    let (postal_code, prefecture, city, street, building) = resolve_address(fields.addresses);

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
    normalize_for_search_and_sort(phone)
        .chars()
        .filter_map(|c| match c {
            '0'..='9' | '+' => Some(c),
            '＋' => Some('+'),
            _ => None,
        })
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
            category_ids: vec!["uncategorized".into()],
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
            category_ids: vec!["uncategorized".into()],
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
        std::fs::write(&ok_path, bytes).expect("write bom vcf");
        let rep = parse_vcard_file(&ok_path).expect("parse bom vcf");
        assert_eq!(rep.entries.len(), 1);
        assert_eq!(rep.entries[0].last_name, "佐藤");
        let _ = std::fs::remove_file(&ok_path);

        let bad_path = dir.join(format!("qc_imp_bad_{}.vcf", new_uuid_v4()));
        std::fs::write(&bad_path, [0xFF, 0xFE, 0x80]).expect("write bad bytes");
        assert!(matches!(
            parse_vcard_file(&bad_path),
            Err(VCardImportError::InvalidUtf8)
        ));
        let _ = std::fs::remove_file(&bad_path);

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

    #[test]
    fn test_vcard_qp_folded_backslash_pref_rank_and_fullwidth_phone_dedup() {
        // 1) 折り返し継続行末尾の QP ソフト改行と =5C バックスラッシュ保持
        // 2) vCard 4.0 PREF=2 vs PREF=3 の数値優先順
        // 3) 拡張住所あり＋番地内改行のスペース連結
        let vcf = concat!(
            "BEGIN:VCARD\r\n",
            "VERSION:2.1\r\n",
            "N;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:\r\n",
            " =E5=B1=B1=\r\n",
            "=E7=94=B0=5C=E9=83=A8;=E5=A4=AA=E9=83=8E;;;\r\n",
            "EMAIL;PREF=3:third@example.com\r\n",
            "EMAIL;PREF=2:second@example.com\r\n",
            "TEL:０９０－１２３４－５６７８\r\n",
            "ADR;TYPE=HOME:;テストビル3F;1丁目\\n2番地;下関市;山口県;750-0001;日本\r\n",
            "END:VCARD\r\n"
        );
        let report = parse_vcard_str(vcf);
        assert_eq!(report.entries.len(), 1);
        let d = &report.entries[0];
        assert_eq!(d.last_name, "山田\\部");
        assert_eq!(d.first_name, "太郎");
        assert_eq!(d.email, "second@example.com");
        assert_eq!(d.street, "1丁目 2番地");
        assert_eq!(d.building, "テストビル3F");

        // 全角電話番号でも重複判定が一致する
        let existing = vec![Contact {
            last_name: "山田\\部".into(),
            first_name: "太郎".into(),
            email: "second@example.com".into(),
            phone: "090-1234-5678".into(),
            ..Default::default()
        }];
        let dup = analyze_duplicates(&existing, &report.entries);
        assert_eq!(dup.duplicate_count, 1);
        assert_eq!(dup.unique_count, 0);
    }

    #[test]
    fn test_parse_vcard_reader_enforces_byte_limit() {
        let payload = b"BEGIN:VCARD\r\nVERSION:3.0\r\nN:A;;;\r\nEND:VCARD\r\n";
        let ok = parse_vcard_reader_with_limit(&payload[..], payload.len() as u64)
            .expect("exact limit should succeed");
        assert_eq!(ok.entries.len(), 1);

        let too_big = parse_vcard_reader_with_limit(&payload[..], (payload.len() - 1) as u64);
        assert!(matches!(too_big, Err(VCardImportError::FileTooLarge)));
    }
}
