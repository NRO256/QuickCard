//! 住所録 JSON（平文／パスワード暗号化）の読み込み・破損防御・欠落ウィンドウゼロ原子的保存・バックアップ管理。

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use thiserror::Error;
use zeroize::Zeroizing;

use crate::crypto::{
    CryptoError, EncryptionPassword, FileEncryptionKind, HEADER_LEN, decrypt_bytes,
    detect_file_encryption, detect_file_encryption_with_total_len, encrypt_bytes,
};
use crate::model::{AddressBook, SCHEMA_VERSION};

pub const CONTACTS_FILE_NAME: &str = "contacts.json";
pub const CONTACTS_BAK_NAME: &str = "contacts.json.bak";
pub const MAX_CONTACTS_FILE_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContactsFileKind {
    Missing,
    Plain,
    Encrypted,
    UnsupportedEncrypted,
}

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("ファイルの読み書きに失敗しました: {0}")]
    Io(#[from] std::io::Error),
    #[error("contacts.json の形式が破損しているため読み込めません: {0}")]
    CorruptedJson(String),
    #[error("未対応のデータ形式バージョン ({0}) です。新しい版の QuickCard をご使用ください。")]
    UnsupportedSchemaVersion(u32),
    #[error("このデータはパスワードで暗号化されています。パスワードの入力が必要です。")]
    EncryptedRequiresPassword,
    #[error("パスワードが正しくないか、暗号化データが破損・改ざんされています。")]
    DecryptionFailed,
    #[error("未対応または破損した暗号化データ形式です。新しい版の QuickCard をご使用ください。")]
    UnsupportedEncryptionFormat,
    #[error("暗号化処理に失敗しました: {0}")]
    Crypto(String),
    #[error("contacts.json のサイズが上限（{max_bytes} バイト）を超えているため読み込めません。")]
    FileTooLarge { max_bytes: u64 },
    #[error("バックアップファイルの作成に失敗しました: {0}")]
    BackupFailed(String),
    #[error("ファイルの原子的置換に失敗しました: {0}")]
    ReplaceFailed(String),
    #[error(
        "保存は完了しましたが、旧バックアップファイル（contacts.json.bak）の削除に失敗しました: {0}"
    )]
    BackupPurgeFailed(String),
}

pub fn strip_utf8_bom(s: &str) -> &str {
    s.strip_prefix('\u{FEFF}').unwrap_or(s)
}

/// `contacts.json` の存在有無および暗号化形式を軽量検査する。
pub fn inspect_contacts_file(path: &Path) -> Result<ContactsFileKind, StorageError> {
    let mut f = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(ContactsFileKind::Missing),
        Err(e) => return Err(e.into()),
    };
    let total_len_u64 = f.metadata()?.len();
    if total_len_u64 > MAX_CONTACTS_FILE_BYTES {
        return Err(StorageError::FileTooLarge {
            max_bytes: MAX_CONTACTS_FILE_BYTES,
        });
    }
    let total_len = total_len_u64 as usize;
    let mut prefix = [0u8; HEADER_LEN];
    let mut read_total = 0usize;
    while read_total < prefix.len() {
        let n = f.read(&mut prefix[read_total..])?;
        if n == 0 {
            break;
        }
        read_total += n;
    }
    match detect_file_encryption_with_total_len(&prefix[..read_total], total_len) {
        FileEncryptionKind::Plain => Ok(ContactsFileKind::Plain),
        FileEncryptionKind::EncryptedV1 => Ok(ContactsFileKind::Encrypted),
        FileEncryptionKind::UnsupportedEncrypted => Ok(ContactsFileKind::UnsupportedEncrypted),
    }
}

/// サイズ上限付きでファイルを一括読み込みする（上限超過時は `FileTooLarge` を返す）。
fn read_file_limited(path: &Path, max_bytes: u64) -> Result<Option<Vec<u8>>, StorageError> {
    let f = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let meta_len = f.metadata()?.len();
    if meta_len > max_bytes {
        return Err(StorageError::FileTooLarge { max_bytes });
    }
    let mut buf = Vec::with_capacity((meta_len as usize).min(max_bytes as usize));
    f.take(max_bytes.saturating_add(1)).read_to_end(&mut buf)?;
    if (buf.len() as u64) > max_bytes {
        return Err(StorageError::FileTooLarge { max_bytes });
    }
    Ok(Some(buf))
}

/// 平文の連絡先データ（`contacts.json`）を読み込む（後方互換ラッパー）。
pub fn load_contacts(path: &Path) -> Result<AddressBook, StorageError> {
    load_contacts_with_password(path, None).map(|(book, _)| book)
}

/// 連絡先データ（平文または暗号化 `contacts.json`）を読み込む。
/// - 戻り値の `bool` は暗号化ファイルだったかどうかを示す。
/// - 不在時は初期 `AddressBook`（`未分類` のみ）と `false` を返す。
/// - 構文破損・未対応バージョン・復号失敗・サイズ上限超過時は既存ファイルに一切触れずエラーを返す。
pub fn load_contacts_with_password(
    path: &Path,
    password: Option<&EncryptionPassword>,
) -> Result<(AddressBook, bool), StorageError> {
    let Some(raw_bytes) = read_file_limited(path, MAX_CONTACTS_FILE_BYTES)? else {
        return Ok((AddressBook::new_default(), false));
    };
    match detect_file_encryption(&raw_bytes) {
        FileEncryptionKind::Plain => {
            let raw_str = std::str::from_utf8(&raw_bytes)
                .map_err(|e| StorageError::CorruptedJson(e.to_string()))?;
            let book = parse_address_book_json(raw_str)?;
            Ok((book, false))
        }
        FileEncryptionKind::EncryptedV1 => {
            let Some(pw) = password else {
                return Err(StorageError::EncryptedRequiresPassword);
            };
            let plain_bytes = decrypt_bytes(&raw_bytes, pw).map_err(|e| match e {
                CryptoError::AuthenticationFailed => StorageError::DecryptionFailed,
                CryptoError::InvalidFormat | CryptoError::InvalidKdfParams => {
                    StorageError::UnsupportedEncryptionFormat
                }
                other => StorageError::Crypto(other.to_string()),
            })?;
            let plain_str = std::str::from_utf8(&plain_bytes)
                .map_err(|e| StorageError::CorruptedJson(e.to_string()))?;
            let book = parse_address_book_json(plain_str)?;
            Ok((book, true))
        }
        FileEncryptionKind::UnsupportedEncrypted => Err(StorageError::UnsupportedEncryptionFormat),
    }
}

fn parse_address_book_json(raw: &str) -> Result<AddressBook, StorageError> {
    let content = strip_utf8_bom(raw);
    let mut book: AddressBook =
        serde_json::from_str(content).map_err(|e| StorageError::CorruptedJson(e.to_string()))?;
    if book.schema_version == 0 || book.schema_version > SCHEMA_VERSION {
        return Err(StorageError::UnsupportedSchemaVersion(book.schema_version));
    }
    book.normalize_integrity();
    Ok(book)
}

/// 平文で `contacts.json` を原子的保存する（後方互換ラッパー）。
pub fn save_contacts(path: &Path, book: &AddressBook) -> Result<(), StorageError> {
    save_contacts_with_password(path, book, None, false)
}

/// 欠落ウィンドウゼロ方式で `contacts.json`（平文または暗号化）を原子的保存する。
/// - `password` が `Some` の場合は毎回新しいソルト・ノンスで暗号化して保存する。
/// - `purge_old_backup` が `true`（平文 → 暗号化への切替時、または暗号化パスワード変更時）の場合は、
///   既存ファイルを `.bak` へ退避せず、新ファイルへの原子的置換完了後に
///   既存の `contacts.json.bak` を削除して平文・旧鍵バックアップの残存を防ぐ。
///   本体の保存完了後に旧 `.bak` の削除のみ失敗した場合は `StorageError::BackupPurgeFailed` を返す。
pub fn save_contacts_with_password(
    path: &Path,
    book: &AddressBook,
    password: Option<&EncryptionPassword>,
    purge_old_backup: bool,
) -> Result<(), StorageError> {
    let mut normalized = book.clone();
    normalized.normalize_integrity();
    let json_bytes = Zeroizing::new(
        serde_json::to_vec_pretty(&normalized)
            .map_err(|e| StorageError::CorruptedJson(e.to_string()))?,
    );

    let encrypted_payload: Option<Vec<u8>> = match password {
        Some(pw) => {
            Some(encrypt_bytes(&json_bytes, pw).map_err(|e| StorageError::Crypto(e.to_string()))?)
        }
        None => None,
    };
    let payload: &[u8] = encrypted_payload.as_deref().unwrap_or(&json_bytes);

    let tmp_path = append_ext(path, ".tmp");
    let bak_path = append_ext(path, ".bak");
    let bak_tmp_path = append_ext(&bak_path, ".tmp");

    write_and_sync(&tmp_path, payload)?;

    if !purge_old_backup && path.exists() {
        let copy_res = (|| -> Result<(), std::io::Error> {
            fs::copy(path, &bak_tmp_path)?;
            let f = OpenOptions::new().write(true).open(&bak_tmp_path)?;
            f.sync_all()?;
            Ok(())
        })();
        if let Err(e) = copy_res {
            let _ = fs::remove_file(&bak_tmp_path);
            let _ = fs::remove_file(&tmp_path);
            return Err(StorageError::BackupFailed(e.to_string()));
        }
        if let Err(e) = atomic_replace_with_retry(&bak_tmp_path, &bak_path) {
            let _ = fs::remove_file(&bak_tmp_path);
            let _ = fs::remove_file(&tmp_path);
            return Err(StorageError::BackupFailed(e));
        }
    }

    if let Err(e) = atomic_replace_with_retry(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(StorageError::ReplaceFailed(e));
    }

    if purge_old_backup {
        remove_file_with_retry(&bak_path).map_err(StorageError::BackupPurgeFailed)?;
    }
    Ok(())
}

/// 一時ロック（共有違反・アクセス拒否）に備え 20ms×3 回リトライしてファイルを削除する。
fn remove_file_with_retry(path: &Path) -> Result<(), String> {
    let mut last_err = String::new();
    for attempt in 0..4 {
        match fs::remove_file(path) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => {
                last_err = e.to_string();
                if attempt < 3 {
                    thread::sleep(Duration::from_millis(20));
                }
            }
        }
    }
    Err(last_err)
}

pub(crate) fn write_and_sync(path: &Path, bytes: &[u8]) -> Result<(), std::io::Error> {
    let res = (|| -> Result<(), std::io::Error> {
        let mut f = File::create(path)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        Ok(())
    })();
    if res.is_err() {
        let _ = fs::remove_file(path);
    }
    res
}

pub(crate) fn append_ext(path: &Path, suffix: &str) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

/// 一時ファイルロック（共有違反・アクセス拒否）に対し 20ms×3 回リトライして原子的置換を行う。
pub(crate) fn atomic_replace_with_retry(src: &Path, dst: &Path) -> Result<(), String> {
    let mut last_err = String::new();
    for attempt in 0..4 {
        match replace_file_atomic(src, dst) {
            Ok(()) => return Ok(()),
            Err((code, msg)) => {
                last_err = msg;
                // ERROR_ACCESS_DENIED (5) / ERROR_SHARING_VIOLATION (32) / ERROR_LOCK_VIOLATION (33)
                let retryable = code == 32 || code == 33 || code == 5;
                if !retryable || attempt == 3 {
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }
        }
    }
    Err(last_err)
}

#[cfg(windows)]
fn replace_file_atomic(src: &Path, dst: &Path) -> Result<(), (u32, String)> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    };

    let src_w: Vec<u16> = src
        .as_os_str()
        .encode_wide()
        .chain(core::iter::once(0))
        .collect();
    let dst_w: Vec<u16> = dst
        .as_os_str()
        .encode_wide()
        .chain(core::iter::once(0))
        .collect();
    let ok = unsafe {
        MoveFileExW(
            src_w.as_ptr(),
            dst_w.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if ok != 0 {
        Ok(())
    } else {
        let code = unsafe { GetLastError() };
        Err((code, format!("MoveFileExW failed (OS error {code})")))
    }
}

#[cfg(not(windows))]
fn replace_file_atomic(src: &Path, dst: &Path) -> Result<(), (u32, String)> {
    fs::rename(src, dst).map_err(|e| (e.raw_os_error().unwrap_or(0) as u32, e.to_string()))
}

/// 指定ディレクトリに書き込み権限があるかを一時ファイル作成・削除で軽量検査する。
pub fn check_dir_writable(dir: &Path) -> bool {
    let probe_name = format!(".quickcard_write_probe_{}.tmp", uuid::Uuid::new_v4());
    let probe_path = dir.join(probe_name);
    let created = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe_path);
    match created {
        Ok(f) => {
            drop(f);
            let _ = fs::remove_file(&probe_path);
            true
        }
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Contact, UNCATEGORIZED_ID};

    fn make_temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "quickcard_storage_test_{}_{}",
            label,
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn test_load_missing_returns_default() {
        let dir = make_temp_dir("missing");
        let path = dir.join(CONTACTS_FILE_NAME);
        assert_eq!(
            inspect_contacts_file(&path).unwrap(),
            ContactsFileKind::Missing
        );
        let book = load_contacts(&path).expect("default book");
        assert_eq!(book.schema_version, SCHEMA_VERSION);
        assert_eq!(book.categories.len(), 1);
        assert_eq!(book.categories[0].id, UNCATEGORIZED_ID);
        assert!(book.contacts.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_save_creates_backup_and_preserves_data() {
        let dir = make_temp_dir("save_bak");
        let path = dir.join(CONTACTS_FILE_NAME);
        let bak_path = dir.join(CONTACTS_BAK_NAME);

        let mut book = AddressBook::new_default();
        book.contacts.push(Contact {
            id: "c1".into(),
            category_ids: vec![UNCATEGORIZED_ID.into()],
            last_name: "山田".into(),
            first_name: "太郎".into(),
            ..Default::default()
        });
        save_contacts(&path, &book).expect("first save");
        assert!(path.exists());
        assert!(!bak_path.exists());

        book.contacts.push(Contact {
            id: "c2".into(),
            category_ids: vec![UNCATEGORIZED_ID.into()],
            last_name: "鈴木".into(),
            ..Default::default()
        });
        save_contacts(&path, &book).expect("second save");
        assert!(bak_path.exists());

        let loaded = load_contacts(&path).expect("reload");
        assert_eq!(loaded.contacts.len(), 2);
        let bak_loaded = load_contacts(&bak_path).expect("reload bak");
        assert_eq!(bak_loaded.contacts.len(), 1);
        assert_eq!(bak_loaded.contacts[0].last_name, "山田");
        assert!(!append_ext(&path, ".tmp").exists());
        assert!(!append_ext(&bak_path, ".tmp").exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_load_bom_and_corruption_and_future_schema() {
        let dir = make_temp_dir("bom_err");
        let path = dir.join(CONTACTS_FILE_NAME);

        // BOM 付き正常 JSON
        let book = AddressBook::new_default();
        let json = format!("\u{FEFF}{}", serde_json::to_string(&book).unwrap());
        fs::write(&path, json).unwrap();
        assert_eq!(
            inspect_contacts_file(&path).unwrap(),
            ContactsFileKind::Plain
        );
        assert!(load_contacts(&path).is_ok());

        // 破損 JSON はエラーかつ元ファイル無改変
        fs::write(&path, "{broken json").unwrap();
        assert!(matches!(
            load_contacts(&path),
            Err(StorageError::CorruptedJson(_))
        ));
        assert_eq!(fs::read_to_string(&path).unwrap(), "{broken json");

        // 将来バージョン拒否
        let future = r#"{"schema_version": 99, "categories": [], "contacts": []}"#;
        fs::write(&path, future).unwrap();
        assert!(matches!(
            load_contacts(&path),
            Err(StorageError::UnsupportedSchemaVersion(99))
        ));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_encrypted_lifecycle_and_plaintext_backup_purge() {
        let dir = make_temp_dir("enc_lifecycle");
        let path = dir.join(CONTACTS_FILE_NAME);
        let bak_path = dir.join(CONTACTS_BAK_NAME);

        // 1. 平文保存を 2 回行い、平文バックアップを生成させる
        let mut book = AddressBook::new_default();
        book.contacts.push(Contact {
            id: "c1".into(),
            category_ids: vec![UNCATEGORIZED_ID.into()],
            last_name: "山田".into(),
            memo: "極秘メモ".into(),
            ..Default::default()
        });
        save_contacts(&path, &book).unwrap();
        book.contacts[0].first_name = "太郎".into();
        save_contacts(&path, &book).unwrap();
        assert!(bak_path.exists());
        assert_eq!(
            inspect_contacts_file(&bak_path).unwrap(),
            ContactsFileKind::Plain
        );

        // 2. 平文 → 暗号化へ切替（purge_plaintext_backup = true）すると旧平文 .bak が削除される
        let pw1 = EncryptionPassword::new("pass-one".to_string()).unwrap();
        save_contacts_with_password(&path, &book, Some(&pw1), true).expect("enable encryption");
        assert_eq!(
            inspect_contacts_file(&path).unwrap(),
            ContactsFileKind::Encrypted
        );
        assert!(!bak_path.exists());

        // パスワードなし読み込みはエラー、誤パスワードもエラー
        assert!(matches!(
            load_contacts(&path),
            Err(StorageError::EncryptedRequiresPassword)
        ));
        let wrong_pw = EncryptionPassword::new("wrong".to_string()).unwrap();
        assert!(matches!(
            load_contacts_with_password(&path, Some(&wrong_pw)),
            Err(StorageError::DecryptionFailed)
        ));

        // 正パスワードで復号成功
        let (loaded, was_enc) = load_contacts_with_password(&path, Some(&pw1)).expect("decrypt ok");
        assert!(was_enc);
        assert_eq!(loaded.contacts.len(), 1);
        assert_eq!(loaded.contacts[0].memo, "極秘メモ");

        // 3. 暗号化中の通常保存では暗号化された .bak が生成される
        book.contacts.push(Contact {
            id: "c2".into(),
            category_ids: vec![UNCATEGORIZED_ID.into()],
            last_name: "鈴木".into(),
            ..Default::default()
        });
        save_contacts_with_password(&path, &book, Some(&pw1), false).expect("encrypted update");
        assert!(bak_path.exists());
        assert_eq!(
            inspect_contacts_file(&bak_path).unwrap(),
            ContactsFileKind::Encrypted
        );

        // 4. 暗号化解除（平文保存へ戻す）
        save_contacts_with_password(&path, &book, None, false).expect("disable encryption");
        assert_eq!(
            inspect_contacts_file(&path).unwrap(),
            ContactsFileKind::Plain
        );
        let (plain_loaded, was_enc2) =
            load_contacts_with_password(&path, None).expect("plain reload");
        assert!(!was_enc2);
        assert_eq!(plain_loaded.contacts.len(), 2);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_check_dir_writable() {
        let dir = make_temp_dir("writable");
        assert!(check_dir_writable(&dir));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_write_and_sync_error_leaves_no_orphan_file() {
        let dir = make_temp_dir("write_err");
        let bad_path = dir.join("no_such_subdir").join("contacts.json.tmp");
        assert!(write_and_sync(&bad_path, b"test").is_err());
        assert!(!bad_path.exists());

        let target_is_dir = dir.join("contacts_dir_conflict");
        fs::create_dir(&target_is_dir).unwrap();
        let book = AddressBook::new_default();
        assert!(save_contacts(&target_is_dir, &book).is_err());
        assert!(!append_ext(&target_is_dir, ".tmp").exists());
        assert!(!append_ext(&append_ext(&target_is_dir, ".bak"), ".tmp").exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_load_v1_single_category_migrates_to_v2() {
        let dir = make_temp_dir("v1_migrate");
        let path = dir.join(CONTACTS_FILE_NAME);
        let v1_json = r#"{
            "schema_version": 1,
            "categories": [
                {"id": "uncategorized", "name": "未分類", "order": 0},
                {"id": "work", "name": "仕事", "order": 1}
            ],
            "contacts": [
                {"id": "c1", "category_id": "work", "last_name": "山田"}
            ]
        }"#;
        fs::write(&path, v1_json).unwrap();
        let loaded = load_contacts(&path).expect("v1 should load");
        assert_eq!(loaded.schema_version, SCHEMA_VERSION);
        assert_eq!(loaded.contacts[0].category_ids, vec!["work"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_password_change_purges_old_encrypted_backup() {
        let dir = make_temp_dir("pw_change_purge");
        let path = dir.join(CONTACTS_FILE_NAME);
        let bak_path = dir.join(CONTACTS_BAK_NAME);

        let mut book = AddressBook::new_default();
        book.contacts.push(Contact {
            id: "c1".into(),
            category_ids: vec![UNCATEGORIZED_ID.into()],
            last_name: "山田".into(),
            ..Default::default()
        });
        let pw1 = EncryptionPassword::new("old-password".to_string()).unwrap();
        let pw2 = EncryptionPassword::new("new-password".to_string()).unwrap();

        // 旧パスワードで 2 回保存し、旧パスワード暗号化の .bak を生成させる
        save_contacts_with_password(&path, &book, Some(&pw1), true).unwrap();
        book.contacts[0].first_name = "太郎".into();
        save_contacts_with_password(&path, &book, Some(&pw1), false).unwrap();
        assert!(bak_path.exists());

        // パスワード変更（purge_old_backup = true）で旧 .bak が削除される
        save_contacts_with_password(&path, &book, Some(&pw2), true).expect("change password");
        assert!(!bak_path.exists());

        // 本体は新パスワードでのみ復号可能
        assert!(matches!(
            load_contacts_with_password(&path, Some(&pw1)),
            Err(StorageError::DecryptionFailed)
        ));
        let (loaded, was_enc) = load_contacts_with_password(&path, Some(&pw2)).unwrap();
        assert!(was_enc);
        assert_eq!(loaded.contacts[0].first_name, "太郎");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_backup_purge_failure_returns_error_after_saving_main() {
        let dir = make_temp_dir("bak_purge_fail");
        let path = dir.join(CONTACTS_FILE_NAME);
        let bak_path = dir.join(CONTACTS_BAK_NAME);

        let book = AddressBook::new_default();
        let pw = EncryptionPassword::new("secure-pass".to_string()).unwrap();

        // .bak と同名のディレクトリを配置して remove_file を確実に失敗させる
        fs::create_dir(&bak_path).unwrap();

        let res = save_contacts_with_password(&path, &book, Some(&pw), true);
        assert!(matches!(res, Err(StorageError::BackupPurgeFailed(_))));

        // 本体ファイルは新パスワードで正常保存されていること
        let (loaded, was_enc) = load_contacts_with_password(&path, Some(&pw)).unwrap();
        assert!(was_enc);
        assert_eq!(loaded.schema_version, SCHEMA_VERSION);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_contacts_file_size_limit_boundary() {
        let dir = make_temp_dir("size_limit");
        let path = dir.join(CONTACTS_FILE_NAME);

        // read_file_limited の厳密な境界値テスト（上限ちょうどは成功、上限+1は失敗）
        fs::write(&path, b"1234567890").unwrap();
        assert_eq!(read_file_limited(&path, 10).unwrap().unwrap().len(), 10);
        assert!(matches!(
            read_file_limited(&path, 9),
            Err(StorageError::FileTooLarge { max_bytes: 9 })
        ));

        // 64 MiB + 1 バイトの巨大ファイルは inspect / load ともに FileTooLarge で拒否
        {
            let f = File::create(&path).unwrap();
            f.set_len(MAX_CONTACTS_FILE_BYTES + 1).unwrap();
        }
        assert!(matches!(
            inspect_contacts_file(&path),
            Err(StorageError::FileTooLarge {
                max_bytes: MAX_CONTACTS_FILE_BYTES
            })
        ));
        assert!(matches!(
            load_contacts_with_password(&path, None),
            Err(StorageError::FileTooLarge {
                max_bytes: MAX_CONTACTS_FILE_BYTES
            })
        ));

        let _ = fs::remove_dir_all(&dir);
    }
}
