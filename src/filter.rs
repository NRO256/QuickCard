//! カテゴリー絞り込み・複数語 AND 検索・並び替え。

use std::cmp::Ordering;
use std::collections::HashSet;

use crate::model::{AddressBook, Contact, MissingFieldFilter, SortKey, SortOrder};
use crate::validation::normalize_for_search_and_sort;

pub const ALL_CATEGORIES_ID: &str = "all";

fn contact_matches_tokens(contact: &Contact, tokens: &[String]) -> bool {
    if tokens.is_empty() {
        return true;
    }
    let haystack = normalize_for_search_and_sort(&format!(
        "{} {} {} {} {} {} {} {} {} {} {} {} {}",
        contact.last_name,
        contact.first_name,
        contact.display_name(),
        contact.last_name_kana,
        contact.first_name_kana,
        contact.display_kana(),
        contact.email,
        contact.phone,
        contact.postal_code,
        contact.prefecture,
        contact.city,
        contact.street,
        contact.building,
    ));
    tokens.iter().all(|tok| haystack.contains(tok))
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct ContactSortKey {
    primary: String,
    secondary: String,
    id: String,
}

fn build_sort_key(contact: &Contact, sort_key: SortKey) -> ContactSortKey {
    match sort_key {
        SortKey::Kana => {
            let display_name_norm = normalize_for_search_and_sort(&contact.display_name());
            let kana_raw = contact.display_kana();
            let primary = if kana_raw.is_empty() {
                display_name_norm.clone()
            } else {
                normalize_for_search_and_sort(&kana_raw)
            };
            ContactSortKey {
                primary,
                secondary: display_name_norm,
                id: contact.id.clone(),
            }
        }
        SortKey::Name => ContactSortKey {
            primary: normalize_for_search_and_sort(&contact.display_name()),
            secondary: String::new(),
            id: contact.id.clone(),
        },
        SortKey::CreatedAt => ContactSortKey {
            primary: contact.created_at.clone(),
            secondary: String::new(),
            id: contact.id.clone(),
        },
    }
}

fn compare_sort_keys(a: &ContactSortKey, b: &ContactSortKey, sort_order: SortOrder) -> Ordering {
    let ord = a.cmp(b);
    match sort_order {
        SortOrder::Asc => ord,
        SortOrder::Desc => ord.reverse(),
    }
}

/// カテゴリー・検索クエリ・欠損値フィルタ・並び替えを適用し、`book.contacts` へのインデックス配列を返す。
pub fn filter_and_sort_indices_with_missing(
    book: &AddressBook,
    category_id: &str,
    query: &str,
    missing_filter: MissingFieldFilter,
    sort_key: SortKey,
    sort_order: SortOrder,
) -> Vec<usize> {
    let tokens: Vec<String> = query
        .split(|c: char| c.is_whitespace() || c == '\u{3000}')
        .filter(|t| !t.is_empty())
        .map(normalize_for_search_and_sort)
        .collect();

    let show_all = category_id.is_empty() || category_id == ALL_CATEGORIES_ID;
    let mut keyed: Vec<(usize, ContactSortKey)> = book
        .contacts
        .iter()
        .enumerate()
        .filter(|(_, c)| {
            (show_all || c.category_ids.iter().any(|id| id == category_id))
                && missing_filter.matches(c)
                && contact_matches_tokens(c, &tokens)
        })
        .map(|(i, c)| (i, build_sort_key(c, sort_key)))
        .collect();

    keyed.sort_by(|a, b| compare_sort_keys(&a.1, &b.1, sort_order));
    keyed.into_iter().map(|(i, _)| i).collect()
}

/// カテゴリー・検索クエリ・並び替えを適用し、`book.contacts` へのインデックス配列を返す。
pub fn filter_and_sort_indices(
    book: &AddressBook,
    category_id: &str,
    query: &str,
    sort_key: SortKey,
    sort_order: SortOrder,
) -> Vec<usize> {
    filter_and_sort_indices_with_missing(
        book,
        category_id,
        query,
        MissingFieldFilter::None,
        sort_key,
        sort_order,
    )
}

/// 全連絡先を現在のソートキー・ソート順で抽出する（全件エクスポート用）。
pub fn all_contacts_sorted<'a>(
    book: &'a AddressBook,
    sort_key: SortKey,
    sort_order: SortOrder,
) -> Vec<&'a Contact> {
    let mut keyed: Vec<(&'a Contact, ContactSortKey)> = book
        .contacts
        .iter()
        .map(|c| (c, build_sort_key(c, sort_key)))
        .collect();
    keyed.sort_by(|a, b| compare_sort_keys(&a.1, &b.1, sort_order));
    keyed.into_iter().map(|(c, _)| c).collect()
}

/// 全チェック済み連絡先（表示外含む）を現在のソートキー・ソート順で抽出する。
pub fn checked_contacts_sorted<'a>(
    book: &'a AddressBook,
    checked_ids: &HashSet<String>,
    sort_key: SortKey,
    sort_order: SortOrder,
) -> Vec<&'a Contact> {
    let mut keyed: Vec<(&'a Contact, ContactSortKey)> = book
        .contacts
        .iter()
        .filter(|c| checked_ids.contains(&c.id))
        .map(|c| (c, build_sort_key(c, sort_key)))
        .collect();
    keyed.sort_by(|a, b| compare_sort_keys(&a.1, &b.1, sort_order));
    keyed.into_iter().map(|(c, _)| c).collect()
}

/// チェック済みのうち現在表示されていない件数を返す。
pub fn count_hidden_checked(
    book: &AddressBook,
    visible_indices: &[usize],
    checked_ids: &HashSet<String>,
) -> usize {
    if checked_ids.is_empty() {
        return 0;
    }
    let visible_checked = visible_indices
        .iter()
        .filter(|&&i| {
            book.contacts
                .get(i)
                .is_some_and(|c| checked_ids.contains(&c.id))
        })
        .count();
    let total_checked = book
        .contacts
        .iter()
        .filter(|c| checked_ids.contains(&c.id))
        .count();
    total_checked.saturating_sub(visible_checked)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Category, UNCATEGORIZED_ID};

    fn sample_book() -> AddressBook {
        AddressBook {
            schema_version: 1,
            categories: vec![
                Category {
                    id: UNCATEGORIZED_ID.into(),
                    name: "未分類".into(),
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
            contacts: vec![
                Contact {
                    id: "1".into(),
                    category_ids: vec!["work".into(), "club".into()],
                    last_name: "山田".into(),
                    first_name: "太郎".into(),
                    last_name_kana: "ヤマダ".into(),
                    first_name_kana: "タロウ".into(),
                    email: "yamada@example.com".into(),
                    prefecture: "山口県".into(),
                    city: "下関市".into(),
                    created_at: "2026-01-02T00:00:00+09:00".into(),
                    ..Default::default()
                },
                Contact {
                    id: "2".into(),
                    category_ids: vec![UNCATEGORIZED_ID.into()],
                    last_name: "安藤".into(),
                    first_name: "花子".into(),
                    last_name_kana: "アンドウ".into(),
                    first_name_kana: "ハナコ".into(),
                    email: "ando@example.com".into(),
                    created_at: "2026-01-01T00:00:00+09:00".into(),
                    ..Default::default()
                },
                Contact {
                    id: "3".into(),
                    category_ids: vec!["work".into()],
                    last_name: "佐藤".into(),
                    first_name: "次郎".into(),
                    // フリガナ未入力でフォールバック確認
                    email: "sato@example.jp".into(),
                    created_at: "2026-01-03T00:00:00+09:00".into(),
                    ..Default::default()
                },
            ],
        }
    }

    #[test]
    fn test_search_hiragana_halfwidth_and_multiword() {
        let book = sample_book();
        let res = filter_and_sort_indices(
            &book,
            ALL_CATEGORIES_ID,
            "やまだ　下関",
            SortKey::Kana,
            SortOrder::Asc,
        );
        assert_eq!(res, vec![0]);
        let res_hw = filter_and_sort_indices(
            &book,
            ALL_CATEGORIES_ID,
            "ｱﾝﾄﾞｳ",
            SortKey::Kana,
            SortOrder::Asc,
        );
        assert_eq!(res_hw, vec![1]);
    }

    #[test]
    fn test_sort_keys_and_hidden_checked() {
        let book = sample_book();
        let asc_kana =
            filter_and_sort_indices(&book, ALL_CATEGORIES_ID, "", SortKey::Kana, SortOrder::Asc);
        // アンドウ < ヤマダ < 佐藤（漢字はカタカナよりコードポイントが後）
        assert_eq!(asc_kana, vec![1, 0, 2]);

        let desc_created = filter_and_sort_indices(
            &book,
            ALL_CATEGORIES_ID,
            "",
            SortKey::CreatedAt,
            SortOrder::Desc,
        );
        assert_eq!(desc_created, vec![2, 0, 1]);

        let work_only = filter_and_sort_indices(&book, "work", "", SortKey::Kana, SortOrder::Asc);
        assert_eq!(work_only, vec![0, 2]);
        let club_only = filter_and_sort_indices(&book, "club", "", SortKey::Kana, SortOrder::Asc);
        assert_eq!(club_only, vec![0]);
        let mut checked = HashSet::new();
        checked.insert("1".to_string());
        checked.insert("2".to_string());
        assert_eq!(count_hidden_checked(&book, &work_only, &checked), 1);
        // 範囲外インデックスが混入してもパニックしないこと
        assert_eq!(count_hidden_checked(&book, &[0, 999], &checked), 1);
    }

    #[test]
    fn test_filter_and_sort_1000_contacts_correctness_and_speed() {
        let mut book = AddressBook::new_default();
        for i in 0..1000usize {
            book.contacts.push(Contact {
                id: format!("id-{i:04}"),
                category_ids: vec![UNCATEGORIZED_ID.into()],
                last_name: format!("山田{i:04}"),
                first_name: "太郎".into(),
                last_name_kana: format!("ヤマダ{:04}", 999 - i),
                first_name_kana: "タロウ".into(),
                email: format!("user{i}@example.com"),
                prefecture: if i % 2 == 0 {
                    "山口県".into()
                } else {
                    "東京都".into()
                },
                city: "下関市".into(),
                created_at: format!("2026-12-22T00:00:{:02}+09:00", i % 60),
                ..Default::default()
            });
        }
        let started = std::time::Instant::now();
        let res = filter_and_sort_indices(
            &book,
            ALL_CATEGORIES_ID,
            "やまだ 山口",
            SortKey::Kana,
            SortOrder::Asc,
        );
        let elapsed = started.elapsed();
        assert_eq!(res.len(), 500);
        // フリガナ昇順で 999-i が最小（i=998 が先頭）
        assert_eq!(book.contacts[res[0]].id, "id-0998");
        assert!(
            elapsed.as_millis() < 250,
            "1000-contact filter+sort took too long: {} ms",
            elapsed.as_millis()
        );
    }

    #[test]
    fn test_checked_contacts_sorted_and_name_desc() {
        let book = sample_book();
        let mut checked = HashSet::new();
        checked.insert("1".to_string());
        checked.insert("2".to_string());
        checked.insert("3".to_string());

        let sorted_asc = checked_contacts_sorted(&book, &checked, SortKey::Kana, SortOrder::Asc);
        let ids_asc: Vec<&str> = sorted_asc.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids_asc, vec!["2", "1", "3"]);

        let sorted_desc = checked_contacts_sorted(&book, &checked, SortKey::Name, SortOrder::Desc);
        let ids_desc: Vec<&str> = sorted_desc.iter().map(|c| c.id.as_str()).collect();
        // 漢字コード順降順（山田 > 安藤 > 佐藤）
        assert_eq!(ids_desc.len(), 3);
        assert_ne!(ids_desc[0], ids_desc[2]);

        // 空白・全角空白のみのクエリは全件一致
        let all = filter_and_sort_indices(
            &book,
            ALL_CATEGORIES_ID,
            "  　 ",
            SortKey::CreatedAt,
            SortOrder::Asc,
        );
        assert_eq!(all, vec![1, 0, 2]);
    }

    #[test]
    fn test_missing_field_filters_and_all_contacts_sorted() {
        let mut book = sample_book();
        // 0: 山田 太郎（都道府県・市区町村あり、番地・建物名・郵便番号・電話なし、フリガナ両あり）
        // 1: 安藤 花子（住所全空、フリガナ両あり）
        // 2: 佐藤 次郎（住所全空、フリガナ全空）
        book.contacts[0].street = "○○町1-2".into();
        book.contacts[1].prefecture = "東京都".into();
        book.contacts[1].first_name_kana.clear(); // セイあり・メイ空 → Kana 未入力に一致
        book.contacts[2].first_name.clear(); // 名空

        let pref_missing = filter_and_sort_indices_with_missing(
            &book,
            ALL_CATEGORIES_ID,
            "",
            MissingFieldFilter::Prefecture,
            SortKey::CreatedAt,
            SortOrder::Asc,
        );
        assert_eq!(pref_missing, vec![2]);

        let city_missing = filter_and_sort_indices_with_missing(
            &book,
            ALL_CATEGORIES_ID,
            "",
            MissingFieldFilter::City,
            SortKey::CreatedAt,
            SortOrder::Asc,
        );
        assert_eq!(city_missing, vec![1, 2]);

        let any_addr = filter_and_sort_indices_with_missing(
            &book,
            ALL_CATEGORIES_ID,
            "",
            MissingFieldFilter::AnyAddressCore,
            SortKey::CreatedAt,
            SortOrder::Asc,
        );
        // 0 は都道府県・市区町村・番地すべて入力済みなので除外
        assert_eq!(any_addr, vec![1, 2]);

        let kana_missing = filter_and_sort_indices_with_missing(
            &book,
            ALL_CATEGORIES_ID,
            "",
            MissingFieldFilter::Kana,
            SortKey::CreatedAt,
            SortOrder::Asc,
        );
        // 1 はメイ空、2 はセイ・メイとも空なので両方一致
        assert_eq!(kana_missing, vec![1, 2]);

        let first_name_missing = filter_and_sort_indices_with_missing(
            &book,
            ALL_CATEGORIES_ID,
            "",
            MissingFieldFilter::FirstName,
            SortKey::CreatedAt,
            SortOrder::Asc,
        );
        assert_eq!(first_name_missing, vec![2]);

        // カテゴリー + 検索語との AND 結合
        let combined = filter_and_sort_indices_with_missing(
            &book,
            "work",
            "佐藤",
            MissingFieldFilter::Prefecture,
            SortKey::Kana,
            SortOrder::Asc,
        );
        assert_eq!(combined, vec![2]);

        // 全件ソート
        let all_sorted = all_contacts_sorted(&book, SortKey::CreatedAt, SortOrder::Desc);
        let ids: Vec<&str> = all_sorted.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, vec!["3", "1", "2"]);
    }
}
