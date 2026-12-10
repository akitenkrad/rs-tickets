[English](import.md) | **日本語**

# Jira の取り込み・書き出し・バックアップ

Jira へのネットワーク接続は任意で，既定のビルドでは無効です．取得と照合を有効にするには，`jira-import` フィーチャーを付けてインストールします．

```sh
cargo install rs-tickets --features jira-import
```

フィーチャーが無くても `import` コマンドは存在します．`--phase convert` は，取得済みの行をネットワーク接続なしで引き続き変換できます．fetch，`--phase all`，`import verify` は，代わりに上記のインストールコマンドを表示します．

## Jira の認証情報

`rs-tickets` は Jira API トークンをコマンドライン引数で受け取りません．一時的なセッションでは `RS_TICKETS_JIRA_EMAIL` と `RS_TICKETS_JIRA_TOKEN` の両方を設定します．または，macOS の汎用パスワード項目 `rs-tickets-jira` を作り，`acct` 属性へ Jira のメールアドレス，パスワードへ API トークンを入れます．トークンをシェル履歴へ残さないため，項目の作成にはキーチェーンアクセスを使ってください．

## fetch と convert の分離

fetch は Jira の JSON だけを `import_raw` へ保存します．convert は `import_raw` だけを読み，ネットワークへ接続しません．

```sh
rs-tickets --db ./tickets.db --json import jira \
  --site example.atlassian.net --project DEMO --phase fetch

rs-tickets --db ./tickets.db --json import jira \
  --site example.atlassian.net --project DEMO --phase convert
```

両方を続ける場合は `--phase all` を使います．`--since <RFC3339>` は取得範囲を限定します．`--dry-run` は報告を作った後で変換内容をロールバックします．フィールドの自動決定は `--start-field`，`--sprint-field`，`--points-field` で上書きできます．

前回の取り込み後にローカルの履歴がある課題では，convert は上書きせず，`local_conflicts` にキーを列挙して終了コード 1 になります．Jira の全件取得から消えた課題も削除せず，`deleted` に列挙します．

全件取り込み後は Jira と件数を照合します．

```sh
rs-tickets --db ./tickets.db --json import verify \
  --site example.atlassian.net --project DEMO
```

## 決定的な書き出しと復元

```sh
rs-tickets --db ./tickets.db --json export --format jsonl --out ./export
rs-tickets --db ./restored.db --json restore ./export
```

復元先には利用者データが無い DB が必要です．`project_aliases.jsonl`，`issue_key_aliases.jsonl`，`operations.jsonl`，`views.jsonl`，`recur_rules.jsonl`，`recur_occurrences.jsonl` を含め，各テーブルを1つの JSON Lines ファイルへ書き，`manifest.json` にスキーマ版6と行数を記録します．スキーマ版1から5の書き出しも現在の DB へ復元でき，後から追加されたテーブルのデータは空の状態になります．

## バックアップと写し先

```sh
rs-tickets --db ./tickets.db --json backup --dir ./backups
```

`--dir` を省くと，単一ファイルは OS ごとのデータディレクトリ（Linux と macOS では `$HOME/.local/share/rs-tickets/`，Windows では `%APPDATA%\rs-tickets\`）の `backups/` へ，[台帳](sync.ja.md)はその `local/backups/` へ保存します．各実行では SQLite のオンラインバックアップによる `tickets-YYYYMMDD.db` と，`jsonl-YYYYMMDD/` を作ります．直近 14 世代の日次と，直近 12 か月の各月で最初の世代を残します．

DB と同じディレクトリの `config.toml` で，任意の写し先を指定できます．

```toml
[backup]
mirrors = ["/Volumes/backup/rs-tickets"]
```

写し先の親ディレクトリが無い場合，手元のバックアップは成功し，JSON 報告の `skipped_mirrors` に写し先が入ります．
