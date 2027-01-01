//! メーリングリスト出力（2 書式・特殊文字エスケープ・空メール抽出・UTF-8 保存）。

use std::path::Path;

use crate::model::{Contact, MailingListFormat};
use crate::validation::{is_valid_email_or_empty, trim_and_sanitize};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MailingListOutput {
    pub text: String,
    pub included_count: usize,
    pub skipped_names: Vec<String>,
}

/// 出力書式に応じて表示名の特殊文字をエスケープする。
/// - `NameCommaEmail`: `,` または `"` を含む場合、名前全体を `"` で囲み内部 `"` を `""` へ置換。
/// - `NameAngleEmail`: RFC 5322 特殊文字を含む場合、名前全体を `"` で囲み内部 `\` / `"` をエスケープ。
pub fn format_mailing_list_name(name: &str, format: MailingListFormat) -> String {
    match format {
        MailingListFormat::NameCommaEmail => {
            if name.contains(',') || name.contains('"') {
                format!("\"{}\"", name.replace('"', "\"\""))
            } else {
                name.to_string()
            }
        }
        MailingListFormat::NameAngleEmail => {
            let needs_quote = name.chars().any(|c| {
                matches!(
                    c,
                    ',' | '<' | '>' | '"' | ';' | '\\' | '(' | ')' | ':' | '@' | '[' | ']'
                )
            });
            if needs_quote {
                let escaped = name.replace('\\', "\\\\").replace('"', "\\\"");
                format!("\"{escaped}\"")
            } else {
                name.to_string()
            }
        }
    }
}

/// チェック済み連絡先配列からメーリングリスト文字列（CRLF 終端）とスキップ一覧を構築する。
/// メールアドレスが空欄またはホワイトリスト形式不正の連絡先は安全のため出力から除外する。
pub fn build_mailing_list(contacts: &[&Contact], format: MailingListFormat) -> MailingListOutput {
    let mut text = String::new();
    let mut included_count = 0usize;
    let mut skipped_names = Vec::new();

    for c in contacts {
        let name = trim_and_sanitize(&c.display_name());
        let email = trim_and_sanitize(&c.email);
        if email.is_empty() || !is_valid_email_or_empty(&email) {
            skipped_names.push(name);
            continue;
        }
        let safe_name = format_mailing_list_name(&name, format);
        match format {
            MailingListFormat::NameCommaEmail => {
                text.push_str(&format!("{safe_name}, {email},\r\n"));
            }
            MailingListFormat::NameAngleEmail => {
                text.push_str(&format!("{safe_name} <{email}>,\r\n"));
            }
        }
        included_count += 1;
    }

    MailingListOutput {
        text,
        included_count,
        skipped_names,
    }
}

pub fn write_utf8_text(path: &Path, text: &str, with_bom: bool) -> Result<(), std::io::Error> {
    super::write_utf8_file_synced(path, text, with_bom)
}

pub fn default_mailing_list_filename(yyyymmdd: &str) -> String {
    format!("mailing_list_{yyyymmdd}.txt")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mailing_list_formats_and_escaping() {
        let c1 = Contact {
            last_name: "山田".into(),
            first_name: "太郎".into(),
            email: "yamada@example.com".into(),
            ..Default::default()
        };
        let c2 = Contact {
            last_name: "ABC, Inc.".into(),
            email: "info@abc.example".into(),
            ..Default::default()
        };
        let c3 = Contact {
            last_name: "鈴木".into(),
            first_name: "花子".into(),
            ..Default::default()
        };
        let c4 = Contact {
            last_name: "担当 \"A\" <営業>".into(),
            email: "sales@example.com".into(),
            ..Default::default()
        };

        let out_comma =
            build_mailing_list(&[&c1, &c2, &c3, &c4], MailingListFormat::NameCommaEmail);
        assert_eq!(out_comma.included_count, 3);
        assert_eq!(out_comma.skipped_names, vec!["鈴木 花子"]);
        assert_eq!(
            out_comma.text,
            "山田 太郎, yamada@example.com,\r\n\"ABC, Inc.\", info@abc.example,\r\n\"担当 \"\"A\"\" <営業>\", sales@example.com,\r\n"
        );

        let out_angle =
            build_mailing_list(&[&c1, &c2, &c3, &c4], MailingListFormat::NameAngleEmail);
        assert_eq!(out_angle.included_count, 3);
        assert_eq!(
            out_angle.text,
            "山田 太郎 <yamada@example.com>,\r\n\"ABC, Inc.\" <info@abc.example>,\r\n\"担当 \\\"A\\\" <営業>\" <sales@example.com>,\r\n"
        );
    }

    #[test]
    fn test_write_utf8_text_bom() {
        let path = std::env::temp_dir().join(format!("qc_ml_{}.txt", uuid::Uuid::new_v4()));
        write_utf8_text(&path, "abc\r\n", true).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(bytes, [0xEF, 0xBB, 0xBF, b'a', b'b', b'c', b'\r', b'\n']);
        write_utf8_text(&path, "abc\r\n", false).unwrap();
        let bytes_no_bom = std::fs::read(&path).unwrap();
        assert_eq!(bytes_no_bom, b"abc\r\n");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn test_mailing_list_strips_control_chars_and_skips_invalid_emails() {
        let c_ctrl = Contact {
            last_name: "山田\r\n改行".into(),
            email: "yamada@example.com\r\n".into(),
            ..Default::default()
        };
        let c_inj = Contact {
            last_name: "攻撃者".into(),
            email: "a@example.com, evil@example.com".into(),
            ..Default::default()
        };
        let c_header = Contact {
            last_name: "ヘッダ注入".into(),
            email: "yamada@example.com\r\nbcc:evil@example.com".into(),
            ..Default::default()
        };
        let out = build_mailing_list(
            &[&c_ctrl, &c_inj, &c_header],
            MailingListFormat::NameCommaEmail,
        );
        assert_eq!(out.included_count, 1);
        assert_eq!(out.skipped_names, vec!["攻撃者", "ヘッダ注入"]);
        assert_eq!(out.text, "山田改行, yamada@example.com,\r\n");
    }
}
