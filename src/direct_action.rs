//! 選択連絡先からの直接アクション（`mailto:`・Google マップ URL 生成）。

use crate::model::Contact;
use crate::validation::is_valid_email_or_empty;

const GOOGLE_MAPS_SEARCH_BASE: &str = "https://www.google.com/maps/search/?api=1&query=";

/// RFC 3986 非予約文字（ASCII 英数字・`-`・`.`・`_`・`~`）以外を UTF-8 パーセントエンコードする。
pub fn percent_encode_utf8(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 3);
    for &b in input.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(hex_upper(b >> 4));
            out.push(hex_upper(b & 0x0F));
        }
    }
    out
}

/// `mailto:` の宛先部用に、安全なメールアドレス文字以外をパーセントエンコードする。
/// `?`・`&`・制御文字等によるヘッダインジェクションを防止する。
fn encode_mailto_addr(email: &str) -> String {
    let mut out = String::with_capacity(email.len());
    for &b in email.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'@' | b'.' | b'-' | b'_' | b'+') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(hex_upper(b >> 4));
            out.push(hex_upper(b & 0x0F));
        }
    }
    out
}

fn hex_upper(nibble: u8) -> char {
    match nibble {
        0..=9 => (b'0' + nibble) as char,
        10..=15 => (b'A' + (nibble - 10)) as char,
        _ => '0',
    }
}

/// 選択中の連絡先から `mailto:` URL を生成する。
/// メールアドレスが空、または形式不正の場合は `None` を返す。
pub fn build_mailto_url(contact: &Contact) -> Option<String> {
    let email = contact.email.trim();
    if email.is_empty() || !is_valid_email_or_empty(email) {
        return None;
    }
    Some(format!("mailto:{}", encode_mailto_addr(email)))
}

/// 選択中の連絡先から Google マップ検索 URL を生成する。
/// 住所 4 項目（都道府県・市区町村・番地・建物名）があればその結合文字列を使用し、
/// すべて空で郵便番号のみある場合は郵便番号を使用する。いずれも空の場合は `None` を返す。
pub fn build_google_maps_url(contact: &Contact) -> Option<String> {
    let addr = contact.display_address();
    let query = if !addr.is_empty() {
        addr
    } else {
        let postal = contact.postal_code.trim();
        if postal.is_empty() {
            return None;
        }
        postal.to_string()
    };
    Some(format!(
        "{GOOGLE_MAPS_SEARCH_BASE}{}",
        percent_encode_utf8(&query)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_build_mailto_url_valid_and_safe() {
        let c = Contact {
            email: "  user.name+tag@example.co.jp  ".into(),
            ..Default::default()
        };
        assert_eq!(
            build_mailto_url(&c).as_deref(),
            Some("mailto:user.name+tag@example.co.jp")
        );

        // クエリインジェクション文字を含むメールはホワイトリスト検証で拒否される
        let c_inj = Contact {
            email: "a?subject=evil&b@example.com".into(),
            ..Default::default()
        };
        assert_eq!(build_mailto_url(&c_inj), None);
    }

    #[test]
    fn test_encode_mailto_addr_escapes_query_chars() {
        // 内部エンコーダ単体でも ? や & をパーセントエンコードする多層防御を確認
        let encoded = encode_mailto_addr("a?subject=evil&b@example.com");
        assert!(!encoded.contains('?'));
        assert!(!encoded.contains('&'));
        assert!(encoded.contains("%3F"));
        assert!(encoded.contains("%26"));
    }

    #[test]
    fn test_build_mailto_url_empty_or_invalid() {
        let empty = Contact::default();
        assert_eq!(build_mailto_url(&empty), None);

        let invalid = Contact {
            email: "not-an-email".into(),
            ..Default::default()
        };
        assert_eq!(build_mailto_url(&invalid), None);
    }

    #[test]
    fn test_build_google_maps_url_full_address_and_postal_fallback() {
        let c = Contact {
            postal_code: "750-0001".into(),
            prefecture: "山口県".into(),
            city: "下関市".into(),
            street: "南部町1-1".into(),
            building: "テストビル2F".into(),
            ..Default::default()
        };
        let url = build_google_maps_url(&c).expect("maps url");
        assert!(url.starts_with(GOOGLE_MAPS_SEARCH_BASE));
        // 建物名との間の半角スペースは %20 へエンコードされる
        assert!(url.contains("%20"));
        assert!(url.contains("1-1"));

        let postal_only = Contact {
            postal_code: "750-0001".into(),
            ..Default::default()
        };
        assert_eq!(
            build_google_maps_url(&postal_only).as_deref(),
            Some("https://www.google.com/maps/search/?api=1&query=750-0001")
        );

        let empty = Contact::default();
        assert_eq!(build_google_maps_url(&empty), None);
    }

    #[test]
    fn test_percent_encode_utf8_special_chars() {
        assert_eq!(percent_encode_utf8("A-1.0_~"), "A-1.0_~");
        assert_eq!(percent_encode_utf8("a&b=c#d"), "a%26b%3Dc%23d");
    }
}
