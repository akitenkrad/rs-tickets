# 開発

## ビルドとテスト

このプロジェクトは Rust edition 2024 を使う単一パッケージです．依存はローカルの Cargo キャッシュから取得できるため，ネットワークに接続せず検査できます．

```sh
cargo build --locked
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

結合テストは常に一時 DB をアプリケーションへ渡します．`$HOME` 配下の通常の DB は使いません．

## ソース構成

| パス | 役割 |
|---|---|
| `src/main.rs` | CLI の解析，コマンドの振り分け，エラーから終了コードへの変換 |
| `src/cli.rs` | global オプションとサブコマンドの定義 |
| `src/i18n.rs` | 利用者向けの英語と日本語の文言 |
| `src/error.rs` | アプリケーションエラー，安定したコード，終了状態の定義 |
| `src/clock.rs` | アプリケーション時刻とテスト用の固定時刻 |
| `src/doctor.rs` | DB の整合性検査と結果の整形 |
| `src/store/` | DB パスの解決，SQLite の設定，スキーマ移行 |
| `tests/all/` | 1 つの結合テスト実行ファイルから CLI と store を検査 |
