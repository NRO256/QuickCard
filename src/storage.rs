//! 住所録 JSON の読み込み・破損防御・欠落ウィンドウゼロ原子的保存・バックアップ管理。

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use thiserror::Error;

use crate::model::{AddressBook, SCHEMA_VERSION};

pub const CONTACTS_FILE_NAME: &str = "contacts.json";
pub const CONTACTS_BAK_NAME: &str = "contacts.json.bak";

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("ファイルの読み書きに失敗しました: {0}")]
    Io(#[from] std::io::Error),
    #[error("contacts.json の形式が破損しているため読み込めません: {0}")]
    CorruptedJson(String),
    #[error("未対応のデータ形式バージョン ({0}) です。新しい版の QuickCard をご使用ください。")]
    UnsupportedSchemaVersion(u32),
    #[error("バックアップファイルの作成に失敗しました: {0}")]
    BackupFailed(String),
    #[error("ファイルの原子的置換に失敗しました: {0}")]
    ReplaceFailed(String),
}

pub fn strip_utf8_bom(s: &str) -> &str {
    s.strip_prefix('\u{FEFF}').unwrap_or(s)
}

/// 連絡先データ（`contacts.json`）を読み込む。
/// - 不在時は初期 `AddressBook`（`未分類` のみ）を返す。
/// - 構文破損・未対応 `schema_version` 時は既存ファイルに一切触れずエラーを返す。
pub fn load_contacts(path: &Path) -> Result<AddressBook, StorageError> {
    if !path.exists() {
        return Ok(AddressBook::new_default());
    }
    let raw = fs::read_to_string(path)?;
    let content = strip_utf8_bom(&raw);
    let mut book: AddressBook =
        serde_json::from_str(content).map_err(|e| StorageError::CorruptedJson(e.to_string()))?;
    if book.schema_version == 0 || book.schema_version > SCHEMA_VERSION {
        return Err(StorageError::UnsupportedSchemaVersion(book.schema_version));
    }
    book.normalize_integrity();
    Ok(book)
}

/// 欠落ウィンドウゼロ方式で `contacts.json` を原子的保存する。
/// 1. 新データを `contacts.json.tmp` へ書き出し＋`sync_all`
/// 2. 既存 `contacts.json` 存在時は、移動せず `contacts.json.bak.tmp` へコピー＋`sync_all` → 原子的置換
/// 3. `contacts.json.tmp` を `contacts.json` へ原子的置換（20ms×3 回リトライ）
pub fn save_contacts(path: &Path, book: &AddressBook) -> Result<(), StorageError> {
    let mut normalized = book.clone();
    normalized.normalize_integrity();
    let json = serde_json::to_string_pretty(&normalized)
        .map_err(|e| StorageError::CorruptedJson(e.to_string()))?;

    let tmp_path = append_ext(path, ".tmp");
    let bak_path = append_ext(path, ".bak");
    let bak_tmp_path = append_ext(&bak_path, ".tmp");

    write_and_sync(&tmp_path, json.as_bytes())?;

    if path.exists() {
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
    Ok(())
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
            category_id: UNCATEGORIZED_ID.into(),
            last_name: "山田".into(),
            first_name: "太郎".into(),
            ..Default::default()
        });
        save_contacts(&path, &book).expect("first save");
        assert!(path.exists());
        assert!(!bak_path.exists());

        book.contacts.push(Contact {
            id: "c2".into(),
            category_id: UNCATEGORIZED_ID.into(),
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
    fn test_check_dir_writable() {
        let dir = make_temp_dir("writable");
        assert!(check_dir_writable(&dir));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_write_and_sync_error_leaves_no_orphan_file() {
        let dir = make_temp_dir("write_err");
        // 存在しない親ディレクトリ配下への書き込み失敗時
        let bad_path = dir.join("no_such_subdir").join("contacts.json.tmp");
        assert!(write_and_sync(&bad_path, b"test").is_err());
        assert!(!bad_path.exists());

        // 置換先がディレクトリのため保存が失敗しても .tmp が残存しないこと
        let target_is_dir = dir.join("contacts_dir_conflict");
        fs::create_dir(&target_is_dir).unwrap();
        let book = AddressBook::new_default();
        assert!(save_contacts(&target_is_dir, &book).is_err());
        assert!(!append_ext(&target_is_dir, ".tmp").exists());
        assert!(!append_ext(&append_ext(&target_is_dir, ".bak"), ".tmp").exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
