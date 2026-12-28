//! 二次元コード（QR コード）生成モジュール（vCard 3.0 UTF-8・SORT-STRING 省略最適化）。

use qrcodegen::{QrCode, QrCodeEcc};
use thiserror::Error;

use crate::export::vcard::{VCardOptions, format_contact_vcard};
use crate::model::{Contact, QrEccLevel};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QrMatrix {
    pub size: usize,
    pub version: i32,
    pub modules: Vec<bool>,
    pub payload_bytes: usize,
}

impl QrMatrix {
    pub fn is_dark(&self, x: usize, y: usize) -> bool {
        if x < self.size && y < self.size {
            self.modules[y * self.size + x]
        } else {
            false
        }
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum QrError {
    #[error("データ量（{payload_bytes} バイト）が二次元コードの最大容量を超えています。")]
    DataTooLong { payload_bytes: usize },
}

/// 仕様 §6.3 に準拠した容量超過時の出し分け案内文言。
pub fn qr_overflow_guidance(
    include_address: bool,
    has_any_address: bool,
    ecc: QrEccLevel,
) -> &'static str {
    if include_address && has_any_address {
        "データ量が上限を超えています。「住所を含めない」を有効にしてお試しください。"
    } else if ecc == QrEccLevel::M {
        "データ量が上限を超えています。誤り訂正レベルを L に変更してお試しください。"
    } else {
        "入力文字数が二次元コードの最大容量を超えています。項目内容を短くしてください。"
    }
}

/// 連絡先 1 件から QR コード用 vCard 3.0 ペイロード（`SORT-STRING` 省略）を生成する。
pub fn build_qr_vcard_payload(contact: &Contact, include_address: bool) -> String {
    format_contact_vcard(
        contact,
        VCardOptions {
            include_address,
            include_sort_string: false,
        },
    )
}

/// 連絡先 1 件を QR モジュール行列へ符号化する。
pub fn encode_contact_qr(
    contact: &Contact,
    include_address: bool,
    ecc: QrEccLevel,
) -> Result<QrMatrix, QrError> {
    let payload = build_qr_vcard_payload(contact, include_address);
    let payload_bytes = payload.len();
    let qr_ecc = match ecc {
        QrEccLevel::M => QrCodeEcc::Medium,
        QrEccLevel::L => QrCodeEcc::Low,
    };
    let qr = QrCode::encode_binary(payload.as_bytes(), qr_ecc)
        .map_err(|_| QrError::DataTooLong { payload_bytes })?;
    let size = qr.size() as usize;
    let version = qr.version().value() as i32;
    let mut modules = Vec::with_capacity(size * size);
    for y in 0..size {
        for x in 0..size {
            modules.push(qr.get_module(x as i32, y as i32));
        }
    }
    Ok(QrMatrix {
        size,
        version,
        modules,
        payload_bytes,
    })
}

/// QR ダイアログ下部の読み取り専用複数行欄に表示する要約テキストを生成する。
pub fn format_qr_info_text(
    contact: &Contact,
    include_address: bool,
    ecc: QrEccLevel,
    result: &Result<QrMatrix, QrError>,
) -> String {
    let mut included = vec!["名前"];
    if !contact.last_name_kana.trim().is_empty() || !contact.first_name_kana.trim().is_empty() {
        included.push("フリガナ");
    }
    if !contact.email.trim().is_empty() {
        included.push("メールアドレス");
    }
    if !contact.phone.trim().is_empty() {
        included.push("電話番号");
    }
    if include_address && contact.has_any_address() {
        included.push("住所");
    }
    let ecc_label = match ecc {
        QrEccLevel::M => "M（15%）",
        QrEccLevel::L => "L（7%）",
    };

    let mut lines = vec![
        format!("対象連絡先: {}", contact.display_name()),
        format!("含まれる項目: {}", included.join("、")),
        format!("誤り訂正レベル: {ecc_label}"),
    ];
    match result {
        Ok(mat) => {
            lines.push(format!(
                "データ量: {} バイト（QR バージョン {}・{}×{} モジュール）",
                mat.payload_bytes, mat.version, mat.size, mat.size
            ));
        }
        Err(QrError::DataTooLong { payload_bytes }) => {
            lines.push(format!("データ量: {payload_bytes} バイト（上限超過）"));
            lines.push(
                qr_overflow_guidance(include_address, contact.has_any_address(), ecc).to_string(),
            );
        }
    }
    lines.join("\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_encode_contact_qr_and_omits_sort_string() {
        let c = Contact {
            last_name: "山田".into(),
            first_name: "太郎".into(),
            last_name_kana: "ヤマダ".into(),
            first_name_kana: "タロウ".into(),
            email: "yamada@example.com".into(),
            phone: "090-1234-5678".into(),
            postal_code: "750-0001".into(),
            prefecture: "山口県".into(),
            city: "下関市".into(),
            street: "○○1-2".into(),
            ..Default::default()
        };
        let payload = build_qr_vcard_payload(&c, true);
        assert!(!payload.contains("SORT-STRING:"));
        assert!(payload.contains("ADR;"));

        let mat_with_addr = encode_contact_qr(&c, true, QrEccLevel::M).expect("qr with addr");
        let mat_no_addr = encode_contact_qr(&c, false, QrEccLevel::M).expect("qr without addr");
        assert!(mat_no_addr.payload_bytes < mat_with_addr.payload_bytes);
        assert!(mat_with_addr.size >= 21);
        assert_eq!(
            mat_with_addr.modules.len(),
            mat_with_addr.size * mat_with_addr.size
        );
    }

    #[test]
    fn test_overflow_guidance_variants() {
        assert!(qr_overflow_guidance(true, true, QrEccLevel::M).contains("住所を含めない"));
        // 住所未入力の連絡先では include_address == true でも「住所を含めない」を案内しない
        assert!(qr_overflow_guidance(true, false, QrEccLevel::M).contains("L に変更"));
        assert!(qr_overflow_guidance(true, false, QrEccLevel::L).contains("短くして"));
        assert!(qr_overflow_guidance(false, true, QrEccLevel::M).contains("L に変更"));
        assert!(qr_overflow_guidance(false, true, QrEccLevel::L).contains("短くして"));
    }

    #[test]
    fn test_overflow_error_on_huge_contact() {
        let c = Contact {
            last_name: "あ".repeat(1500),
            ..Default::default()
        };
        let res = encode_contact_qr(&c, false, QrEccLevel::L);
        assert!(matches!(res, Err(QrError::DataTooLong { .. })));
    }
}
