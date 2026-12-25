//! 住所録データのパスワード暗号化・復号（Argon2id + XChaCha20-Poly1305 + AAD + zeroize）。

use core::fmt;

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::rand_core::RngCore;
use chacha20poly1305::aead::{Aead, KeyInit, OsRng, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use thiserror::Error;
use zeroize::Zeroizing;

/// 暗号化ファイルの共通マジックプレフィックス（将来バージョン判別用）。
pub const ENCRYPTED_MAGIC_PREFIX: &[u8; 6] = b"QCRDEN";
/// v1 暗号化ファイルの 8 バイトマジックヘッダ。
pub const ENCRYPTED_MAGIC_V1: &[u8; 8] = b"QCRDEN01";
pub const FORMAT_VERSION_V1: u8 = 1;
pub const KDF_ARGON2ID: u8 = 1;

/// 既定の Argon2id パラメータ（OWASP 推奨基準相当: 64 MiB / 3 反復 / 1 並列）。
pub const DEFAULT_ARGON2_M_COST_KIB: u32 = 65_536;
pub const DEFAULT_ARGON2_T_COST: u32 = 3;
pub const DEFAULT_ARGON2_P_COST: u32 = 1;

/// 悪意ある改ざんヘッダによるメモリ枯渇・CPU 枯渇を防ぐための許容上限。
pub const MAX_ALLOWED_ARGON2_M_COST_KIB: u32 = 524_288;
pub const MAX_ALLOWED_ARGON2_T_COST: u32 = 20;
pub const MAX_ALLOWED_ARGON2_P_COST: u32 = 16;

pub const SALT_LEN: usize = 16;
pub const NONCE_LEN: usize = 24;
pub const KEY_LEN: usize = 32;
pub const TAG_LEN: usize = 16;
/// 固定バイナリヘッダ長（Magic 8 + Ver 1 + KDF 1 + m/t/p 12 + Salt 16 + Nonce 24 = 62 B）。
pub const HEADER_LEN: usize = 8 + 1 + 1 + 4 + 4 + 4 + SALT_LEN + NONCE_LEN;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileEncryptionKind {
    Plain,
    EncryptedV1,
    UnsupportedEncrypted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Argon2Params {
    pub m_cost_kib: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

impl Default for Argon2Params {
    fn default() -> Self {
        Self {
            m_cost_kib: DEFAULT_ARGON2_M_COST_KIB,
            t_cost: DEFAULT_ARGON2_T_COST,
            p_cost: DEFAULT_ARGON2_P_COST,
        }
    }
}

#[derive(Debug, Error)]
pub enum CryptoError {
    #[error("パスワードが空です。1 文字以上のパスワードを入力してください。")]
    EmptyPassword,
    #[error("OS の乱数生成に失敗しました: {0}")]
    RandomFailed(String),
    #[error("鍵導出パラメータが不正または許容上限を超えています。")]
    InvalidKdfParams,
    #[error("暗号鍵の導出に失敗しました: {0}")]
    KeyDerivationFailed(String),
    #[error("暗号化処理に失敗しました。")]
    EncryptionFailed,
    #[error("暗号化データの形式が破損しているか、未対応のバージョンです。")]
    InvalidFormat,
    #[error("パスワードが正しくないか、データが改ざん・破損しています。")]
    AuthenticationFailed,
}

/// メモリ自動ゼロ消去（`Zeroizing`）付きのパスワード保持型。
/// `Debug` 出力では中身をマスクしてログ漏洩を防ぐ。
#[derive(Clone)]
pub struct EncryptionPassword {
    secret: Zeroizing<String>,
}

impl fmt::Debug for EncryptionPassword {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("EncryptionPassword([REDACTED])")
    }
}

impl EncryptionPassword {
    /// 空文字または空白のみのパスワードを拒否して保持型を構築する。
    pub fn new(raw: String) -> Result<Self, CryptoError> {
        Self::from_zeroizing(Zeroizing::new(raw))
    }

    /// 既に `Zeroizing<String>` で保護された文字列をコピーせずムーブして構築する。
    pub fn from_zeroizing(secret: Zeroizing<String>) -> Result<Self, CryptoError> {
        if secret.trim().is_empty() {
            return Err(CryptoError::EmptyPassword);
        }
        Ok(Self { secret })
    }

    pub fn as_bytes(&self) -> &[u8] {
        self.secret.as_bytes()
    }

    /// 定数時間に近いバイト列比較で候補文字列と一致するか判定する。
    pub fn matches_str(&self, candidate: &str) -> bool {
        constant_time_eq(self.secret.as_bytes(), candidate.as_bytes())
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    let mut diff: u8 = if a.len() == b.len() { 0 } else { 1 };
    let max_len = a.len().max(b.len());
    for i in 0..max_len {
        let ba = a.get(i).copied().unwrap_or(0);
        let bb = b.get(i).copied().unwrap_or(0);
        diff |= ba ^ bb;
    }
    diff == 0
}

/// ファイル先頭バイトと全体長から平文／暗号化 v1／未対応暗号化を判別する。
pub fn detect_file_encryption(bytes: &[u8]) -> FileEncryptionKind {
    detect_file_encryption_with_total_len(bytes, bytes.len())
}

/// 先頭スライスとファイル全体長から形式を判別する。
pub fn detect_file_encryption_with_total_len(
    prefix: &[u8],
    total_len: usize,
) -> FileEncryptionKind {
    if !prefix.starts_with(ENCRYPTED_MAGIC_PREFIX) {
        return FileEncryptionKind::Plain;
    }
    if prefix.len() >= 10
        && prefix.starts_with(ENCRYPTED_MAGIC_V1)
        && prefix[8] == FORMAT_VERSION_V1
        && prefix[9] == KDF_ARGON2ID
        && total_len >= HEADER_LEN + TAG_LEN
    {
        FileEncryptionKind::EncryptedV1
    } else {
        FileEncryptionKind::UnsupportedEncrypted
    }
}

fn derive_key(
    password: &EncryptionPassword,
    salt: &[u8; SALT_LEN],
    params: Argon2Params,
) -> Result<Zeroizing<[u8; KEY_LEN]>, CryptoError> {
    if params.m_cost_kib == 0
        || params.m_cost_kib > MAX_ALLOWED_ARGON2_M_COST_KIB
        || params.t_cost == 0
        || params.t_cost > MAX_ALLOWED_ARGON2_T_COST
        || params.p_cost == 0
        || params.p_cost > MAX_ALLOWED_ARGON2_P_COST
    {
        return Err(CryptoError::InvalidKdfParams);
    }
    let argon_params = Params::new(
        params.m_cost_kib,
        params.t_cost,
        params.p_cost,
        Some(KEY_LEN),
    )
    .map_err(|_| CryptoError::InvalidKdfParams)?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, argon_params);
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    argon2
        .hash_password_into(password.as_bytes(), salt, &mut *key)
        .map_err(|e| CryptoError::KeyDerivationFailed(e.to_string()))?;
    Ok(key)
}

/// 既定パラメータで平文バイト列を暗号化する（毎回新規ソルト 16B・新規ノンス 24B を生成）。
pub fn encrypt_bytes(
    plaintext: &[u8],
    password: &EncryptionPassword,
) -> Result<Vec<u8>, CryptoError> {
    encrypt_bytes_with_params(plaintext, password, Argon2Params::default())
}

/// 指定した Argon2id パラメータで平文バイト列を暗号化する。
pub fn encrypt_bytes_with_params(
    plaintext: &[u8],
    password: &EncryptionPassword,
    params: Argon2Params,
) -> Result<Vec<u8>, CryptoError> {
    let mut salt = [0u8; SALT_LEN];
    let mut nonce_bytes = [0u8; NONCE_LEN];
    OsRng
        .try_fill_bytes(&mut salt)
        .map_err(|e| CryptoError::RandomFailed(e.to_string()))?;
    OsRng
        .try_fill_bytes(&mut nonce_bytes)
        .map_err(|e| CryptoError::RandomFailed(e.to_string()))?;

    let key = derive_key(password, &salt, params)?;

    let mut header = [0u8; HEADER_LEN];
    header[0..8].copy_from_slice(ENCRYPTED_MAGIC_V1);
    header[8] = FORMAT_VERSION_V1;
    header[9] = KDF_ARGON2ID;
    header[10..14].copy_from_slice(&params.m_cost_kib.to_le_bytes());
    header[14..18].copy_from_slice(&params.t_cost.to_le_bytes());
    header[18..22].copy_from_slice(&params.p_cost.to_le_bytes());
    header[22..38].copy_from_slice(&salt);
    header[38..62].copy_from_slice(&nonce_bytes);

    let cipher = XChaCha20Poly1305::new((&*key).into());
    let nonce = XNonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(
            nonce,
            Payload {
                msg: plaintext,
                aad: &header,
            },
        )
        .map_err(|_| CryptoError::EncryptionFailed)?;

    let mut out = Vec::with_capacity(HEADER_LEN + ciphertext.len());
    out.extend_from_slice(&header);
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

/// 暗号化バイト列を検証・復号し、`Zeroizing<Vec<u8>>` として平文を返す。
pub fn decrypt_bytes(
    data: &[u8],
    password: &EncryptionPassword,
) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
    if detect_file_encryption(data) != FileEncryptionKind::EncryptedV1 {
        return Err(CryptoError::InvalidFormat);
    }
    let header = &data[..HEADER_LEN];
    let ciphertext = &data[HEADER_LEN..];

    let m_cost_kib = u32::from_le_bytes([header[10], header[11], header[12], header[13]]);
    let t_cost = u32::from_le_bytes([header[14], header[15], header[16], header[17]]);
    let p_cost = u32::from_le_bytes([header[18], header[19], header[20], header[21]]);
    let params = Argon2Params {
        m_cost_kib,
        t_cost,
        p_cost,
    };

    let mut salt = [0u8; SALT_LEN];
    salt.copy_from_slice(&header[22..38]);
    let nonce = XNonce::from_slice(&header[38..62]);

    let key = derive_key(password, &salt, params)?;
    let cipher = XChaCha20Poly1305::new((&*key).into());
    let plaintext = cipher
        .decrypt(
            nonce,
            Payload {
                msg: ciphertext,
                aad: header,
            },
        )
        .map_err(|_| CryptoError::AuthenticationFailed)?;
    Ok(Zeroizing::new(plaintext))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fast_params() -> Argon2Params {
        Argon2Params {
            m_cost_kib: 1024,
            t_cost: 1,
            p_cost: 1,
        }
    }

    #[test]
    fn test_password_validation_debug_and_matching() {
        assert!(matches!(
            EncryptionPassword::new(String::new()),
            Err(CryptoError::EmptyPassword)
        ));
        assert!(matches!(
            EncryptionPassword::new("   \t ".to_string()),
            Err(CryptoError::EmptyPassword)
        ));
        let pw = EncryptionPassword::new("Secret123!".to_string()).expect("valid password");
        assert_eq!(format!("{pw:?}"), "EncryptionPassword([REDACTED])");
        assert!(pw.matches_str("Secret123!"));
        assert!(!pw.matches_str("Secret123"));
        assert!(!pw.matches_str("Secret123?"));
    }

    #[test]
    fn test_encrypt_decrypt_roundtrip_and_unique_salt_nonce() {
        let pw = EncryptionPassword::new("correct-horse-battery".to_string()).unwrap();
        let plain =
            b"{\"schema_version\":1,\"contacts\":[{\"last_name\":\"\xe5\xb1\xb1\xe7\x94\xb0\"}]}";

        let enc1 = encrypt_bytes_with_params(plain, &pw, fast_params()).expect("enc1");
        let enc2 = encrypt_bytes_with_params(plain, &pw, fast_params()).expect("enc2");

        assert_eq!(
            detect_file_encryption(&enc1),
            FileEncryptionKind::EncryptedV1
        );
        assert_ne!(enc1, enc2);
        assert_ne!(&enc1[22..38], &enc2[22..38]); // ソルトが毎回異なる
        assert_ne!(&enc1[38..62], &enc2[38..62]); // ノンスが毎回異なる

        let dec1 = decrypt_bytes(&enc1, &pw).expect("dec1");
        let dec2 = decrypt_bytes(&enc2, &pw).expect("dec2");
        assert_eq!(&*dec1, plain);
        assert_eq!(&*dec2, plain);
    }

    #[test]
    fn test_wrong_password_and_tampering_detection() {
        let pw_ok = EncryptionPassword::new("right-pass".to_string()).unwrap();
        let pw_ng = EncryptionPassword::new("wrong-pass".to_string()).unwrap();
        let enc = encrypt_bytes_with_params(b"hello address book", &pw_ok, fast_params()).unwrap();

        assert!(matches!(
            decrypt_bytes(&enc, &pw_ng),
            Err(CryptoError::AuthenticationFailed)
        ));

        // 暗号文の 1 ビット改ざん検知
        let mut tampered_body = enc.clone();
        let last = tampered_body.len() - 1;
        tampered_body[last] ^= 0x01;
        assert!(matches!(
            decrypt_bytes(&tampered_body, &pw_ok),
            Err(CryptoError::AuthenticationFailed)
        ));

        // ヘッダ（ソルト領域・AAD 対象）の 1 ビット改ざん検知
        let mut tampered_header = enc.clone();
        tampered_header[25] ^= 0x80;
        assert!(matches!(
            decrypt_bytes(&tampered_header, &pw_ok),
            Err(CryptoError::AuthenticationFailed)
        ));

        // 悪意ある巨大 m_cost ヘッダの拒否
        let mut huge_m_cost = enc.clone();
        huge_m_cost[10..14].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(matches!(
            decrypt_bytes(&huge_m_cost, &pw_ok),
            Err(CryptoError::InvalidKdfParams)
        ));
    }

    #[test]
    fn test_detect_file_encryption_variants() {
        assert_eq!(detect_file_encryption(b"{}"), FileEncryptionKind::Plain);
        assert_eq!(
            detect_file_encryption(b"QCRDEN02future"),
            FileEncryptionKind::UnsupportedEncrypted
        );
        assert_eq!(
            detect_file_encryption(b"QCRDEN01short"),
            FileEncryptionKind::UnsupportedEncrypted
        );
    }

    #[test]
    fn test_default_production_params_roundtrip() {
        let pw = EncryptionPassword::new("prod-test".to_string()).unwrap();
        let enc = encrypt_bytes(b"prod payload", &pw).expect("default encrypt");
        let dec = decrypt_bytes(&enc, &pw).expect("default decrypt");
        assert_eq!(&*dec, b"prod payload");
    }
}
