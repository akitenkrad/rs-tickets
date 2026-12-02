# rs-tickets

`rs-tickets` は，端末で使うローカルファーストの課題管理ツールです．課題とワークフローのデータを，利用者が所有する SQLite DB に保存します．

## ビルド

```sh
cargo install --locked --path .
```

テストコマンドとソース構成は[開発ガイド](docs/development.ja.md)を参照してください．

安定したスキーマ・キー・型・終了コードは [JSON 出力契約](docs/json.ja.md)を参照してください．

対話的な一覧・編集は [TUI ガイド](docs/tui.ja.md)を参照してください．

## ライセンス

このプロジェクトは [MIT License](LICENSE) で公開しています．
