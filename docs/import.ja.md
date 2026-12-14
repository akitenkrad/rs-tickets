[English](import.md) | **日本語**

# 課題の取り込み・書き出し・バックアップ

## 目次

- [課題ファイルの取り込み](#課題ファイルの取り込み)
  - [レコード](#レコード)
  - [既定値](#既定値)
  - [形式](#形式)
  - [書き込む前の検査](#書き込む前の検査)
  - [台帳の inbox](#台帳の-inbox)
- [Jira の取り込み](#jira-の取り込み)
- [決定的な書き出しと復元](#決定的な書き出しと復元)
- [バックアップと写し先](#バックアップと写し先)

## 課題ファイルの取り込み

`import file` は，CSV・JSON・JSONL・TOML・YAML のファイルから課題を作ります．

```sh
rs-tickets import file issues.csv --project DEMO --default-start 2026-12-15 --default-due 2026-12-31
rs-tickets import file issues.yaml --dry-run
generate-issues | rs-tickets import file - --format jsonl
```

形式は拡張子（`.csv`・`.json`・`.jsonl`・`.toml`・`.yaml`・`.yml`）で決まります．`--format` を付けると拡張子より優先します．パスが `-`（標準入力）のときは `--format` が必須です．

取り込むたびに新しい課題を作ります．同じファイルを 2 回取り込むと，課題も 2 組できます．既存の課題とレコードを突き合わせることはしません．ステータスとスプリントはファイルで指定できません．課題はプロジェクトの最初のステータスで作られるので，後から `transition` と `sprint add` で変えてください．

`import file` は[台帳](sync.ja.md)でも単一の DB ファイルでも使えます．台帳では，作った課題を 1 つのグループとして操作ログに書き，ほかの書き込みと同じく同期します．

`import formats` は，形式ごとの欄・既定値・そのまま使える例を表示します．DB は開きません．

```sh
rs-tickets import formats          # 形式の一覧
rs-tickets import formats toml     # 1 つの形式の詳細
rs-tickets --json import formats csv
```

### レコード

1 つのレコードが 1 つの課題になります．

| 欄 | 必須 | 内容 |
|---|---|---|
| `summary` | ○ | 題 |
| `type` | | 種類．別名も使えます |
| `project` | | プロジェクトキー |
| `parent` | | 親にする**既存の**課題のキー |
| `ref` | | このレコードの名前．同じファイルの中でだけ使います |
| `parent_ref` | | 親にする，同じファイルの別のレコードの `ref` |
| `priority` | | プロジェクトの優先度の一覧にある名前 |
| `start`，`due` | | `YYYY-MM-DD` 形式の日付 |
| `points` | | 数値の見積もり |
| `labels` | | ラベルの一覧 |
| `description` | | Markdown の説明 |

- `parent` と `parent_ref` は同時に書けません．`parent` は DB にある課題を，`parent_ref` は同じファイルのレコードを指します．ファイルの中の親は子より先に，ファイルの順に作られます．
- 知らない欄はエラーになります．列名の綴りを間違えたまま，値が黙って捨てられるのを防ぐためです．
- 種類は次の順で決まります．レコードの `type`，`parent_ref` の親が `TASK` か `BUG` なら `SUBTASK`，ファイルの既定の種類，`--default-type`，どれも無ければ `TASK`．
- プロジェクトが必須とする項目（たとえば `TASK` の `due` と `start`）は，下の既定値を当てた後にそろっている必要があります．

### 既定値

レコードに無い値は，ファイルの `defaults` から，それも無ければコマンドの引数から取ります．

| 既定値 | `defaults` のキー | 引数 |
|---|---|---|
| プロジェクト | `project` | `--project` |
| 親 | `parent` | `--parent`（レコードに `parent` も `parent_ref` も無いときに使います） |
| 種類 | `type` | `--default-type` |
| 期限 | `due` | `--default-due` |
| 開始日 | `start` | `--default-start` |
| 優先度 | `priority` | `--default-priority` |
| 見積もり | `points` | `--default-points` |
| 説明 | `description` | `--default-description` |
| ラベル | `labels` | `--default-label`．繰り返して複数指定できます（レコードに `labels` が無いときだけ使い，足し合わせはしません） |

- 優先順位は **レコード → ファイルの `defaults` → 引数** です．ファイルの指定が引数より強いので，同じ引数が全ファイルに効く inbox でも，ファイルごとに値を変えられます．
- 既定値は必須でない項目にも入ります．既定値が無ければ，必須でない項目は空のまま，必須の項目はエラーになります．
- 既定値を当てた結果，開始日が期限より後になったレコードはエラーになります．
- プロジェクトがどこにも無いレコードと，`defaults` の知らないキーもエラーになります．
- `defaults` を書けるのは JSON・TOML・YAML のファイルだけです．CSV と JSONL では，引数と各行の値で指定してください．

### 形式

**CSV**．1 行目は見出しで，列の名前を書きます．2 行目からがレコードです．1 つのセルに複数のラベルを書くときは `;` で区切ります．改行を含む説明は，通常の CSV の引用符で囲みます．UTF-8 の BOM があっても読めます．

```csv
summary,type,project,ref,parent_ref,start,due,labels
Article series,EPIC,DEMO,series,,2026-12-15,2026-12-31,planning
Draft the first article,TASK,DEMO,,series,2026-12-15,2026-12-20,paper;draft
```

**JSON**．レコードの配列か，`defaults` と `issues` を持つオブジェクトです．

```json
{
  "defaults": {"project": "DEMO", "start": "2026-12-15", "due": "2026-12-31"},
  "issues": [
    {"summary": "Article series", "type": "EPIC", "ref": "series"},
    {"summary": "Draft the first article", "parent_ref": "series", "due": "2026-12-20", "labels": ["paper", "draft"]}
  ]
}
```

**JSONL**．1 行に 1 つのレコードを書きます．空行は読み飛ばします．

```json
{"summary": "Draft the first article", "project": "DEMO", "start": "2026-12-15", "due": "2026-12-20"}
{"summary": "Review the first article", "project": "DEMO", "start": "2026-12-15", "due": "2026-12-22"}
```

**TOML**．省略できる `[defaults]` の表と，レコードごとの `[[issue]]` の表で書きます．日付は TOML の日付でも引用符付きの文字列でも構いません．時刻付きの日時はエラーになります．

```toml
[defaults]
project = "DEMO"
start = 2026-12-15

[[issue]]
summary = "Article series"
type = "EPIC"
ref = "series"
due = 2026-12-31

[[issue]]
summary = "Draft the first article"
parent_ref = "series"
due = 2026-12-20
labels = ["paper", "draft"]
```

**YAML**．レコードの列か，`defaults` と `issues` を持つ対応表です．1 つのファイルには 1 つの文書だけを書きます（`---` で複数の文書に分けられません）．

```yaml
defaults:
  project: DEMO
  start: 2026-12-15
issues:
  - summary: Article series
    type: EPIC
    ref: series
    due: 2026-12-31
  - summary: Draft the first article
    parent_ref: series
    due: 2026-12-20
    labels: [paper, draft]
```

### 書き込む前の検査

何かを書く前に，すべてのレコードを検査します．1 つでも問題があれば課題は 1 件も作らず，問題をすべて，位置と欄を添えて報告します．位置は，CSV と JSONL では行，JSON・TOML・YAML ではレコードの番号（`issue #1`．JSON の出力では 0 から数える添字）か `defaults` です．終了コードは 1 です．`--json` では，`rs-tickets.error/v1` を標準エラーに出し，問題を `details.problems` に入れます．

検査するのは，値の形，種類，優先度，必須項目，親と許される階層，`ref` の重複，`parent_ref` の未定義と循環です．

`--dry-run` は同じ検査を行い，課題に振られる予定のキーを表示します．何も書きません．検査に通ったファイルは，1 回の書き込みでそのキーのとおりに作られます．ただし，その間に別の書き込みが先に番号を取った場合は除きます．

### 台帳の inbox

`import inbox` は，台帳のリポジトリの `inbox/` に置かれたファイルを取り込みます．別のマシンや，スマートフォンから GitHub の Web 画面でファイルを置いておき，後から取り込めます．

```sh
rs-tickets import inbox --dry-run
rs-tickets --store work import inbox --default-start 2026-12-15
```

- 対象の台帳は通常どおりに決まります（[コマンドが使う台帳の決まり方](sync.ja.md#コマンドが使う台帳の決まり方)）．`--store` で別の台帳を選べます．remote のある台帳が必要で，単一の DB ファイルと remote の無い台帳では拒否します．
- 既定値の引数は `import file` と同じです．1 つのファイルだけ別のプロジェクトや日付にしたいときは，ファイルの `defaults` かレコードに書いてください．ファイル名やディレクトリ名は読みません．
- まず台帳を最新にしてから，`inbox/` にコミットされているファイル（`HEAD` にあるファイル）を読みます．作っただけのファイルや，ステージしただけでコミットしていないファイルは読みません．サブディレクトリ，名前が `.` か `_` で始まるファイル（`.gitkeep` や `_README.md` など），シンボリックリンク，知らない拡張子のファイルは飛ばし，理由を添えて «無視したファイル» として報告します．10 MiB を超えるファイルは読みません．
- ファイルは名前の順に 1 つずつ，互いに独立に処理します．

検査に通ったファイルは，`local/inbox-archive/` に写しを取り，`inbox/` からの削除をコミットして push します．課題を作るのは，その push が成功した後です．検査に通らなかったファイルは `inbox/` に残るので，直してからもう一度実行してください．

取り込むたびに新しい課題を作るので，2 台のマシンが同じファイルを取り込んではいけません．これを削除で決着させます．課題を作るのは，削除を先にリモートへ届けたマシンだけです．もう一方のマシンは，ファイルが消えていることに気づくと自分の削除を取り下げ，そのファイルを `claimed_elsewhere` と報告します．

ファイルごとの結果は次のどれかです．

| 状態 | 意味 |
|---|---|
| `imported` | inbox から削除して取り込んだ（`--dry-run` では，取り込む予定） |
| `invalid` | 検査に通らなかった．ファイルは inbox に残っている |
| `claimed_elsewhere` | 他のマシンが先に取り込んだ |
| `push_failed` | 削除を push できなかった．削除は取り下げ，ファイルは inbox に残っている |
| `failed_after_claim` | 削除は push したが，課題を作れなかった．`local/inbox-archive/` の写しを `import file` で取り込んでください |

`invalid`・`push_failed`・`failed_after_claim` のファイルが 1 つでもあれば，終了コードは 1 です．削除した後に失敗したファイルを inbox に書き戻すことはしません．書き戻すと，他のマシンも同じファイルを取り込めてしまうためです．

## Jira の取り込み

Jira へのネットワーク接続は任意で，既定のビルドでは無効です．取得と照合を有効にするには，`jira-import` フィーチャーを付けてインストールします．

```sh
cargo install rs-tickets --features jira-import
```

フィーチャーが無くても `import` コマンドは存在します．`--phase convert` は，取得済みの行をネットワーク接続なしで引き続き変換できます．fetch，`--phase all`，`import verify` は，代わりに上記のインストールコマンドを表示します．

### Jira の認証情報

`rs-tickets` は Jira API トークンをコマンドライン引数で受け取りません．一時的なセッションでは `RS_TICKETS_JIRA_EMAIL` と `RS_TICKETS_JIRA_TOKEN` の両方を設定します．または，macOS の汎用パスワード項目 `rs-tickets-jira` を作り，`acct` 属性へ Jira のメールアドレス，パスワードへ API トークンを入れます．トークンをシェル履歴へ残さないため，項目の作成にはキーチェーンアクセスを使ってください．

### fetch と convert の分離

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
