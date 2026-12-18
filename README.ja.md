<p align="center"><img src="docs/assets/hero.svg" width="100%"></p>

[English](README.md) | **日本語**

# rs-tickets

`rs-tickets` は，端末で使うローカルファーストの課題管理ツールです．プロジェクト・課題・スプリントとその変更履歴は，利用者が所有する1個の SQLite ファイルに保存され，サーバーもアカウントも要りません．同じチケットを複数のマシンで使うときは，利用者が選んだ git リポジトリで同期する台帳に置きます．操作には，安定した JSON 出力を備えたスクリプト向けのコマンドライン，JQL に似た検索言語，そして課題ツリー・スプリントボード・WBS ガントチャートを持つ対話的な端末 UI を使います．

## 主な機能

- エピック・タスク・バグ・サブタスクの3階層．課題の種類・ステータス・ワークフロー・必須項目を設定できる
- 課題の一覧・集計・並べ替えに使う，JQL に似た検索言語
- フィルタ・並び順・完了課題・バックログの状態を TUI と CLI で共有する，プロジェクトごとの名前付きビュー
- 課題一覧・詳細・スプリント・WBS・設定の各画面を持つ端末 UI．フィルタ・並べ替え・端末画像によるチャートを備える．移動キーは QWERTY と Dvorak から選べ，ステータスは 1 キーで変えられる
- スプリントの開始・終了・持ち越し・バーンダウン
- 2 表のスプリント計画と完了ポイント velocity
- Obsidian リンクと vault frontmatter の逆引き
- 日次・週次・月次の定期課題ルールと，horizon に基づく重複のない課題生成
- 楽観的ロック（`--if-version`）と，課題ごとの変更履歴
- CLI の読み取り専用の最近の操作履歴（`log`）
- スクリプト向けの安定した JSON 出力（`--json`）と終了コード
- 世代管理とミラーを備えたオンラインバックアップ，決定的な JSON Lines の書き出しと復元，ダッシュボード用スナップショット
- git で同期する台帳（任意）．macOS・Linux・Windows で使え，マージの衝突が起きず，オフラインでも書ける．互いに独立した台帳を複数並べて持てる
- CSV・JSON・JSONL・TOML・YAML のファイルや，台帳の `inbox/` に置いたファイルからの課題の取り込み
- 英語と日本語の表示（`--lang ja`），`jira-import` フィーチャーで任意に有効化できる Jira Cloud からの取り込み

## インストール

Rust ツールチェーンが必要です．

```sh
cargo install rs-tickets --locked
```

このリポジトリを clone した場所から入れるときは，`cargo install --locked --path .` を使います．

Linux（x86_64，aarch64），macOS（Apple シリコン，Intel），Windows（x86_64）向けのビルド済みバイナリを，各 [GitHub リリース](https://github.com/akitenkrad/rs-tickets/releases) に添付しています．こちらは Rust ツールチェーンなしで使えます．

Jira Cloud からの取得と照合を含める場合は，任意のフィーチャーを有効にします．

```sh
cargo install rs-tickets --locked --features jira-import
```

## クイックスタート

DB は初回の実行時に，Linux と macOS では `$HOME/.local/share/rs-tickets/tickets.db`，Windows では `%APPDATA%\rs-tickets\tickets.db` に作られます．別のファイルを使うときは `--db PATH` を付けます．マシン間で同期するときは[台帳と git 同期](docs/sync.ja.md)を参照してください．

```sh
rs-tickets project create DEMO --name "Demo"
rs-tickets create --project DEMO --type Task --summary "Write the README" --due 2026-12-20
rs-tickets list --jql "project = DEMO AND statusCategory != Done"
rs-tickets transition DEMO-1 "In Progress"
rs-tickets tui
```

## ドキュメント

- [コマンドリファレンス](docs/cli.ja.md)
- [検索言語](docs/query.ja.md)
- [端末 UI](docs/tui.ja.md)
- [設定](docs/configuration.ja.md)
- [台帳と git 同期](docs/sync.ja.md)
- [プロジェクト，キー，課題の種類](docs/projects.ja.md)
- [課題の取り込み・書き出し・バックアップ](docs/import.ja.md)
- [JSON 出力契約](docs/json.ja.md)
- [開発](docs/development.ja.md)

## ライセンス

このプロジェクトは [MIT License](LICENSE) で公開しています．
