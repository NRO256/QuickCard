//! QuickCard コア層の結合テスト（保存・暗号化・vCard 往復・一括カテゴリー・出力・設定）。

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use quickcard::config::{AppConfig, load_config, save_config};
use quickcard::crypto::EncryptionPassword;
use quickcard::direct_action::{build_google_maps_url, build_mailto_url};
use quickcard::export::csv::{format_contacts_csv, write_csv_file};
use quickcard::export::mailing_list::build_mailing_list;
use quickcard::export::vcard::{VCardOptions, format_contacts_vcard, write_vcard_file};
use quickcard::filter::{
    ALL_CATEGORIES_ID, all_contacts_sorted, filter_and_sort_indices_with_missing,
};
use quickcard::history::UndoHistory;
use quickcard::import::vcard::{analyze_duplicates, parse_vcard_file};
use quickcard::model::{
    AddressBook, BulkCategoryMode, Category, Contact, MailingListFormat, MissingFieldFilter,
    QrEccLevel, SortKey, SortOrder, UNCATEGORIZED_ID, compute_bulk_next_categories, new_uuid_v4,
    now_iso8601_local,
};
use quickcard::qr::{build_qr_vcard_payload, encode_contact_qr};
use quickcard::storage::{
    CONTACTS_BAK_NAME, CONTACTS_FILE_NAME, ContactsFileKind, inspect_contacts_file, load_contacts,
    load_contacts_with_password, save_contacts, save_contacts_with_password,
};
use quickcard::validation::{RawContactInput, validate_contact_fields};

fn make_temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "quickcard_it_{}_{}_{}",
        label,
        std::process::id(),
        new_uuid_v4()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

struct ContactSeed<'a> {
    category_ids: &'a [&'a str],
    last_name: &'a str,
    first_name: &'a str,
    last_kana: &'a str,
    first_kana: &'a str,
    email: &'a str,
    phone: &'a str,
    prefecture: &'a str,
    city: &'a str,
    street: &'a str,
    memo: &'a str,
}

fn make_validated_contact(seed: ContactSeed<'_>) -> Contact {
    let cat_ids: Vec<String> = seed.category_ids.iter().map(|&s| s.to_string()).collect();
    let raw = RawContactInput {
        category_ids: cat_ids.clone(),
        last_name: seed.last_name.to_string(),
        first_name: seed.first_name.to_string(),
        last_name_kana: seed.last_kana.to_string(),
        first_name_kana: seed.first_kana.to_string(),
        email: seed.email.to_string(),
        phone: seed.phone.to_string(),
        postal_code: "750-0001".to_string(),
        prefecture: seed.prefecture.to_string(),
        city: seed.city.to_string(),
        street: seed.street.to_string(),
        building: "テストビル 2F".to_string(),
        memo: seed.memo.to_string(),
    };
    let valid = validate_contact_fields(&raw).expect("valid contact input");
    Contact::from_validated(new_uuid_v4(), cat_ids, valid, now_iso8601_local())
}

#[test]
fn test_end_to_end_plaintext_and_encrypted_lifecycle() {
    let dir = make_temp_dir("lifecycle");
    let contacts_path = dir.join(CONTACTS_FILE_NAME);
    let bak_path = dir.join(CONTACTS_BAK_NAME);

    let mut book = AddressBook::new_default();
    book.categories.push(Category {
        id: "work".into(),
        name: "仕事".into(),
        order: 1,
    });
    book.contacts.push(make_validated_contact(ContactSeed {
        category_ids: &["work"],
        last_name: "山田",
        first_name: "太郎",
        last_kana: "ヤマダ",
        first_kana: "タロウ",
        email: "taro@example.com",
        phone: "090-1111-2222",
        prefecture: "山口県",
        city: "下関市",
        street: "中央1-2-3",
        memo: "社内メモ秘密情報",
    }));

    // 1. 平文保存と 2 回目保存時のバックアップ生成
    save_contacts(&contacts_path, &book).expect("first plaintext save");
    assert_eq!(
        inspect_contacts_file(&contacts_path).expect("inspect plain"),
        ContactsFileKind::Plain
    );
    book.contacts.push(make_validated_contact(ContactSeed {
        category_ids: &[UNCATEGORIZED_ID],
        last_name: "佐藤",
        first_name: "花子",
        last_kana: "サトウ",
        first_kana: "ハナコ",
        email: "",
        phone: "080-3333-4444",
        prefecture: "",
        city: "",
        street: "",
        memo: "メール未登録",
    }));
    save_contacts(&contacts_path, &book).expect("second plaintext save");
    assert!(bak_path.exists());

    // 2. パスワード暗号化有効化（既存平文バックアップの自動削除含む）
    let pw = EncryptionPassword::new("QuickCard-v1.0.0!".to_string()).expect("valid pw");
    let wrong_pw = EncryptionPassword::new("Wrong-Password!".to_string()).expect("wrong pw");
    save_contacts_with_password(&contacts_path, &book, Some(&pw), true).expect("encrypted save");
    assert_eq!(
        inspect_contacts_file(&contacts_path).expect("inspect encrypted"),
        ContactsFileKind::Encrypted
    );
    assert!(!bak_path.exists());

    // 3. 誤パスワード拒否と正パスワード復号一致
    assert!(load_contacts_with_password(&contacts_path, Some(&wrong_pw)).is_err());
    let (decrypted, is_enc) =
        load_contacts_with_password(&contacts_path, Some(&pw)).expect("decrypt contacts");
    assert!(is_enc);
    assert_eq!(decrypted.contacts.len(), 2);
    assert_eq!(decrypted.contacts[0].memo, "社内メモ秘密情報");

    // 4. 暗号化解除して平文へ復帰
    save_contacts_with_password(&contacts_path, &decrypted, None, false).expect("revert plaintext");
    assert_eq!(
        inspect_contacts_file(&contacts_path).expect("inspect reverted"),
        ContactsFileKind::Plain
    );
    let reloaded = load_contacts(&contacts_path).expect("reload plaintext");
    assert_eq!(reloaded.contacts.len(), 2);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_end_to_end_vcard_export_import_and_dedup() {
    let dir = make_temp_dir("vcard_roundtrip");
    let vcf_path = dir.join("contacts_export.vcf");

    let mut book = AddressBook::new_default();
    book.contacts.push(make_validated_contact(ContactSeed {
        category_ids: &[UNCATEGORIZED_ID],
        last_name: "高橋",
        first_name: "健一",
        last_kana: "タカハシ",
        first_kana: "ケンイチ",
        email: "kenichi@example.jp",
        phone: "03-1234-5678",
        prefecture: "東京都",
        city: "千代田区",
        street: "丸の内1-1-1",
        memo: "vCardへ出力されないメモ",
    }));
    let refs: Vec<&Contact> = book.contacts.iter().collect();
    let vcf_text = format_contacts_vcard(&refs, VCardOptions::default());
    assert!(!vcf_text.contains("vCardへ出力されないメモ"));
    write_vcard_file(&vcf_path, &vcf_text).expect("write vcf");

    let report = parse_vcard_file(&vcf_path).expect("parse exported vcf");
    assert_eq!(report.entries.len(), 1);
    assert_eq!(report.skipped_empty_name, 0);
    assert_eq!(report.invalid_email_cleared, 0);

    let dup = analyze_duplicates(&book.contacts, &report.entries);
    assert_eq!(dup.duplicate_count, 1);
    assert_eq!(dup.unique_count, 0);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_end_to_end_bulk_category_filter_and_exports() {
    let dir = make_temp_dir("exports");
    let mut book = AddressBook::new_default();
    book.categories.push(Category {
        id: "work".into(),
        name: "仕事".into(),
        order: 1,
    });
    book.categories.push(Category {
        id: "club".into(),
        name: "役員会".into(),
        order: 2,
    });

    let mut c1 = make_validated_contact(ContactSeed {
        category_ids: &["work"],
        last_name: "鈴木",
        first_name: "一郎",
        last_kana: "スズキ",
        first_kana: "イチロウ",
        email: "ichiro@example.com",
        phone: "090-0000-0001",
        prefecture: "福岡県",
        city: "北九州市",
        street: "小倉北区1-1",
        memo: "メモ1",
    });
    let c2 = make_validated_contact(ContactSeed {
        category_ids: &[UNCATEGORIZED_ID],
        last_name: "田中",
        first_name: "美咲",
        last_kana: "タナカ",
        first_kana: "ミサキ",
        email: "",
        phone: "090-0000-0002",
        prefecture: "",
        city: "",
        street: "",
        memo: "メモ2",
    });

    // 一括カテゴリー追加・解除・置換の統合確認
    c1.category_ids =
        compute_bulk_next_categories(&book, &c1.category_ids, BulkCategoryMode::Add, "club");
    assert_eq!(
        c1.category_ids,
        vec!["work".to_string(), "club".to_string()]
    );
    c1.category_ids =
        compute_bulk_next_categories(&book, &c1.category_ids, BulkCategoryMode::Remove, "work");
    assert_eq!(c1.category_ids, vec!["club".to_string()]);
    c1.category_ids = compute_bulk_next_categories(
        &book,
        &c1.category_ids,
        BulkCategoryMode::Replace,
        UNCATEGORIZED_ID,
    );
    assert_eq!(c1.category_ids, vec![UNCATEGORIZED_ID.to_string()]);

    book.contacts.push(c1);
    book.contacts.push(c2);

    // 欠損値フィルタ（住所基本 3 項目いずれか未入力）
    let missing_addr = filter_and_sort_indices_with_missing(
        &book,
        ALL_CATEGORIES_ID,
        "",
        MissingFieldFilter::AnyAddressCore,
        SortKey::Kana,
        SortOrder::Asc,
    );
    assert_eq!(missing_addr.len(), 1);
    assert_eq!(book.contacts[missing_addr[0]].last_name, "田中");

    // 全件 13 列 CSV エクスポート（メモ含む・UTF-8 BOM なし・CRLF）
    let all_sorted = all_contacts_sorted(&book, SortKey::Kana, SortOrder::Asc);
    let csv_text = format_contacts_csv(&book, &all_sorted);
    assert!(csv_text.contains("メモ1"));
    assert!(csv_text.contains("メモ2"));
    assert!(csv_text.contains("\r\n"));
    let csv_path = dir.join("all.csv");
    write_csv_file(&csv_path, &csv_text).expect("write csv");
    let csv_bytes = fs::read(&csv_path).expect("read csv");
    assert!(!csv_bytes.starts_with(&[0xEF, 0xBB, 0xBF]));

    // メーリングリスト出力（空メール抽出）
    let ml = build_mailing_list(&all_sorted, MailingListFormat::NameAngleEmail);
    assert_eq!(ml.included_count, 1);
    assert_eq!(ml.skipped_names, vec!["田中 美咲".to_string()]);

    // QR 生成（メモ非含有・住所あり/なし）と直接アクション URL
    let qr_payload = build_qr_vcard_payload(&book.contacts[0], true);
    assert!(!qr_payload.contains("メモ1"));
    let mat = encode_contact_qr(&book.contacts[0], true, QrEccLevel::M).expect("qr encode");
    assert!(mat.size > 0);
    assert!(build_mailto_url(&book.contacts[0]).is_some());
    assert!(build_mailto_url(&book.contacts[1]).is_none());
    assert!(build_google_maps_url(&book.contacts[0]).is_some());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_end_to_end_undo_redo_and_config_persistence() {
    let dir = make_temp_dir("history_config");
    let cfg_path = dir.join("config.json");

    // Undo / Redo 履歴とアドレス帳状態の整合性
    let mut history: UndoHistory<AddressBook> = UndoHistory::default();
    let mut book = AddressBook::new_default();
    history.push("新規登録", book.clone());
    book.contacts.push(make_validated_contact(ContactSeed {
        category_ids: &[UNCATEGORIZED_ID],
        last_name: "伊藤",
        first_name: "誠",
        last_kana: "イトウ",
        first_kana: "マコト",
        email: "makoto@example.com",
        phone: "",
        prefecture: "",
        city: "",
        street: "",
        memo: "",
    }));
    let (label, undone) = history.commit_undo(book.clone()).expect("undo");
    assert_eq!(label, "新規登録");
    assert!(undone.contacts.is_empty());
    let (_, redone) = history.commit_redo(undone).expect("redo");
    assert_eq!(redone.contacts.len(), 1);

    // config.json 保存・再読込・破損フォールバック
    let mut cfg = AppConfig::default();
    cfg.window.width_dip = 1040;
    cfg.view.sort_key = SortKey::Name;
    save_config(&cfg_path, &cfg).expect("save config");
    let loaded = load_config(&cfg_path);
    assert_eq!(loaded.window.width_dip, 1040);
    assert_eq!(loaded.view.sort_key, SortKey::Name);

    fs::write(&cfg_path, "{broken json").expect("corrupt config");
    let fallback = load_config(&cfg_path);
    assert_eq!(
        fallback.window.width_dip,
        AppConfig::default().window.width_dip
    );

    let checked: HashSet<String> = redone.contacts.iter().map(|c| c.id.clone()).collect();
    assert_eq!(checked.len(), 1);

    let _ = fs::remove_dir_all(&dir);
}
