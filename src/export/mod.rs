//! 外部形式エクスポート（vCard 3.0・メーリングリスト・全件カンマ区切り）と共通ファイル書き出し。

pub mod csv;
pub mod mailing_list;
pub mod vcard;

use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

use crate::model::new_uuid_v4;
use crate::storage::{append_ext, atomic_replace_with_retry};

/// UTF-8 テキスト（任意 BOM 付き）を一時ファイルへ書き出し・同期したうえで、
/// 保存先へ原子的に置換する（書き込み途中の失敗で既存ファイルを破損させない）。
pub(crate) fn write_utf8_file_synced(
    path: &Path,
    text: &str,
    with_bom: bool,
) -> Result<(), std::io::Error> {
    let tmp_path = append_ext(path, &format!(".{}.tmp", new_uuid_v4()));
    let write_res = (|| -> Result<(), std::io::Error> {
        let mut f = File::create(&tmp_path)?;
        if with_bom {
            f.write_all(&[0xEF, 0xBB, 0xBF])?;
        }
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(e);
    }
    if let Err(e) = atomic_replace_with_retry(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(std::io::Error::other(e));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_write_utf8_file_synced_atomic_overwrite_and_error_cleanup() {
        let dir = std::env::temp_dir().join(format!("qc_export_atomic_{}", new_uuid_v4()));
        fs::create_dir_all(&dir).unwrap();

        // 既存ファイルの上書き成功後に一時ファイルが残らないこと
        let path = dir.join("out.txt");
        write_utf8_file_synced(&path, "first\r\n", false).unwrap();
        write_utf8_file_synced(&path, "second\r\n", true).unwrap();
        let bytes = fs::read(&path).unwrap();
        assert_eq!(bytes, b"\xEF\xBB\xBFsecond\r\n");
        let entries: Vec<_> = fs::read_dir(&dir).unwrap().map(|e| e.unwrap()).collect();
        assert_eq!(entries.len(), 1);

        // 置換先がディレクトリで失敗した場合、一時ファイルが削除されること
        let dir_target = dir.join("cannot_replace_dir");
        fs::create_dir(&dir_target).unwrap();
        assert!(write_utf8_file_synced(&dir_target, "data", false).is_err());
        let leftovers: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }
}
