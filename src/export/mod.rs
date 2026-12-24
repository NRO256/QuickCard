//! 外部形式エクスポート（vCard 3.0・メーリングリスト・全件カンマ区切り）と共通ファイル書き出し。

pub mod csv;
pub mod mailing_list;
pub mod vcard;

use std::fs::File;
use std::io::Write;
use std::path::Path;

/// UTF-8 テキスト（任意 BOM 付き）をファイルへ書き出し、ディスクへフラッシュする。
pub(crate) fn write_utf8_file_synced(
    path: &Path,
    text: &str,
    with_bom: bool,
) -> Result<(), std::io::Error> {
    let mut f = File::create(path)?;
    if with_bom {
        f.write_all(&[0xEF, 0xBB, 0xBF])?;
    }
    f.write_all(text.as_bytes())?;
    f.sync_all()?;
    Ok(())
}
