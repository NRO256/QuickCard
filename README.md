# QuickCard

> スクリーンリーダー・キーボード操作に最適化された、Windows 11 向けポータブル住所録ソフトウェア

QuickCard は、Windows 標準ネイティブ画面部品（Win32 API）と Rust で構築された、単一実行ファイル・レジストリ不使用の住所録管理ツールです。マウスを使わずに連絡先の登録・検索・整理から vCard 3.0 出力・メーリングリスト出力・二次元コード（QR コード）によるスマートフォン登録まで完結できます。

## 特徴
- アクセシビリティ最優先: Windows 標準 ListView / UI Automation 通知に対応し、NVDA・PC-Talker・Windows ナレーターでの利用を想定。
- 完全ポータブル: インストーラー不要・レジストリ書き込みゼロ・外部 CRT DLL 非依存（静的リンク）。フォルダごと削除で完全アンインストール可能。
- 安全なデータ保存: 実行ファイルと同一フォルダの `contacts.json`（UTF-8）へ欠落ウィンドウゼロの原子的保存を行い、直前 1 世代の自動バックアップ（`contacts.json.bak`）を作成。
- 実用的な出力機能:
  - vCard 3.0（`.vcf`・UTF-8・CRLF）エクスポート（単体 / チェック済み一括）
  - メーリングリスト出力（2 書式・ファイル保存 / クリップボードコピー・空メール警告）
  - 全件カンマ区切りエクスポート（12 列ヘッダー付き・`.txt` / `.csv`・UTF-8 BOM なし・CRLF）
  - 二次元コード（QR コード）表示（整数倍率描画・白背景/黒ドット固定・住所除外・誤り訂正レベル M/L 切替）
- 欠損値フィルタリング: メニューバーの「欠損値」から住所基本 3 項目（都道府県・市区町村・番地）いずれか未入力や各項目未入力の連絡先を絞り込み可能。
- カテゴリー管理と一括操作: 「未分類」を固定先頭としたカテゴリー管理、絞り込み外チェック件数の明示、一括カテゴリー変更・一括削除。
- Windows 11 テーマ追従: ライト/ダークモード動的追従およびハイコントラスト優先。

## 動作環境
- Windows 11（64bit）
- 依存ランタイムなし（CRT 静的リンク単一実行ファイル）
- 最新バージョン: v0.2.0

## ダウンロードと導入
1. [リリースページ](https://github.com/NRO256/QuickCard/releases/latest) から `QuickCard-v0.2.0-win-x64.zip` をダウンロードします。
2. 任意の書き込み可能なフォルダへ展開し、`QuickCard\QuickCard.exe` を実行します。
3. アンインストール時は、展開したフォルダごと削除するだけで完了します（レジストリは一切使用しません）。

## ビルド方法
```powershell
Set-Location C:\Antigravity\Projects\QuickCard
cargo build --release
```
成果物は `target\release\QuickCard.exe` に出力されます。

## 主なショートカットキー
- `Ctrl+N`: 新規登録
- `Enter` / `F2`（リスト内）: 選択中の連絡先を編集
- `Delete`（リスト内）: 選択中の連絡先を削除
- `Space`（リスト内）: チェックボックス切替
- `Ctrl+F`: 検索欄へ移動（`Esc` でクリア、`Enter` / `↓` でリストへ移動）
- `Ctrl+Q`: 二次元コードを表示
- `Ctrl+Shift+V`: vCard エクスポート
- `Ctrl+E`: メーリングリスト出力
- `Ctrl+Shift+E`: 全件カンマ区切りエクスポート
- `Alt+M`: 欠損値フィルタメニューを開く
- `Ctrl+A`（リスト内）: 表示中をすべてチェック
- `Ctrl+Shift+A`: 表示外を含むすべてのチェックを解除
- `Alt+F4`: 終了

## ライセンス
MIT License（同梱の [LICENSE](LICENSE) を参照）

## 作成者・配布元
- 作成者: NRO / Antigravity
- ポータルサイト: https://nro256.github.io/portal/
- リリースページ: https://github.com/NRO256/QuickCard/releases
