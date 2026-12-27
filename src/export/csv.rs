//! 全レコードのカンマ区切りテキスト（CSV / TXT）エクスポート（RFC 4180 準拠・UTF-8 BOM なし・CRLF）。

use std::path::Path;

use crate::model::{AddressBook, Contact};

pub const CSV_HEADERS: [&str; 13] = [
    "カテゴリー",
    "姓",
    "名",
    "セイ",
    "メイ",
    "メールアドレス",
    "電話番号",
    "郵便番号",
    "都道府県",
    "市区町村",
    "番地",
    "建物名",
    "メモ",
];

/// RFC 4180 準拠で 1 フィールドをカンマ区切り用にエスケープする。
/// カンマ、二重引用符、改行（CR / LF）を含む場合は全体を `"` で囲み、内部の `"` を `""` に置換する。
pub fn escape_csv_field(value: &str) -> String {
    if value.contains(',') || value.contains('"') || value.contains('\r') || value.contains('\n') {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

/// 連絡先一覧を 13 列ヘッダー付きのカンマ区切りテキスト（CRLF 改行）へ変換する。
pub fn format_contacts_csv(book: &AddressBook, contacts: &[&Contact]) -> String {
    let mut out = String::new();
    out.push_str(&CSV_HEADERS.join(","));
    out.push_str("\r\n");

    for c in contacts {
        let cat_names = book.category_names_joined(&c.category_ids);
        let fields = [
            cat_names.as_str(),
            c.last_name.as_str(),
            c.first_name.as_str(),
            c.last_name_kana.as_str(),
            c.first_name_kana.as_str(),
            c.email.as_str(),
            c.phone.as_str(),
            c.postal_code.as_str(),
            c.prefecture.as_str(),
            c.city.as_str(),
            c.street.as_str(),
            c.building.as_str(),
            c.memo.as_str(),
        ];
        for (i, f) in fields.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&escape_csv_field(f));
        }
        out.push_str("\r\n");
    }

    out
}

/// カンマ区切りテキストを UTF-8（BOM なし）で書き出す。
pub fn write_csv_file(path: &Path, text: &str) -> Result<(), std::io::Error> {
    super::write_utf8_file_synced(path, text, false)
}

/// 既定ファイル名（`contacts_all_YYYYMMDD.txt`）を返す。
pub fn default_csv_filename(yyyymmdd: &str) -> String {
    format!("contacts_all_{yyyymmdd}.txt")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Category, UNCATEGORIZED_ID};

    #[test]
    fn test_escape_csv_field() {
        assert_eq!(escape_csv_field("山田"), "山田");
        assert_eq!(escape_csv_field("ABC, Inc."), "\"ABC, Inc.\"");
        assert_eq!(escape_csv_field("担当 \"A\""), "\"担当 \"\"A\"\"\"");
        assert_eq!(escape_csv_field("1行目\n2行目"), "\"1行目\n2行目\"");
    }

    #[test]
    fn test_format_contacts_csv_13_columns_and_escaping() {
        let mut book = AddressBook::new_default();
        book.categories.push(Category {
            id: "work".into(),
            name: "仕事, 取引先".into(),
            order: 1,
        });
        book.categories.push(Category {
            id: "vip".into(),
            name: "重要".into(),
            order: 2,
        });
        let c1 = Contact {
            id: "1".into(),
            category_ids: vec!["work".into(), "vip".into()],
            last_name: "山田".into(),
            first_name: "太郎".into(),
            last_name_kana: "ヤマダ".into(),
            first_name_kana: "タロウ".into(),
            email: "yamada@example.com".into(),
            phone: "090-1234-5678".into(),
            postal_code: "750-0001".into(),
            prefecture: "山口県".into(),
            city: "下関市".into(),
            street: "○○町1-2-3".into(),
            building: "ビル \"A\"".into(),
            memo: "紹介, \"重要\"".into(),
            created_at: "2026-12-23T10:00:00+09:00".into(),
            updated_at: "2026-12-23T10:00:00+09:00".into(),
        };
        let c2 = Contact {
            id: "2".into(),
            category_ids: vec![UNCATEGORIZED_ID.into()],
            last_name: "佐藤".into(),
            ..Default::default()
        };
        book.contacts.push(c1);
        book.contacts.push(c2);

        let refs: Vec<&Contact> = book.contacts.iter().collect();
        let csv = format_contacts_csv(&book, &refs);
        let lines: Vec<&str> = csv.split("\r\n").collect();
        assert_eq!(lines.len(), 4); // ヘッダー + 2件 + 末尾空
        assert_eq!(
            lines[0],
            "カテゴリー,姓,名,セイ,メイ,メールアドレス,電話番号,郵便番号,都道府県,市区町村,番地,建物名,メモ"
        );
        assert_eq!(
            lines[1],
            "\"仕事, 取引先、重要\",山田,太郎,ヤマダ,タロウ,yamada@example.com,090-1234-5678,750-0001,山口県,下関市,○○町1-2-3,\"ビル \"\"A\"\"\",\"紹介, \"\"重要\"\"\""
        );
        assert_eq!(lines[2], "未分類,佐藤,,,,,,,,,,,");
        assert_eq!(lines[3], "");
    }

    #[test]
    fn test_write_csv_file_utf8_no_bom() {
        let path = std::env::temp_dir().join(format!("qc_csv_{}.txt", uuid::Uuid::new_v4()));
        write_csv_file(&path, "カテゴリー,姓\r\n未分類,山田\r\n").unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert!(!bytes.starts_with(&[0xEF, 0xBB, 0xBF]));
        assert_eq!(
            String::from_utf8(bytes).unwrap(),
            "カテゴリー,姓\r\n未分類,山田\r\n"
        );
        let _ = std::fs::remove_file(&path);
    }
}
