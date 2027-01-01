//! 入力値の正規化・トリム・必須チェック・メールアドレス検証・共通カナ正規化。

use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ValidationError {
    #[error("姓は必須項目です。入力してください。")]
    EmptyLastName,
    #[error(
        "メールアドレスの形式が正しくありません。正しい形式（例: user@example.com）で入力するか、空欄にしてください。"
    )]
    InvalidEmail,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawContactInput {
    pub category_ids: Vec<String>,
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
    pub memo: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ValidatedContactInput {
    pub category_ids: Vec<String>,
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
    pub memo: String,
}

impl RawContactInput {
    /// 既存の `Contact` から編集フォーム用の初期入力スナップショットを作成する。
    pub fn from_contact(c: &crate::model::Contact) -> Self {
        Self {
            category_ids: c.category_ids.clone(),
            last_name: c.last_name.clone(),
            first_name: c.first_name.clone(),
            last_name_kana: c.last_name_kana.clone(),
            first_name_kana: c.first_name_kana.clone(),
            email: c.email.clone(),
            phone: c.phone.clone(),
            postal_code: c.postal_code.clone(),
            prefecture: c.prefecture.clone(),
            city: c.city.clone(),
            street: c.street.clone(),
            building: c.building.clone(),
            memo: c.memo.clone(),
        }
    }
}

impl ValidatedContactInput {
    /// 正規化済みの新旧カテゴリー配列および 12 テキスト項目が既存 `Contact` と完全一致するか判定する。
    pub fn matches_fields(
        &self,
        existing: &crate::model::Contact,
        normalized_existing_cats: &[String],
        normalized_new_cats: &[String],
    ) -> bool {
        normalized_existing_cats == normalized_new_cats
            && existing.last_name == self.last_name
            && existing.first_name == self.first_name
            && existing.last_name_kana == self.last_name_kana
            && existing.first_name_kana == self.first_name_kana
            && existing.email == self.email
            && existing.phone == self.phone
            && existing.postal_code == self.postal_code
            && existing.prefecture == self.prefecture
            && existing.city == self.city
            && existing.street == self.street
            && existing.building == self.building
            && existing.memo == self.memo
    }
}

/// 前後の空白（ASCII 空白・全角空白）を除去し、制御文字（NUL・改行・タブ等）を除去する。
pub fn trim_and_sanitize(input: &str) -> String {
    let trimmed = input.trim_matches(|c: char| c.is_whitespace() || c == '\u{3000}');
    trimmed.chars().filter(|c| !c.is_control()).collect()
}

/// メールアドレスのホワイトリスト形式検証（空欄は許可）。
/// - `@` がちょうど 1 つでローカル部・ドメイン部ともに非空。
/// - ローカル部: ASCII 英数字と `. ! # $ % ' * + - / = ^ _ ` { | } ~` のみ許可し、先頭・末尾・連続ドット禁止。
/// - ドメイン部: `.` を 1 つ以上含み、`.` 分割の各ラベルが非空で ASCII 英数字と `-` のみ（先頭・末尾 `-` 禁止）。
pub fn is_valid_email_or_empty(email: &str) -> bool {
    if email.is_empty() {
        return true;
    }
    let mut parts = email.split('@');
    let Some(local) = parts.next() else {
        return false;
    };
    let Some(domain) = parts.next() else {
        return false;
    };
    if parts.next().is_some() || local.is_empty() || domain.is_empty() {
        return false;
    }
    if local.starts_with('.') || local.ends_with('.') || local.contains("..") {
        return false;
    }
    if !local.bytes().all(|b| {
        b.is_ascii_alphanumeric()
            || matches!(
                b,
                b'.' | b'!'
                    | b'#'
                    | b'$'
                    | b'%'
                    | b'\''
                    | b'*'
                    | b'+'
                    | b'-'
                    | b'/'
                    | b'='
                    | b'^'
                    | b'_'
                    | b'`'
                    | b'{'
                    | b'|'
                    | b'}'
                    | b'~'
            )
    }) {
        return false;
    }
    if !domain.contains('.') {
        return false;
    }
    domain.split('.').all(|label| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

/// 連絡先入力を全項目トリム・サニタイズし、姓必須・メール形式を検証する。
pub fn validate_contact_fields(
    raw: &RawContactInput,
) -> Result<ValidatedContactInput, ValidationError> {
    let last_name = trim_and_sanitize(&raw.last_name);
    if last_name.is_empty() {
        return Err(ValidationError::EmptyLastName);
    }
    let email = trim_and_sanitize(&raw.email);
    if !is_valid_email_or_empty(&email) {
        return Err(ValidationError::InvalidEmail);
    }
    let mut category_ids = Vec::with_capacity(raw.category_ids.len());
    for cid in &raw.category_ids {
        let cleaned = trim_and_sanitize(cid);
        if !cleaned.is_empty() && !category_ids.contains(&cleaned) {
            category_ids.push(cleaned);
        }
    }
    Ok(ValidatedContactInput {
        category_ids,
        last_name,
        first_name: trim_and_sanitize(&raw.first_name),
        last_name_kana: trim_and_sanitize(&raw.last_name_kana),
        first_name_kana: trim_and_sanitize(&raw.first_name_kana),
        email,
        phone: trim_and_sanitize(&raw.phone),
        postal_code: trim_and_sanitize(&raw.postal_code),
        prefecture: trim_and_sanitize(&raw.prefecture),
        city: trim_and_sanitize(&raw.city),
        street: trim_and_sanitize(&raw.street),
        building: trim_and_sanitize(&raw.building),
        memo: trim_and_sanitize(&raw.memo),
    })
}

fn halfwidth_kana_to_fullwidth(c: char) -> Option<char> {
    match c {
        '｡' => Some('。'),
        '｢' => Some('「'),
        '｣' => Some('」'),
        '､' => Some('、'),
        '･' => Some('・'),
        'ｦ' => Some('ヲ'),
        'ｧ' => Some('ァ'),
        'ｨ' => Some('ィ'),
        'ｩ' => Some('ゥ'),
        'ｪ' => Some('ェ'),
        'ｫ' => Some('ォ'),
        'ｬ' => Some('ャ'),
        'ｭ' => Some('ュ'),
        'ｮ' => Some('ョ'),
        'ｯ' => Some('ッ'),
        'ｰ' => Some('ー'),
        'ｱ' => Some('ア'),
        'ｲ' => Some('イ'),
        'ｳ' => Some('ウ'),
        'ｴ' => Some('エ'),
        'ｵ' => Some('オ'),
        'ｶ' => Some('カ'),
        'ｷ' => Some('キ'),
        'ｸ' => Some('ク'),
        'ｹ' => Some('ケ'),
        'ｺ' => Some('コ'),
        'ｻ' => Some('サ'),
        'ｼ' => Some('シ'),
        'ｽ' => Some('ス'),
        'ｾ' => Some('セ'),
        'ｿ' => Some('ソ'),
        'ﾀ' => Some('タ'),
        'ﾁ' => Some('チ'),
        'ﾂ' => Some('ツ'),
        'ﾃ' => Some('テ'),
        'ﾄ' => Some('ト'),
        'ﾅ' => Some('ナ'),
        'ﾆ' => Some('ニ'),
        'ﾇ' => Some('ヌ'),
        'ﾈ' => Some('ネ'),
        'ﾉ' => Some('ノ'),
        'ﾊ' => Some('ハ'),
        'ﾋ' => Some('ヒ'),
        'ﾌ' => Some('フ'),
        'ﾍ' => Some('ヘ'),
        'ﾎ' => Some('ホ'),
        'ﾏ' => Some('マ'),
        'ﾐ' => Some('ミ'),
        'ﾑ' => Some('ム'),
        'ﾒ' => Some('メ'),
        'ﾓ' => Some('モ'),
        'ﾔ' => Some('ヤ'),
        'ﾕ' => Some('ユ'),
        'ﾖ' => Some('ヨ'),
        'ﾗ' => Some('ラ'),
        'ﾘ' => Some('リ'),
        'ﾙ' => Some('ル'),
        'ﾚ' => Some('レ'),
        'ﾛ' => Some('ロ'),
        'ﾜ' => Some('ワ'),
        'ﾝ' => Some('ン'),
        'ﾞ' => Some('゛'),
        'ﾟ' => Some('゜'),
        _ => None,
    }
}

fn combine_dakuten(base: char) -> Option<char> {
    match base {
        'ウ' => Some('ヴ'),
        'カ' => Some('ガ'),
        'キ' => Some('ギ'),
        'ク' => Some('グ'),
        'ケ' => Some('ゲ'),
        'コ' => Some('ゴ'),
        'サ' => Some('ザ'),
        'シ' => Some('ジ'),
        'ス' => Some('ズ'),
        'セ' => Some('ゼ'),
        'ソ' => Some('ゾ'),
        'タ' => Some('ダ'),
        'チ' => Some('ヂ'),
        'ツ' => Some('ヅ'),
        'テ' => Some('デ'),
        'ト' => Some('ド'),
        'ハ' => Some('バ'),
        'ヒ' => Some('ビ'),
        'フ' => Some('ブ'),
        'ヘ' => Some('ベ'),
        'ホ' => Some('ボ'),
        'ワ' => Some('ヷ'),
        'ヰ' => Some('ヸ'),
        'ヱ' => Some('ヹ'),
        'ヲ' => Some('ヺ'),
        _ => None,
    }
}

fn combine_handakuten(base: char) -> Option<char> {
    match base {
        'ハ' => Some('パ'),
        'ヒ' => Some('ピ'),
        'フ' => Some('プ'),
        'ヘ' => Some('ペ'),
        'ホ' => Some('ポ'),
        _ => None,
    }
}

/// 検索・並び替え共通の正規化関数。
/// - 半角カタカナ（濁点・半濁点結合含む）→ 全角カタカナ
/// - ひらがな → 全角カタカナ
/// - 全角英数字・記号の一部 → 半角、ASCII 英字小文字化
pub fn normalize_for_search_and_sort(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        // 半角カタカナ（濁点・半濁点の 2 文字結合を含む）
        if let Some(full) = halfwidth_kana_to_fullwidth(c) {
            if let Some(&next) = chars.peek() {
                if next == 'ﾞ'
                    && let Some(voiced) = combine_dakuten(full)
                {
                    let _ = chars.next();
                    out.push(voiced);
                    continue;
                }
                if next == 'ﾟ'
                    && let Some(semi) = combine_handakuten(full)
                {
                    let _ = chars.next();
                    out.push(semi);
                    continue;
                }
            }
            out.push(full);
            continue;
        }
        // ひらがな → カタカナ（U+3041..=U+3096 → U+30A1..=U+30F6）
        let code = c as u32;
        if (0x3041..=0x3096).contains(&code)
            && let Some(kata) = char::from_u32(code + 0x60)
        {
            out.push(kata);
            continue;
        }
        // 全角英数字（！〜～ のうち英数字）→ 半角
        if (0xFF10..=0xFF19).contains(&code)
            && let Some(ascii) = char::from_u32(code - 0xFEE0)
        {
            out.push(ascii);
            continue;
        }
        if (0xFF21..=0xFF3A).contains(&code)
            && let Some(ascii) = char::from_u32(code - 0xFEE0)
        {
            out.push(ascii.to_ascii_lowercase());
            continue;
        }
        if (0xFF41..=0xFF5A).contains(&code)
            && let Some(ascii) = char::from_u32(code - 0xFEE0)
        {
            out.push(ascii);
            continue;
        }
        if c == '\u{3000}' {
            out.push(' ');
            continue;
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_trim_and_sanitize() {
        assert_eq!(trim_and_sanitize("　山田\t太郎\n\0  "), "山田太郎");
        assert_eq!(trim_and_sanitize("   "), "");
    }

    #[test]
    fn test_email_validation_strict_cases() {
        assert!(is_valid_email_or_empty(""));
        assert!(is_valid_email_or_empty("user@example.com"));
        assert!(is_valid_email_or_empty(
            "first.last+tag_1-2@sub-1.example.co.jp"
        ));

        assert!(!is_valid_email_or_empty("plain"));
        assert!(!is_valid_email_or_empty("a@b@c.com"));
        assert!(!is_valid_email_or_empty("@example.com"));
        assert!(!is_valid_email_or_empty("user@"));
        assert!(!is_valid_email_or_empty("user@localhost"));
        assert!(!is_valid_email_or_empty("a@.com"));
        assert!(!is_valid_email_or_empty("a@example."));
        assert!(!is_valid_email_or_empty("a@example..com"));
        assert!(!is_valid_email_or_empty("user name@example.com"));
        assert!(!is_valid_email_or_empty("山田@example.com"));
        assert!(!is_valid_email_or_empty("user@ex\u{0000}ample.com"));

        // ローカル部のドット規則違反
        assert!(!is_valid_email_or_empty(".user@example.com"));
        assert!(!is_valid_email_or_empty("user.@example.com"));
        assert!(!is_valid_email_or_empty("us..er@example.com"));

        // ドメイン部のハイフン規則・不正文字違反
        assert!(!is_valid_email_or_empty("user@-example.com"));
        assert!(!is_valid_email_or_empty("user@example-.com"));
        assert!(!is_valid_email_or_empty("user@ex_ample.com"));

        // メーリングリスト構文破壊・ヘッダ注入の恐れがある特殊文字を拒否
        for bad in [
            "a<b@example.com",
            "a>b@example.com",
            "a,b@example.com",
            "a;b@example.com",
            "a\"b@example.com",
            "a\\b@example.com",
            "a(b)@example.com",
            "a[b]@example.com",
            "a:b@example.com",
            "a?subject=evil&b@example.com",
            "a&b@example.com",
        ] {
            assert!(!is_valid_email_or_empty(bad), "should reject: {bad}");
        }
    }

    #[test]
    fn test_validate_contact_fields_trims_and_blocks() {
        let ok = validate_contact_fields(&RawContactInput {
            last_name: "  佐藤　".into(),
            email: "  sato@example.com  ".into(),
            memo: "　紹介者:\r\n田中様\t  ".into(),
            ..Default::default()
        })
        .expect("should succeed");
        assert_eq!(ok.last_name, "佐藤");
        assert_eq!(ok.email, "sato@example.com");
        assert_eq!(ok.memo, "紹介者:田中様");

        assert_eq!(
            validate_contact_fields(&RawContactInput {
                last_name: "　 ".into(),
                ..Default::default()
            }),
            Err(ValidationError::EmptyLastName)
        );
        assert_eq!(
            validate_contact_fields(&RawContactInput {
                last_name: "佐藤".into(),
                email: "bad@.example.com".into(),
                ..Default::default()
            }),
            Err(ValidationError::InvalidEmail)
        );
    }

    #[test]
    fn test_normalize_for_search_and_sort() {
        assert_eq!(normalize_for_search_and_sort("やまだ"), "ヤマダ");
        assert_eq!(normalize_for_search_and_sort("ﾔﾏﾀﾞ"), "ヤマダ");
        assert_eq!(normalize_for_search_and_sort("ﾊﾟﾋﾟﾌﾟﾍﾟﾎﾟ"), "パピプペポ");
        assert_eq!(normalize_for_search_and_sort("ｳﾞｧ"), "ヴァ");
        assert_eq!(normalize_for_search_and_sort("ＡＢＣ１２３"), "abc123");
        assert_eq!(normalize_for_search_and_sort("Example.COM"), "example.com");
    }
}
