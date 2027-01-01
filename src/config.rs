//! アプリ設定（`config.json`）の読み書き・既定値フォールバック・DIP/座標クランプ。

use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::model::{MailingListFormat, QrEccLevel, SortKey, SortOrder};
use crate::storage::{append_ext, atomic_replace_with_retry, strip_utf8_bom, write_and_sync};

pub const CONFIG_FILE_NAME: &str = "config.json";
pub const CONFIG_SCHEMA_VERSION: u32 = 1;
pub const MAX_CONFIG_FILE_BYTES: u64 = 1024 * 1024;
pub const COLUMN_COUNT: usize = 7;
pub const DEFAULT_COLUMN_WIDTHS_DIP: [i32; COLUMN_COUNT] = [138, 118, 180, 114, 80, 192, 90];
pub const MIN_WINDOW_WIDTH_DIP: i32 = 640;
pub const MIN_WINDOW_HEIGHT_DIP: i32 = 420;
pub const MIN_COLUMN_WIDTH_DIP: i32 = 40;
pub const MAX_COLUMN_WIDTH_DIP: i32 = 800;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub schema_version: u32,
    pub window: WindowConfig,
    pub view: ViewConfig,
    pub mailing_list: MailingListConfig,
    pub qr_code: QrCodeConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            schema_version: CONFIG_SCHEMA_VERSION,
            window: WindowConfig::default(),
            view: ViewConfig::default(),
            mailing_list: MailingListConfig::default(),
            qr_code: QrCodeConfig::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowConfig {
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub width_dip: i32,
    pub height_dip: i32,
    pub maximized: bool,
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self {
            x: None,
            y: None,
            width_dip: 960,
            height_dip: 640,
            maximized: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewConfig {
    pub last_category_id: String,
    pub sort_key: SortKey,
    pub sort_order: SortOrder,
    pub column_widths_dip: Vec<i32>,
}

impl Default for ViewConfig {
    fn default() -> Self {
        Self {
            last_category_id: "all".to_string(),
            sort_key: SortKey::Kana,
            sort_order: SortOrder::Asc,
            column_widths_dip: DEFAULT_COLUMN_WIDTHS_DIP.to_vec(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MailingListConfig {
    pub format: MailingListFormat,
    pub utf8_bom: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct QrCodeConfig {
    pub include_address: bool,
    pub error_correction: QrEccLevel,
}

impl Default for QrCodeConfig {
    fn default() -> Self {
        Self {
            include_address: true,
            error_correction: QrEccLevel::M,
        }
    }
}

impl AppConfig {
    pub fn sanitize(&mut self) {
        self.schema_version = CONFIG_SCHEMA_VERSION;
        self.window.width_dip = self.window.width_dip.clamp(MIN_WINDOW_WIDTH_DIP, 4096);
        self.window.height_dip = self.window.height_dip.clamp(MIN_WINDOW_HEIGHT_DIP, 3072);
        if self.view.column_widths_dip.len() != COLUMN_COUNT {
            self.view.column_widths_dip = DEFAULT_COLUMN_WIDTHS_DIP.to_vec();
        } else {
            for w in &mut self.view.column_widths_dip {
                *w = (*w).clamp(MIN_COLUMN_WIDTH_DIP, MAX_COLUMN_WIDTH_DIP);
            }
        }
        if self.view.last_category_id.is_empty() {
            self.view.last_category_id = "all".to_string();
        }
    }
}

/// `config.json` を読み込む。不在・破損・サイズ上限超過時は安全に既定値へフォールバックする。
pub fn load_config(path: &Path) -> AppConfig {
    let Ok(f) = File::open(path) else {
        return AppConfig::default();
    };
    let Ok(meta) = f.metadata() else {
        return AppConfig::default();
    };
    if meta.len() > MAX_CONFIG_FILE_BYTES {
        return AppConfig::default();
    }
    let mut raw_bytes =
        Vec::with_capacity((meta.len() as usize).min(MAX_CONFIG_FILE_BYTES as usize));
    if f.take(MAX_CONFIG_FILE_BYTES.saturating_add(1))
        .read_to_end(&mut raw_bytes)
        .is_err()
        || (raw_bytes.len() as u64) > MAX_CONFIG_FILE_BYTES
    {
        return AppConfig::default();
    }
    let Ok(raw) = std::str::from_utf8(&raw_bytes) else {
        return AppConfig::default();
    };
    let content = strip_utf8_bom(raw);
    let mut cfg: AppConfig = serde_json::from_str(content).unwrap_or_default();
    cfg.sanitize();
    cfg
}

/// `config.json` を一時ファイル経由の原子的置換で保存する。
pub fn save_config(path: &Path, cfg: &AppConfig) -> Result<(), String> {
    let mut sanitized = cfg.clone();
    sanitized.sanitize();
    let json = serde_json::to_string_pretty(&sanitized).map_err(|e| e.to_string())?;
    let tmp = append_ext(path, ".tmp");
    write_and_sync(&tmp, json.as_bytes()).map_err(|e| e.to_string())?;
    if let Err(e) = atomic_replace_with_retry(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

/// ウィンドウ矩形をモニターワークエリア（負座標サブモニター対応）内へクランプする。
pub fn clamp_rect_to_work_area(
    rect: (i32, i32, i32, i32),
    work_area: (i32, i32, i32, i32),
) -> (i32, i32, i32, i32) {
    let (x, y, w, h) = rect;
    let (work_left, work_top, work_right, work_bottom) = work_area;
    let avail_w = (work_right - work_left).max(0);
    let avail_h = (work_bottom - work_top).max(0);
    let max_w = avail_w.max(320);
    let max_h = avail_h.max(240);
    let clamped_w = w.clamp(320.min(max_w), max_w);
    let clamped_h = h.clamp(240.min(max_h), max_h);
    let max_x = (work_right - clamped_w).max(work_left);
    let max_y = (work_bottom - clamped_h).max(work_top);
    let clamped_x = x.clamp(work_left, max_x);
    let clamped_y = y.clamp(work_top, max_y);
    (clamped_x, clamped_y, clamped_w, clamped_h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_config_roundtrip_and_fallback() {
        let dir = std::env::temp_dir().join(format!("quickcard_cfg_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(CONFIG_FILE_NAME);

        // 不在時は既定値
        let def = load_config(&path);
        assert_eq!(def.window.width_dip, 960);
        assert_eq!(def.view.column_widths_dip.len(), COLUMN_COUNT);
        assert!(def.qr_code.include_address);
        assert_eq!(def.qr_code.error_correction, QrEccLevel::M);

        // 破損時は既定値
        fs::write(&path, "{not json").unwrap();
        assert_eq!(load_config(&path), AppConfig::default());

        // 異常要素数・極端幅のクランプ
        fs::write(
            &path,
            r#"{"window":{"width_dip":100,"height_dip":100},"view":{"column_widths_dip":[10,20]}}"#,
        )
        .unwrap();
        let clamped = load_config(&path);
        assert_eq!(clamped.window.width_dip, MIN_WINDOW_WIDTH_DIP);
        assert_eq!(clamped.window.height_dip, MIN_WINDOW_HEIGHT_DIP);
        assert_eq!(
            clamped.view.column_widths_dip,
            DEFAULT_COLUMN_WIDTHS_DIP.to_vec()
        );

        // 保存・読込往復
        let mut custom = AppConfig::default();
        custom.qr_code.include_address = false;
        custom.qr_code.error_correction = QrEccLevel::L;
        custom.mailing_list.utf8_bom = true;
        save_config(&path, &custom).expect("save");
        let reloaded = load_config(&path);
        assert_eq!(reloaded, custom);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_clamp_rect_negative_monitor() {
        // 左側サブモニター（x: -1920..0, y: 0..1040）
        let (x, y, w, h) = clamp_rect_to_work_area((-2500, -100, 960, 640), (-1920, 0, 0, 1040));
        assert_eq!((x, y, w, h), (-1920, 0, 960, 640));

        // 右端超過
        let (x2, y2, w2, h2) = clamp_rect_to_work_area((-200, 800, 960, 640), (-1920, 0, 0, 1040));
        assert_eq!((x2, y2, w2, h2), (-960, 400, 960, 640));

        // 極小・異常ワークエリアでもパニックせず work_left/work_top 基準に収める
        let (x3, y3, w3, h3) = clamp_rect_to_work_area((500, 500, 960, 640), (10, 20, 110, 120));
        assert_eq!((x3, y3, w3, h3), (10, 20, 320, 240));
    }

    #[test]
    fn test_config_file_size_limit_boundary() {
        let dir = std::env::temp_dir().join(format!("quickcard_cfg_sz_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(CONFIG_FILE_NAME);

        // ちょうど MAX_CONFIG_FILE_BYTES（1 MiB）の有効 JSON は読み込める
        let base = r#"{"window":{"width_dip":1100,"height_dip":700}}"#;
        let pad_len = (MAX_CONFIG_FILE_BYTES as usize) - base.len();
        let mut exact = String::with_capacity(MAX_CONFIG_FILE_BYTES as usize);
        exact.push_str(base);
        exact.extend(std::iter::repeat_n(' ', pad_len));
        assert_eq!(exact.len() as u64, MAX_CONFIG_FILE_BYTES);
        fs::write(&path, &exact).unwrap();
        let loaded_exact = load_config(&path);
        assert_eq!(loaded_exact.window.width_dip, 1100);
        assert_eq!(loaded_exact.window.height_dip, 700);

        // MAX_CONFIG_FILE_BYTES + 1 バイトは既定値へフォールバックする
        exact.push(' ');
        assert_eq!(exact.len() as u64, MAX_CONFIG_FILE_BYTES + 1);
        fs::write(&path, &exact).unwrap();
        assert_eq!(load_config(&path), AppConfig::default());

        let _ = fs::remove_dir_all(&dir);
    }
}
