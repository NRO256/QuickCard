//! QuickCard コアデータモデル定義。

use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const SCHEMA_VERSION: u32 = 2;
pub const UNCATEGORIZED_ID: &str = "uncategorized";
pub const UNCATEGORIZED_NAME: &str = "未分類";

pub const PREFECTURES: [&str; 47] = [
    "北海道",
    "青森県",
    "岩手県",
    "宮城県",
    "秋田県",
    "山形県",
    "福島県",
    "茨城県",
    "栃木県",
    "群馬県",
    "埼玉県",
    "千葉県",
    "東京都",
    "神奈川県",
    "新潟県",
    "富山県",
    "石川県",
    "福井県",
    "山梨県",
    "長野県",
    "岐阜県",
    "静岡県",
    "愛知県",
    "三重県",
    "滋賀県",
    "京都府",
    "大阪府",
    "兵庫県",
    "奈良県",
    "和歌山県",
    "鳥取県",
    "島根県",
    "岡山県",
    "広島県",
    "山口県",
    "徳島県",
    "香川県",
    "愛媛県",
    "高知県",
    "福岡県",
    "佐賀県",
    "長崎県",
    "熊本県",
    "大分県",
    "宮崎県",
    "鹿児島県",
    "沖縄県",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Category {
    pub id: String,
    pub name: String,
    pub order: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "ContactWire")]
pub struct Contact {
    pub id: String,
    pub category_ids: Vec<String>,
    pub last_name: String,
    #[serde(default)]
    pub first_name: String,
    #[serde(default)]
    pub last_name_kana: String,
    #[serde(default)]
    pub first_name_kana: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub phone: String,
    #[serde(default)]
    pub postal_code: String,
    #[serde(default)]
    pub prefecture: String,
    #[serde(default)]
    pub city: String,
    #[serde(default)]
    pub street: String,
    #[serde(default)]
    pub building: String,
    #[serde(default)]
    pub memo: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
}

/// v1（単一 `category_id`）と v2（複数 `category_ids`）の両方を受け入れるデシリアライズ専用型。
#[derive(Deserialize)]
struct ContactWire {
    #[serde(default)]
    id: String,
    #[serde(default)]
    category_ids: Vec<String>,
    #[serde(default)]
    category_id: Option<String>,
    #[serde(default)]
    last_name: String,
    #[serde(default)]
    first_name: String,
    #[serde(default)]
    last_name_kana: String,
    #[serde(default)]
    first_name_kana: String,
    #[serde(default)]
    email: String,
    #[serde(default)]
    phone: String,
    #[serde(default)]
    postal_code: String,
    #[serde(default)]
    prefecture: String,
    #[serde(default)]
    city: String,
    #[serde(default)]
    street: String,
    #[serde(default)]
    building: String,
    #[serde(default)]
    memo: String,
    #[serde(default)]
    created_at: String,
    #[serde(default)]
    updated_at: String,
}

impl From<ContactWire> for Contact {
    fn from(w: ContactWire) -> Self {
        let category_ids = if !w.category_ids.is_empty() {
            w.category_ids
        } else if let Some(cid) = w.category_id {
            if cid.trim().is_empty() {
                Vec::new()
            } else {
                vec![cid]
            }
        } else {
            Vec::new()
        };
        Self {
            id: w.id,
            category_ids,
            last_name: w.last_name,
            first_name: w.first_name,
            last_name_kana: w.last_name_kana,
            first_name_kana: w.first_name_kana,
            email: w.email,
            phone: w.phone,
            postal_code: w.postal_code,
            prefecture: w.prefecture,
            city: w.city,
            street: w.street,
            building: w.building,
            memo: w.memo,
            created_at: w.created_at,
            updated_at: w.updated_at,
        }
    }
}

impl Contact {
    /// 表示名（姓・名両方ありなら半角スペース 1 つで結合、姓のみなら姓）。
    pub fn display_name(&self) -> String {
        join_two(&self.last_name, &self.first_name)
    }

    /// 表示フリガナ（セイ・メイ両方ありなら半角スペース 1 つで結合）。
    pub fn display_kana(&self) -> String {
        join_two(&self.last_name_kana, &self.first_name_kana)
    }

    /// 番地と建物名を半角スペース 1 つで結合する（vCard ADR 要素 3 用）。
    pub fn street_and_building(&self) -> String {
        join_two(&self.street, &self.building)
    }

    /// 住所表示文字列（都道府県＋市区町村＋番地、建物名がある場合は半角スペース結合）。
    pub fn display_address(&self) -> String {
        let mut base = String::with_capacity(
            self.prefecture.len() + self.city.len() + self.street.len() + self.building.len() + 1,
        );
        base.push_str(self.prefecture.trim());
        base.push_str(self.city.trim());
        base.push_str(self.street.trim());
        let bld = self.building.trim();
        if !bld.is_empty() {
            if !base.is_empty() {
                base.push(' ');
            }
            base.push_str(bld);
        }
        base
    }

    /// 郵便番号または住所 4 項目のいずれかが入力されているか。
    pub fn has_any_address(&self) -> bool {
        !self.postal_code.trim().is_empty()
            || !self.prefecture.trim().is_empty()
            || !self.city.trim().is_empty()
            || !self.street.trim().is_empty()
            || !self.building.trim().is_empty()
    }

    /// 検証済み入力値から新規 `Contact` を構築する。
    pub fn from_validated(
        id: String,
        category_ids: Vec<String>,
        valid: crate::validation::ValidatedContactInput,
        now: String,
    ) -> Self {
        Self {
            id,
            category_ids,
            last_name: valid.last_name,
            first_name: valid.first_name,
            last_name_kana: valid.last_name_kana,
            first_name_kana: valid.first_name_kana,
            email: valid.email,
            phone: valid.phone,
            postal_code: valid.postal_code,
            prefecture: valid.prefecture,
            city: valid.city,
            street: valid.street,
            building: valid.building,
            memo: valid.memo,
            created_at: now.clone(),
            updated_at: now,
        }
    }

    /// 検証済み入力値で既存 `Contact` の全編集項目と更新日時を上書きする。
    pub fn apply_validated(
        &mut self,
        category_ids: Vec<String>,
        valid: crate::validation::ValidatedContactInput,
        now: String,
    ) {
        self.category_ids = category_ids;
        self.last_name = valid.last_name;
        self.first_name = valid.first_name;
        self.last_name_kana = valid.last_name_kana;
        self.first_name_kana = valid.first_name_kana;
        self.email = valid.email;
        self.phone = valid.phone;
        self.postal_code = valid.postal_code;
        self.prefecture = valid.prefecture;
        self.city = valid.city;
        self.street = valid.street;
        self.building = valid.building;
        self.memo = valid.memo;
        self.updated_at = now;
    }
}

/// 一括カテゴリー変更の操作種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BulkCategoryMode {
    Add,
    Remove,
    Replace,
}

/// 一括カテゴリー変更後の正規化済みカテゴリー ID 配列を算出する。
pub fn compute_bulk_next_categories(
    book: &AddressBook,
    current: &[String],
    mode: BulkCategoryMode,
    target_id: &str,
) -> Vec<String> {
    let mut next = current.to_vec();
    match mode {
        BulkCategoryMode::Add => {
            if !next.iter().any(|id| id == target_id) {
                next.push(target_id.to_string());
            }
        }
        BulkCategoryMode::Remove => {
            next.retain(|id| id != target_id);
        }
        BulkCategoryMode::Replace => {
            next.clear();
            next.push(target_id.to_string());
        }
    }
    book.normalize_contact_categories(&next)
}

fn normalize_category_ids_with_order(raw_ids: &[String], ordered_user_ids: &[&str]) -> Vec<String> {
    let selected: std::collections::HashSet<&str> = raw_ids.iter().map(|s| s.as_str()).collect();
    let mut user_cats: Vec<String> = ordered_user_ids
        .iter()
        .filter(|&&id| selected.contains(id))
        .map(|&id| id.to_string())
        .collect();
    if user_cats.is_empty() {
        user_cats.push(UNCATEGORIZED_ID.to_string());
    }
    user_cats
}

fn join_two(a: &str, b: &str) -> String {
    let a = a.trim();
    let b = b.trim();
    match (a.is_empty(), b.is_empty()) {
        (true, true) => String::new(),
        (false, true) => a.to_string(),
        (true, false) => b.to_string(),
        (false, false) => format!("{a} {b}"),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddressBook {
    pub schema_version: u32,
    pub categories: Vec<Category>,
    pub contacts: Vec<Contact>,
}

impl AddressBook {
    pub fn new_default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            categories: vec![Category {
                id: UNCATEGORIZED_ID.to_string(),
                name: UNCATEGORIZED_NAME.to_string(),
                order: 0,
            }],
            contacts: Vec::new(),
        }
    }

    pub fn category_name(&self, category_id: &str) -> &str {
        self.categories
            .iter()
            .find(|c| c.id == category_id)
            .map(|c| c.name.as_str())
            .unwrap_or(UNCATEGORIZED_NAME)
    }

    /// 連絡先の複数カテゴリー ID を表示順で「、」区切りの表示文字列へ変換する。
    pub fn category_names_joined(&self, category_ids: &[String]) -> String {
        let normalized = self.normalize_contact_categories(category_ids);
        let names: Vec<&str> = normalized.iter().map(|id| self.category_name(id)).collect();
        names.join("、")
    }

    /// 単一連絡先のカテゴリー ID 配列を正規化する。
    /// - 存在しない ID と重複を除去する。
    /// - ユーザー定義カテゴリーが 1 つ以上あれば `uncategorized` を除外する。
    /// - `self.categories` の表示順（order 昇順）へ並べる。
    /// - 空になった場合は `vec!["uncategorized"]` を返す。
    pub fn normalize_contact_categories(&self, raw_ids: &[String]) -> Vec<String> {
        let ordered_user_ids: Vec<&str> = self
            .categories
            .iter()
            .filter(|c| c.id != UNCATEGORIZED_ID)
            .map(|c| c.id.as_str())
            .collect();
        normalize_category_ids_with_order(raw_ids, &ordered_user_ids)
    }

    /// 予約カテゴリー `uncategorized` を先頭（order=0）へ補完・固定し、
    /// 空/重複 ID および孤立連絡先を安全に修復する。
    pub fn normalize_integrity(&mut self) {
        self.categories.retain(|c| c.id != UNCATEGORIZED_ID);
        self.categories.sort_by_key(|c| c.order);
        self.categories.insert(
            0,
            Category {
                id: UNCATEGORIZED_ID.to_string(),
                name: UNCATEGORIZED_NAME.to_string(),
                order: 0,
            },
        );

        let mut seen_cat_ids = std::collections::HashSet::with_capacity(self.categories.len());
        for (idx, cat) in self.categories.iter_mut().enumerate() {
            if idx == 0 {
                cat.id = UNCATEGORIZED_ID.to_string();
                cat.name = UNCATEGORIZED_NAME.to_string();
                cat.order = 0;
                seen_cat_ids.insert(cat.id.clone());
                continue;
            }
            if cat.id.trim().is_empty() || seen_cat_ids.contains(&cat.id) {
                let mut fresh = new_uuid_v4();
                while seen_cat_ids.contains(&fresh) {
                    fresh = new_uuid_v4();
                }
                cat.id = fresh;
            }
            let sanitized_name = crate::validation::trim_and_sanitize(&cat.name);
            cat.name = if sanitized_name.is_empty() {
                format!("カテゴリー {idx}")
            } else {
                sanitized_name
            };
            cat.order = idx as i32;
            seen_cat_ids.insert(cat.id.clone());
        }

        let ordered_user_ids: Vec<String> = self
            .categories
            .iter()
            .filter(|c| c.id != UNCATEGORIZED_ID)
            .map(|c| c.id.clone())
            .collect();
        let ordered_user_refs: Vec<&str> = ordered_user_ids.iter().map(|s| s.as_str()).collect();
        let mut seen_contact_ids = std::collections::HashSet::with_capacity(self.contacts.len());
        for contact in &mut self.contacts {
            if contact.id.trim().is_empty() || seen_contact_ids.contains(&contact.id) {
                let mut fresh = new_uuid_v4();
                while seen_contact_ids.contains(&fresh) {
                    fresh = new_uuid_v4();
                }
                contact.id = fresh;
            }
            seen_contact_ids.insert(contact.id.clone());
            contact.category_ids =
                normalize_category_ids_with_order(&contact.category_ids, &ordered_user_refs);
            contact.last_name = crate::validation::trim_and_sanitize(&contact.last_name);
            contact.first_name = crate::validation::trim_and_sanitize(&contact.first_name);
            contact.last_name_kana = crate::validation::trim_and_sanitize(&contact.last_name_kana);
            contact.first_name_kana =
                crate::validation::trim_and_sanitize(&contact.first_name_kana);
            contact.email = crate::validation::trim_and_sanitize(&contact.email);
            contact.phone = crate::validation::trim_and_sanitize(&contact.phone);
            contact.postal_code = crate::validation::trim_and_sanitize(&contact.postal_code);
            contact.prefecture = crate::validation::trim_and_sanitize(&contact.prefecture);
            contact.city = crate::validation::trim_and_sanitize(&contact.city);
            contact.street = crate::validation::trim_and_sanitize(&contact.street);
            contact.building = crate::validation::trim_and_sanitize(&contact.building);
            contact.memo = crate::validation::trim_and_sanitize(&contact.memo);
            contact.created_at = crate::validation::trim_and_sanitize(&contact.created_at);
            contact.updated_at = crate::validation::trim_and_sanitize(&contact.updated_at);
        }
        self.schema_version = SCHEMA_VERSION;
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortKey {
    #[default]
    Kana,
    Name,
    CreatedAt,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortOrder {
    #[default]
    Asc,
    Desc,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MailingListFormat {
    #[default]
    NameCommaEmail,
    NameAngleEmail,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum QrEccLevel {
    #[default]
    M,
    L,
}

/// 欠損値（未入力項目）による絞り込み条件。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MissingFieldFilter {
    #[default]
    None,
    /// 都道府県・市区町村・番地のいずれかが未入力
    AnyAddressCore,
    PostalCode,
    Prefecture,
    City,
    Street,
    Building,
    Email,
    Phone,
    /// セイ・メイのどちらか一方でも未入力
    Kana,
    FirstName,
}

impl MissingFieldFilter {
    /// 連絡先がこの欠損値フィルタ条件に一致するか判定する。
    pub fn matches(self, c: &Contact) -> bool {
        match self {
            Self::None => true,
            Self::AnyAddressCore => {
                c.prefecture.trim().is_empty()
                    || c.city.trim().is_empty()
                    || c.street.trim().is_empty()
            }
            Self::PostalCode => c.postal_code.trim().is_empty(),
            Self::Prefecture => c.prefecture.trim().is_empty(),
            Self::City => c.city.trim().is_empty(),
            Self::Street => c.street.trim().is_empty(),
            Self::Building => c.building.trim().is_empty(),
            Self::Email => c.email.trim().is_empty(),
            Self::Phone => c.phone.trim().is_empty(),
            Self::Kana => c.last_name_kana.trim().is_empty() || c.first_name_kana.trim().is_empty(),
            Self::FirstName => c.first_name.trim().is_empty(),
        }
    }

    /// 画面表示・ステータスバー通知用の日本語ラベルを返す。
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "すべて（フィルタなし）",
            Self::AnyAddressCore => "住所いずれか未入力",
            Self::PostalCode => "郵便番号が未入力",
            Self::Prefecture => "都道府県が未入力",
            Self::City => "市区町村が未入力",
            Self::Street => "番地が未入力",
            Self::Building => "建物名が未入力",
            Self::Email => "メールアドレスが未入力",
            Self::Phone => "電話番号が未入力",
            Self::Kana => "フリガナが未入力",
            Self::FirstName => "名が未入力",
        }
    }
}

pub fn new_uuid_v4() -> String {
    Uuid::new_v4().to_string()
}

/// タイムゾーンオフセット（分・東が正）から ISO 8601 文字列を生成する。
pub fn format_iso8601(
    year: u16,
    month: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    offset_minutes: i32,
) -> String {
    let sign = if offset_minutes >= 0 { '+' } else { '-' };
    let abs = offset_minutes.abs();
    let off_h = abs / 60;
    let off_m = abs % 60;
    format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}{sign}{off_h:02}:{off_m:02}"
    )
}

/// OS のローカル時刻とローカルタイムゾーンオフセット付き ISO 8601 文字列を取得する。
#[cfg(windows)]
pub fn now_iso8601_local() -> String {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    use windows_sys::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
    const TIME_ZONE_ID_UNKNOWN: u32 = 0;
    const TIME_ZONE_ID_STANDARD: u32 = 1;
    const TIME_ZONE_ID_DAYLIGHT: u32 = 2;

    unsafe {
        let mut st: SYSTEMTIME = core::mem::zeroed();
        GetLocalTime(&raw mut st);
        let mut tzi: TIME_ZONE_INFORMATION = core::mem::zeroed();
        let tz_id = GetTimeZoneInformation(&raw mut tzi);
        // Windows の Bias は UTC = local + Bias（分）なので、ISO 8601 のオフセットは符号反転
        let bias = match tz_id {
            TIME_ZONE_ID_DAYLIGHT => tzi.Bias + tzi.DaylightBias,
            TIME_ZONE_ID_STANDARD => tzi.Bias + tzi.StandardBias,
            TIME_ZONE_ID_UNKNOWN => tzi.Bias,
            _ => 0,
        };
        let offset_minutes = -bias;
        format_iso8601(
            st.wYear,
            st.wMonth,
            st.wDay,
            st.wHour,
            st.wMinute,
            st.wSecond,
            offset_minutes,
        )
    }
}

#[cfg(not(windows))]
pub fn now_iso8601_local() -> String {
    format_iso8601(1970, 1, 1, 0, 0, 0, 0)
}

/// 既定ファイル名用のローカル日付（YYYYMMDD）を取得する。
#[cfg(windows)]
pub fn today_yyyymmdd_local() -> String {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;

    unsafe {
        let mut st: SYSTEMTIME = core::mem::zeroed();
        GetLocalTime(&raw mut st);
        format!("{:04}{:02}{:02}", st.wYear, st.wMonth, st.wDay)
    }
}

#[cfg(not(windows))]
pub fn today_yyyymmdd_local() -> String {
    "19700101".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_contact_display_helpers() {
        let mut c = Contact {
            last_name: "山田".into(),
            first_name: "太郎".into(),
            last_name_kana: "ヤマダ".into(),
            first_name_kana: "タロウ".into(),
            prefecture: "山口県".into(),
            city: "下関市".into(),
            street: "○○町1-2-3".into(),
            building: "△△マンション101".into(),
            ..Default::default()
        };
        assert_eq!(c.display_name(), "山田 太郎");
        assert_eq!(c.display_kana(), "ヤマダ タロウ");
        assert_eq!(c.street_and_building(), "○○町1-2-3 △△マンション101");
        assert_eq!(c.display_address(), "山口県下関市○○町1-2-3 △△マンション101");
        assert!(c.has_any_address());

        c.first_name.clear();
        c.building.clear();
        assert_eq!(c.display_name(), "山田");
        assert_eq!(c.display_address(), "山口県下関市○○町1-2-3");
    }

    #[test]
    fn test_format_iso8601_offsets() {
        assert_eq!(
            format_iso8601(2026, 12, 22, 14, 30, 5, 540),
            "2026-12-22T14:30:05+09:00"
        );
        assert_eq!(
            format_iso8601(2026, 1, 2, 3, 4, 5, -300),
            "2026-01-02T03:04:05-05:00"
        );
        assert_eq!(
            format_iso8601(2026, 6, 1, 0, 0, 0, 0),
            "2026-06-01T00:00:00+00:00"
        );
    }

    #[test]
    fn test_normalize_integrity_restores_uncategorized_and_orphans() {
        let mut book = AddressBook {
            schema_version: 1,
            categories: vec![
                Category {
                    id: "work".into(),
                    name: "仕事".into(),
                    order: 10,
                },
                Category {
                    id: "personal".into(),
                    name: "個人".into(),
                    order: 2,
                },
            ],
            contacts: vec![
                Contact {
                    id: "1".into(),
                    category_ids: vec!["missing".into()],
                    last_name: "佐藤".into(),
                    ..Default::default()
                },
                Contact {
                    id: "2".into(),
                    category_ids: vec!["work".into(), UNCATEGORIZED_ID.into(), "personal".into()],
                    last_name: "鈴木".into(),
                    ..Default::default()
                },
            ],
        };
        book.normalize_integrity();
        assert_eq!(book.categories[0].id, UNCATEGORIZED_ID);
        assert_eq!(book.categories[0].order, 0);
        assert_eq!(book.categories[1].id, "personal");
        assert_eq!(book.categories[1].order, 1);
        assert_eq!(book.categories[2].id, "work");
        assert_eq!(book.categories[2].order, 2);
        assert_eq!(book.contacts[0].category_ids, vec![UNCATEGORIZED_ID]);
        // ユーザー定義カテゴリーがあるため未分類は除外され、order 順（personal -> work）に並ぶ
        assert_eq!(book.contacts[1].category_ids, vec!["personal", "work"]);
        assert_eq!(
            book.category_names_joined(&book.contacts[1].category_ids),
            "個人、仕事"
        );
    }

    #[test]
    fn test_normalize_integrity_deduplicates_empty_and_duplicate_ids() {
        let mut book = AddressBook {
            schema_version: 1,
            categories: vec![
                Category {
                    id: UNCATEGORIZED_ID.into(),
                    name: "未分類".into(),
                    order: 0,
                },
                Category {
                    id: "".into(),
                    name: "   ".into(),
                    order: 1,
                },
                Category {
                    id: "dup".into(),
                    name: "仕事A".into(),
                    order: 2,
                },
                Category {
                    id: "dup".into(),
                    name: "仕事B".into(),
                    order: 3,
                },
            ],
            contacts: vec![
                Contact {
                    id: "".into(),
                    category_ids: vec!["dup".into()],
                    last_name: "A".into(),
                    ..Default::default()
                },
                Contact {
                    id: "same".into(),
                    category_ids: vec!["dup".into()],
                    last_name: "B".into(),
                    ..Default::default()
                },
                Contact {
                    id: "same".into(),
                    category_ids: vec!["dup".into()],
                    last_name: "C".into(),
                    ..Default::default()
                },
            ],
        };
        book.normalize_integrity();
        let cat_ids: std::collections::HashSet<&str> =
            book.categories.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(cat_ids.len(), 4);
        assert!(
            book.categories
                .iter()
                .all(|c| !c.id.is_empty() && !c.name.trim().is_empty())
        );

        let contact_ids: std::collections::HashSet<&str> =
            book.contacts.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(contact_ids.len(), 3);
        assert!(book.contacts.iter().all(|c| !c.id.is_empty()));
    }

    #[test]
    fn test_normalize_integrity_deduplicates_uncategorized_and_sanitizes_cat_name() {
        let mut book = AddressBook {
            schema_version: 1,
            categories: vec![
                Category {
                    id: UNCATEGORIZED_ID.into(),
                    name: "改変名".into(),
                    order: 5,
                },
                Category {
                    id: UNCATEGORIZED_ID.into(),
                    name: "重複未分類".into(),
                    order: 1,
                },
                Category {
                    id: "work".into(),
                    name: "　仕事\r\n部門  ".into(),
                    order: 2,
                },
            ],
            contacts: Vec::new(),
        };
        book.normalize_integrity();
        assert_eq!(book.categories.len(), 2);
        assert_eq!(book.categories[0].id, UNCATEGORIZED_ID);
        assert_eq!(book.categories[0].name, UNCATEGORIZED_NAME);
        assert_eq!(book.categories[1].id, "work");
        assert_eq!(book.categories[1].name, "仕事部門");
    }

    #[test]
    fn test_contact_deserialize_without_memo_defaults_empty() {
        let legacy_json = r#"{
            "id": "legacy-1",
            "category_id": "uncategorized",
            "last_name": "山田",
            "first_name": "太郎"
        }"#;
        let c: Contact = serde_json::from_str(legacy_json).expect("legacy json should deserialize");
        assert_eq!(c.last_name, "山田");
        assert_eq!(c.category_ids, vec!["uncategorized"]);
        assert_eq!(c.memo, "");
    }

    #[test]
    fn test_compute_bulk_next_categories_all_modes() {
        let book = AddressBook {
            schema_version: SCHEMA_VERSION,
            categories: vec![
                Category {
                    id: UNCATEGORIZED_ID.into(),
                    name: UNCATEGORIZED_NAME.into(),
                    order: 0,
                },
                Category {
                    id: "work".into(),
                    name: "仕事".into(),
                    order: 1,
                },
                Category {
                    id: "club".into(),
                    name: "役員会".into(),
                    order: 2,
                },
            ],
            contacts: Vec::new(),
        };

        // Add: 未分類 → 仕事（未分類は自動除外）
        assert_eq!(
            compute_bulk_next_categories(
                &book,
                &[UNCATEGORIZED_ID.into()],
                BulkCategoryMode::Add,
                "work"
            ),
            vec!["work"]
        );
        // Add: 役員会 + 仕事 → order 順で [仕事, 役員会]
        assert_eq!(
            compute_bulk_next_categories(&book, &["club".into()], BulkCategoryMode::Add, "work"),
            vec!["work", "club"]
        );
        // Add: 既に所属しているカテゴリーの重複追加は変化なし
        assert_eq!(
            compute_bulk_next_categories(&book, &["work".into()], BulkCategoryMode::Add, "work"),
            vec!["work"]
        );

        // Remove: 複数所属から 1 つ解除 → 残りを維持
        assert_eq!(
            compute_bulk_next_categories(
                &book,
                &["work".into(), "club".into()],
                BulkCategoryMode::Remove,
                "work"
            ),
            vec!["club"]
        );
        // Remove: 最後の 1 つを解除 → 未分類へフォールバック
        assert_eq!(
            compute_bulk_next_categories(&book, &["work".into()], BulkCategoryMode::Remove, "work"),
            vec![UNCATEGORIZED_ID]
        );
        // Remove: 未所属カテゴリーの解除 → 変化なし
        assert_eq!(
            compute_bulk_next_categories(&book, &["work".into()], BulkCategoryMode::Remove, "club"),
            vec!["work"]
        );

        // Replace: 複数所属 → 単一カテゴリーへ置換
        assert_eq!(
            compute_bulk_next_categories(
                &book,
                &["work".into(), "club".into()],
                BulkCategoryMode::Replace,
                "club"
            ),
            vec!["club"]
        );
        // Replace: 未分類へ置換
        assert_eq!(
            compute_bulk_next_categories(
                &book,
                &["work".into()],
                BulkCategoryMode::Replace,
                UNCATEGORIZED_ID
            ),
            vec![UNCATEGORIZED_ID]
        );
    }

    #[test]
    fn test_contact_from_and_apply_validated() {
        let valid = crate::validation::ValidatedContactInput {
            category_ids: vec!["work".into()],
            last_name: "山田".into(),
            first_name: "太郎".into(),
            email: "yamada@example.com".into(),
            memo: "初回".into(),
            ..Default::default()
        };
        let mut c = Contact::from_validated(
            "id-1".into(),
            vec!["work".into()],
            valid.clone(),
            "2026-12-28T10:00:00+09:00".into(),
        );
        assert_eq!(c.id, "id-1");
        assert_eq!(c.created_at, "2026-12-28T10:00:00+09:00");
        assert_eq!(c.updated_at, "2026-12-28T10:00:00+09:00");
        assert!(valid.matches_fields(&c, &["work".into()], &["work".into()]));

        let raw = crate::validation::RawContactInput::from_contact(&c);
        assert_eq!(raw.last_name, "山田");
        assert_eq!(raw.memo, "初回");

        let mut updated = valid;
        updated.memo = "更新後".into();
        assert!(!updated.matches_fields(&c, &["work".into()], &["work".into()]));
        c.apply_validated(
            vec!["club".into()],
            updated,
            "2026-12-28T11:00:00+09:00".into(),
        );
        assert_eq!(c.category_ids, vec!["club"]);
        assert_eq!(c.memo, "更新後");
        assert_eq!(c.created_at, "2026-12-28T10:00:00+09:00");
        assert_eq!(c.updated_at, "2026-12-28T11:00:00+09:00");
    }

    #[test]
    fn test_normalize_integrity_sanitizes_contact_control_chars() {
        let mut book = AddressBook::new_default();
        book.contacts.push(Contact {
            id: "c1".into(),
            category_ids: vec![UNCATEGORIZED_ID.into()],
            last_name: " 山田\0\r\n ".into(),
            first_name: "太郎\t".into(),
            email: " taro@example.com\0 ".into(),
            phone: "090\x07-1234".into(),
            memo: "メモ\0改行\n禁止".into(),
            ..Default::default()
        });
        book.normalize_integrity();
        let c = &book.contacts[0];
        assert_eq!(c.last_name, "山田");
        assert_eq!(c.first_name, "太郎");
        assert_eq!(c.email, "taro@example.com");
        assert_eq!(c.phone, "090-1234");
        assert_eq!(c.memo, "メモ改行禁止");
    }
}
