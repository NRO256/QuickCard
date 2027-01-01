//! vCard 3.0（RFC 2426）エクスポート・エスケープ・75 オクテット折り返し。

use std::path::Path;

use crate::model::Contact;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VCardOptions {
    pub include_address: bool,
    pub include_sort_string: bool,
}

impl Default for VCardOptions {
    fn default() -> Self {
        Self {
            include_address: true,
            include_sort_string: true,
        }
    }
}

/// vCard 3.0 値エスケープ（`\` → `\\`, `,` → `\,`, `;` → `\;`, 改行 → `\n`、その他制御文字を除去）。
pub fn escape_vcard_value(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.push_str("\\\\"),
            ',' => out.push_str("\\,"),
            ';' => out.push_str("\\;"),
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    let _ = chars.next();
                }
                out.push_str("\\n");
            }
            '\n' => out.push_str("\\n"),
            other if other.is_control() => {}
            other => out.push(other),
        }
    }
    out
}

/// RFC 2426 準拠の 75 オクテット行折り返し。
/// 初回行は 75 バイト以内、継続行は先頭半角スペース 1 バイトを含め 75 バイト以内（CRLF 除く）。
/// UTF-8 文字境界を破壊しない。
pub fn fold_vcard_line(line: &str) -> String {
    if line.len() <= 75 {
        return line.to_string();
    }
    let mut out = String::with_capacity(line.len() + (line.len() / 70) * 3);
    let mut cur_len = 0usize;
    let mut limit = 75usize;
    for ch in line.chars() {
        let ch_len = ch.len_utf8();
        if cur_len > 0 && cur_len + ch_len > limit {
            out.push_str("\r\n ");
            cur_len = 1; // 先頭半角スペース分
            limit = 75;
        }
        out.push(ch);
        cur_len += ch_len;
    }
    out
}

/// 単一連絡先を vCard 3.0（UTF-8・CRLF）文字列へ変換する。
pub fn format_contact_vcard(contact: &Contact, options: VCardOptions) -> String {
    let mut lines: Vec<String> = Vec::with_capacity(12);
    lines.push("BEGIN:VCARD".to_string());
    lines.push("VERSION:3.0".to_string());

    let n_line = format!(
        "N:{};{};;;",
        escape_vcard_value(contact.last_name.trim()),
        escape_vcard_value(contact.first_name.trim())
    );
    lines.push(n_line);

    let fn_line = format!("FN:{}", escape_vcard_value(&contact.display_name()));
    lines.push(fn_line);

    let kana_last = contact.last_name_kana.trim();
    if !kana_last.is_empty() {
        lines.push(format!(
            "X-PHONETIC-LAST-NAME:{}",
            escape_vcard_value(kana_last)
        ));
    }
    let kana_first = contact.first_name_kana.trim();
    if !kana_first.is_empty() {
        lines.push(format!(
            "X-PHONETIC-FIRST-NAME:{}",
            escape_vcard_value(kana_first)
        ));
    }
    if options.include_sort_string {
        let kana = contact.display_kana();
        if !kana.is_empty() {
            lines.push(format!("SORT-STRING:{}", escape_vcard_value(&kana)));
        }
    }

    let email = contact.email.trim();
    if !email.is_empty() {
        lines.push(format!("EMAIL;TYPE=INTERNET:{}", escape_vcard_value(email)));
    }
    let phone = contact.phone.trim();
    if !phone.is_empty() {
        lines.push(format!("TEL;TYPE=VOICE:{}", escape_vcard_value(phone)));
    }

    if options.include_address && contact.has_any_address() {
        let adr_line = format!(
            "ADR;TYPE=HOME:;;{};{};{};{};",
            escape_vcard_value(&contact.street_and_building()),
            escape_vcard_value(contact.city.trim()),
            escape_vcard_value(contact.prefecture.trim()),
            escape_vcard_value(contact.postal_code.trim())
        );
        lines.push(adr_line);
    }

    lines.push("END:VCARD".to_string());

    let mut out = String::new();
    for line in lines {
        out.push_str(&fold_vcard_line(&line));
        out.push_str("\r\n");
    }
    out
}

/// 複数連絡先を 1 つの `.vcf`（UTF-8・CRLF）文字列へ連結出力する。
pub fn format_contacts_vcard(contacts: &[&Contact], options: VCardOptions) -> String {
    let mut out = String::new();
    for c in contacts {
        out.push_str(&format_contact_vcard(c, options));
    }
    out
}

/// vCard 文字列を UTF-8（BOM なし）で書き出し、ディスクへフラッシュする。
pub fn write_vcard_file(path: &Path, content: &str) -> Result<(), std::io::Error> {
    super::write_utf8_file_synced(path, content, false)
}

fn is_windows_reserved_device_name(name: &str) -> bool {
    let base = name.split('.').next().unwrap_or(name).trim_end_matches(' ');
    let upper = base.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// Windows ファイル名禁止文字・末尾ドット/空白・予約デバイス名を安全化する。
pub fn sanitize_filename(name: &str) -> String {
    let replaced: String = name
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = replaced.trim_end_matches([' ', '.']).to_string();
    if trimmed.is_empty() {
        return trimmed;
    }
    if is_windows_reserved_device_name(&trimmed) {
        format!("_{trimmed}")
    } else {
        trimmed
    }
}

/// 既定の `.vcf` ファイル名を決定する。
pub fn default_vcard_filename(contacts: &[&Contact], yyyymmdd: &str) -> String {
    if contacts.len() == 1 {
        let safe = sanitize_filename(&contacts[0].display_name());
        if safe.is_empty() {
            "contact.vcf".to_string()
        } else {
            format!("{safe}.vcf")
        }
    } else {
        format!("contacts_{yyyymmdd}.vcf")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_escape_vcard_value() {
        assert_eq!(escape_vcard_value(r"A\B;C,D"), r"A\\B\;C\,D");
        assert_eq!(
            escape_vcard_value("line1\r\nline2\nline3"),
            r"line1\nline2\nline3"
        );
        // 改行以外の制御文字（NUL・タブ・BEL 等）は除去される
        assert_eq!(
            escape_vcard_value("山\0田\t太\x07郎\r\n次行"),
            r"山田太郎\n次行"
        );
    }

    #[test]
    fn test_fold_vcard_line_respects_utf8_boundaries() {
        let long_jp = format!("ADR;TYPE=HOME:;;{}", "あいうえお".repeat(12));
        let folded = fold_vcard_line(&long_jp);
        for (idx, part) in folded.split("\r\n").enumerate() {
            assert!(
                part.len() <= 75,
                "line {idx} exceeded 75 bytes: {}",
                part.len()
            );
            if idx > 0 {
                assert!(part.starts_with(' '));
            }
        }
        // 展開復元すれば元文字列と完全一致
        let unfolded = folded.replace("\r\n ", "");
        assert_eq!(unfolded, long_jp);
    }

    #[test]
    fn test_format_contact_vcard_fields_and_qr_option() {
        let c = Contact {
            last_name: "山田;家".into(),
            first_name: "太郎,Jr".into(),
            last_name_kana: "ヤマダ".into(),
            first_name_kana: "タロウ".into(),
            email: "yamada@example.com".into(),
            phone: "090-1234-5678".into(),
            postal_code: "750-0001".into(),
            prefecture: "山口県".into(),
            city: "下関市".into(),
            street: "○○1-2".into(),
            building: "△△101".into(),
            memo: "社内限定メモ".into(),
            ..Default::default()
        };
        let vcf = format_contact_vcard(&c, VCardOptions::default());
        assert!(vcf.contains("VERSION:3.0\r\n"));
        assert!(vcf.contains("N:山田\\;家;太郎\\,Jr;;;\r\n"));
        assert!(vcf.contains("SORT-STRING:ヤマダ タロウ\r\n"));
        assert!(vcf.contains("ADR;TYPE=HOME:;;○○1-2 △△101;下関市;山口県;750-0001;\r\n"));
        assert!(!vcf.contains("NOTE:"));
        assert!(!vcf.contains("社内限定メモ"));

        let qr_vcf = format_contact_vcard(
            &c,
            VCardOptions {
                include_address: false,
                include_sort_string: false,
            },
        );
        assert!(!qr_vcf.contains("SORT-STRING:"));
        assert!(!qr_vcf.contains("ADR;"));
        assert!(!qr_vcf.contains("NOTE:"));
        assert!(!qr_vcf.contains("社内限定メモ"));
    }

    #[test]
    fn test_default_vcard_filename() {
        let c1 = Contact {
            last_name: "山田/太郎:".into(),
            ..Default::default()
        };
        assert_eq!(default_vcard_filename(&[&c1], "20261222"), "山田_太郎_.vcf");
        let c2 = Contact {
            last_name: "鈴木".into(),
            ..Default::default()
        };
        assert_eq!(
            default_vcard_filename(&[&c1, &c2], "20261222"),
            "contacts_20261222.vcf"
        );
    }

    #[test]
    fn test_sanitize_filename_reserved_device_names() {
        assert_eq!(sanitize_filename("CON"), "_CON");
        assert_eq!(sanitize_filename("nul"), "_nul");
        assert_eq!(sanitize_filename("Com1.txt"), "_Com1.txt");
        assert_eq!(sanitize_filename("CON .txt"), "_CON .txt");
        assert_eq!(sanitize_filename("AUX   .vcf"), "_AUX   .vcf");
        assert_eq!(sanitize_filename("LPT9"), "_LPT9");
        assert_eq!(sanitize_filename("CONTEST"), "CONTEST");
        let c = Contact {
            last_name: "AUX".into(),
            ..Default::default()
        };
        assert_eq!(default_vcard_filename(&[&c], "20261223"), "_AUX.vcf");
    }

    #[test]
    fn test_write_vcard_file_utf8_no_bom() {
        let path = std::env::temp_dir().join(format!("qc_vcf_{}.vcf", uuid::Uuid::new_v4()));
        let c = Contact {
            last_name: "山田".into(),
            first_name: "太郎".into(),
            ..Default::default()
        };
        let content = format_contacts_vcard(&[&c], VCardOptions::default());
        write_vcard_file(&path, &content).expect("write vcard");
        let bytes = std::fs::read(&path).expect("read vcard");
        assert!(!bytes.starts_with(&[0xEF, 0xBB, 0xBF]));
        assert_eq!(bytes, content.as_bytes());
        let _ = std::fs::remove_file(&path);
    }
}
