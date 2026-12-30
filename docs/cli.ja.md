[English](cli.md) | **日本語**

# コマンドリファレンス

このページでは，`rs-tickets --help` に並ぶすべてのコマンドを説明します．トップレベルのヘルプはコマンドを用途別に表示し，最後に `help` を載せます．`--json` の出力スキーマは [JSON 出力契約](json.ja.md)で定めており，ここでは繰り返しません．`--jql` に渡す検索条件は[検索言語](query.ja.md)で説明します．

例ではプロジェクトキー `DEMO` を使います．例では `--db` と `--store` を省いているため，既定の DB または台帳を操作します．別のファイルを操作するときは `--db PATH` を，別の[台帳](sync.ja.md)を操作するときは `--store NAME` を付けてください．

## 目次

- [共通オプション](#共通オプション)
- [終了コードとエラー](#終了コードとエラー)
- [基本となる考え方](#基本となる考え方)
- プロジェクト: [`project`](#project)，[`status`](#status)，[`priority`](#priority)，[`workflow`](#workflow)
- 課題: [`create`](#create)，[`duplicate`](#duplicate)，[`show`](#show)，[`edit`](#edit)，[`transitions`](#transitions)，[`transition`](#transition)，[`comment`](#comment)，[`link` と `unlink`](#link-と-unlink)，[`log`](#log)
- 検索: [`list`](#list)，[`view`](#view)，[`stats`](#stats)，[`pick`](#pick)
- 定期課題: [`recur`](#recur)
- スプリント: [`sprint`](#sprint)
- データ: [`export`](#export)，[`restore`](#restore)，[`backup`](#backup)，[`import`](#import)，[`snapshot`](#snapshot)，[`doctor`](#doctor)
- 対話画面と図: [`tui`](#tui)，[`render`](#render)
- 台帳と同期: [`store`](#store)，[`sync`](#sync)，[`config`](#config)

## 共通オプション

共通オプションは，コマンド名の前にも後にも書けます．

| オプション | 意味 |
|---|---|
| `--db <DB>` | SQLite DB のパス．同期しない単一ファイルを指します．DB を選ぶほかのどの方法よりも優先します．どれも無い場合，Linux と macOS では `$HOME/.local/share/rs-tickets/tickets.db`，Windows では `%APPDATA%\rs-tickets\tickets.db` を使います．ファイルと親ディレクトリが無ければ作ります．`--store` とは併用できません． |
| `--store <STORE>` | 開く台帳．`stores.toml` に登録した名前で指定します．`RS_TICKETS_DB`・`RS_TICKETS_STORE`・`.rs-tickets.toml`・既定の台帳より優先します．[コマンドが使う台帳の決まり方](sync.ja.md#コマンドが使う台帳の決まり方)を参照してください． |
| `--json` | 人向けの文章の代わりに，コンパクトな JSON オブジェクトを1個，標準出力へ書きます．エラーは標準エラー出力へ JSON で書きます． |
| `--lang <LANG>` | 人向けの出力とエラーメッセージの言語．`en`（既定）または `ja`． |
| `--actor <ACTOR>` | 書き込み操作の履歴に記録する名前．既定は `cli`．TUI は常に `tui` を記録します． |
| `-h`，`--help` | コマンドのヘルプを表示します． |
| `-V`，`--version` | バージョンを表示します． |

DB のパスは，`config.toml` を読む場所も決めます．単一ファイルでは DB と同じディレクトリにある `config.toml` を読み，台帳ではデータディレクトリと台帳の 2 か所に分けて読みます．[設定](configuration.ja.md)を参照してください．現在のディレクトリでどの台帳またはファイルが使われるかは，`rs-tickets store which` で確かめられます．

台帳では，書き込みが成功するたびに台帳の git リポジトリへ commit し，背景の同期を起動します．[同期](sync.ja.md#同期)を参照してください．同期が失敗し続けている間は，どのコマンドも標準エラー出力に 1 行の警告を表示します．

DB を変更するコマンドが成功するたびに，`[snapshot] path` が設定されていれば，ダッシュボード用スナップショットを書き出します．スナップショットの失敗は標準エラー出力への警告になるだけで，書き込みはそのまま残り，終了コードも変えません．

## 終了コードとエラー

| 終了コード | 意味 | JSON の `code` |
|---:|---|---|
| 0 | 成功 | — |
| 1 | 不正な入力，存在しないキー，必須項目の不足，階層の違反，ワークフローによる拒否，検索条件の誤り | `invalid`，`not_found`，`missing_fields`，`hierarchy`，`workflow`，`query` |
| 2 | 楽観的ロックの競合（`--if-version` が一致しない） | `conflict` |
| 3 | 内部エラー，I/O エラー，DB のエラー | `internal` |

`--json` を付けると，エラーは `rs-tickets.error/v1` オブジェクトとして標準エラー出力に書かれ，標準出力は空のままです．

```console
$ rs-tickets --json create --project DEMO --type Task --summary "Write the FAQ"
{"code":"missing_fields","details":{"fields":["due_date","priority"]},"message":"missing required fields: due_date, priority","schema":"rs-tickets.error/v1"}
```

## 基本となる考え方

**プロジェクトとキー．** プロジェクトキーは ASCII の大文字と数字からなり，英字で始まります（`DEMO`，`WEB2`）．課題はプロジェクトごとに `DEMO-1`，`DEMO-2` のように番号が振られます．番号は再利用されません．

**課題の種類と階層．** 課題の種類にはそれぞれ階層レベルがあります．

| レベル | 既定の種類 | 親の規則 |
|---:|---|---|
| `1` | `Epic` | 親を持てません． |
| `0` | `Task`，`Bug` | 同じプロジェクトのレベル1の課題を親にできます（任意）． |
| `-1` | `Subtask` | 同じプロジェクトのレベル0の課題を親に持つ必要があります． |

`project create` は別名 `エピック`，`タスク`，`バグ`，`サブタスク`，`Sub-task` も登録します．種類の名前と別名は大文字小文字を区別せずに照合します．スプリントに入れられるのはレベル0の課題だけで，サブタスクは親のスプリントに従います．

**ステータスとカテゴリ．** ステータスは `new`，`indeterminate`，`done` の3つのカテゴリのどれかに属します．新しいプロジェクトには `To Do`（`new`），`In Progress`（`indeterminate`），`Done`（`done`）があります．新しい課題は，カテゴリ `new` の最初のステータスから始まります．`done` のステータスへ移すと解決日時を記録し，`done` から外すと解決日時を消します．

**優先度．** プロジェクトごとに順序付きリストを持ち，位置0が最も高い優先度です．新しいプロジェクトは `Highest`，`High`，`Medium`，`Low`，`Lowest` から始まります．名前は大文字小文字を区別せずに照合し，プロジェクトに設定した表記で保存します．リストは空にでき，課題の優先度は常に無しにできます．

**日付．** 開始日・期限・スプリントの日付は `YYYY-MM-DD` で書きます．開始日を期限より後にはできません．「今日」はそのマシンのローカル日付です．

**ラベル．** ラベルは，空白とカンマを含まない空でない語です．

**version と楽観的ロック．** 課題は `version` を持ち，変更のたびに増えます．`edit` と `transition` は `--if-version N` を受け取ります．課題の現在の version が `N` でなければ何も書かず，終了コード2で終わります．

```console
$ rs-tickets edit DEMO-4 --priority Low --if-version 1
version conflict for DEMO-4: expected 1, found 2
$ echo $?
2
```

現在の version は `show --json` の `version` で読み，その値で再実行します．

**必須項目．** プロジェクトでは，課題の種類ごとに必須項目を決められます．項目名は `due_date`，`start_date`，`priority`，`story_points`，`description` です．新しいプロジェクトには必須項目がありません．必須にした項目は，`create` では欠けていると拒否され，`edit` では消そうとすると拒否されます．`edit` は，編集前から欠けていた課題までは拒否しません．不足した項目はコード `missing_fields` で，上に挙げた順に報告されます．現在の設定は `project show --json` の `required_fields` に，たとえば `[{"type":"Task","field":"due_date"}]` のように現れます．

**改名後の別名．** `project rename` は，旧プロジェクトキーと旧課題キーをすべて別名として残します．プロジェクトキーや課題キーを受け取るコマンドは別名も受け付け，検索条件の `project`，`key`，`parent` も同様です．出力には常に現在のキーを使います．[プロジェクト，キー，課題の種類](projects.ja.md)を参照してください．

**台帳名付きのキー．** 課題キーの引数は，どれも `work:TASK-12` の形で書けます．台帳 `work` のキー `TASK-12` を指し，その台帳の選択も兼ねます．1 つのコマンドで 2 つの台帳のキーは指定できません．[台帳名付きのキー](sync.ja.md#台帳名付きのキー)を参照してください．

**仮のキー．** 2 台のマシンが同じ番号の課題を作った場合，一方は振り直されるまで `TASK-12~7Q2C` と表示されます．このキーも，振り直した後の旧キーも，ほかのキーと同じように使えます．[課題キーとスプリント番号の振り直し](sync.ja.md#課題キーとスプリント番号の振り直し)を参照してください．

**ファイルからの文章．** `--description-file` と `--body-file` はファイルを読みます．値に `-` を渡すと標準入力を読みます．

## project

プロジェクトとその設定を管理します．

```text
rs-tickets project create <KEY> --name <NAME>
rs-tickets project show <KEY>
rs-tickets project list
rs-tickets project rename <OLD> <NEW> [--name <NAME>] [--yes]
rs-tickets project type add <PROJECT> <NAME> --hierarchy <-1|0|1> [--position <N>]
rs-tickets project type rename <PROJECT> <OLD> <NEW>
rs-tickets project require <KEY> --type <ISSUE_TYPE> --field <FIELD>...
rs-tickets project unrequire <KEY> --type <ISSUE_TYPE> --field <FIELD>...
```

- `create` は，[基本となる考え方](#基本となる考え方)で述べた既定の種類・別名・ステータス・優先度を用意します．キーが既存のプロジェクトや旧プロジェクトキーと重なる場合は失敗します．
- `show` は種類・ステータス・優先度・遷移・必須項目を表示します．`list` は全プロジェクトを次の番号とともに表示します．
- `rename` は，`--yes` が無ければ，影響を受ける課題・スプリント・コメント・ラベル・リンク・イベントの件数を表示して終了コード1で終わり，何も変更しません．`--yes` を付けると，番号を変えずに `DEMO-n` を `SITE-n` に改め，旧キーを別名として残します．`--name` で表示名も変えます．
- `type add` は課題の種類を追加します．`--position` を省くと既存の種類の後に置きます．`type rename` は旧名を別名として残すため，`Task` を `TASK` に改めた後も `--type Task` が使えます．
- `require` と `unrequire` は必須項目を変えます．`--field` は繰り返しても，複数の値を並べても指定できます．

```sh
rs-tickets project create DEMO --name "Demo project"
rs-tickets project require DEMO --type Task --field due_date --field priority
rs-tickets project unrequire DEMO --type Task --field priority
rs-tickets project type add DEMO THEME --hierarchy 1
rs-tickets project rename DEMO SITE
rs-tickets project rename DEMO SITE --name "Website" --yes
```

TUI が子課題の種類をどう選ぶかを含む詳細は，[プロジェクト，キー，課題の種類](projects.ja.md)にあります．

## status

ステータスを追加・削除し，固定表示を切り替えます．

```text
rs-tickets status add <KEY> <NAME> --category <new|indeterminate|done> [--pinned] [--position <N>]
rs-tickets status pin <KEY> <NAME>
rs-tickets status unpin <KEY> <NAME>
rs-tickets status remove <KEY> <NAME>
```

`<KEY>` はプロジェクトキーです．`--position` を省くと既存のステータスの後に置きます．`--position` は並び位置を直接設定し，他のステータスの位置は振り直しません．固定表示のステータスは TUI で `▶` が付き，スプリント画面で先頭に並び，`stats` の `pinned_open` で数えられます．

`remove` はステータスを削除します．ステータスが存在しないとき，プロジェクトの課題（アーカイブ済みを含む）がそのステータスにあるとき，ワークフローの規則が `--from` か `--to` でそのステータスを指しているとき，カテゴリ `new` または `done` の最後の 1 つであるときは拒否します（終了コード 1，コード `invalid`）．残ったステータスの位置は変えません．誤って削除した場合はステータスを追加し直してください．操作ログより前に作られたプロジェクト（schema v6 より前から移行し，台帳にしていないデータベースのもの）ではステータスを削除できません．

```sh
rs-tickets status add DEMO "In Review" --category indeterminate
rs-tickets status add DEMO Today --category indeterminate --pinned
rs-tickets status unpin DEMO Today
rs-tickets status remove DEMO "In Review"
```

## priority

プロジェクトの順序付き優先度名を一覧・変更します．

```text
rs-tickets priority list <KEY>
rs-tickets priority add <KEY> <NAME> [--position <N>]
rs-tickets priority move <KEY> <NAME> <POSITION>
rs-tickets priority remove <KEY> <NAME> [--clear --yes]
```

位置0が最も高い優先度です．`add` は，`--position` を省くと最も低い位置へ追加します．`move` は指定位置の前後を含めて位置を振り直します．`remove` は，アーカイブ済みを含む課題または定期課題テンプレートがその名前を使っている間は拒否し，両方の件数を表示します．`--clear` は，それらの値を消して名前を削除するまでを1つの操作にします．多数の値を失うため `--yes` も必要です．省くと課題と定期課題テンプレートの件数を表示し，何も変更しません．最後の名前も削除できます．操作ログより前に作られたプロジェクトでは優先度を変更できません．

```sh
rs-tickets priority add DEMO "必ずやる" --position 0
rs-tickets priority move DEMO "必ずやる" 1
rs-tickets priority remove DEMO Medium --clear --yes
rs-tickets priority list DEMO --json
```

## workflow

許可するステータスの変更を制限します．

```text
rs-tickets workflow allow <KEY> --to <STATUS> [--from <STATUS>] [--name <NAME>]
rs-tickets workflow clear <KEY>
```

規則が1件も無いプロジェクトでは，どのステータスからどのステータスへも移せます．規則が1件でもあれば，登録した移動だけが許されます．`--from` の無い規則は，すべてのステータスからの移動を許します．`--name` は `transitions` に表示する遷移名です．`clear` はすべての規則を消し，制限の無い状態に戻します．

```sh
rs-tickets workflow allow DEMO --to "In Progress"
rs-tickets workflow allow DEMO --from "In Progress" --to "In Review" --name "Request review"
rs-tickets workflow allow DEMO --from "In Review" --to Done
rs-tickets workflow clear DEMO
```

拒否された移動は，コード `workflow` と終了コード1で終わります．

```console
$ rs-tickets transition DEMO-5 Done
workflow rejected the operation: DEMO-5 cannot transition from To Do to Done
```

## log

最近の書き込み操作を，時刻の新しい順に表示します．既定の上限は20件です．データベースから台帳を作ったときに書かれた genesis の記録（課題・スプリントなど 1 つごとに 1 件あり，既に一覧に出る操作と重なる）は，`--include-genesis` を付けたときだけ表示します．各行に操作 ID，ローカル時刻，実行者，種類，概要を表示します．読み取り専用で，単一ファイル，選択中の台帳，`--store NAME` のどれでも使えます．

```text
rs-tickets log [--limit <N>] [--include-genesis]
```

`--json` では `rs-tickets.log/v1` を使い，`operations` の各要素は `id`，`at`，`actor`，`kind`，`summary` を持ちます．

```sh
rs-tickets log
rs-tickets --store work log --limit 10
rs-tickets log --json
```

## create

課題を追加します．

```text
rs-tickets create --project <PROJECT> --type <ISSUE_TYPE> --summary <SUMMARY>
                  [--parent <KEY>] [--priority <PRIORITY>] [--start <DATE>] [--due <DATE>]
                  [--points <N>] [--label <LABEL>]... [--description <TEXT> | --description-file <PATH>]
```

種類には名前も別名も使えます．親は[基本となる考え方](#基本となる考え方)の階層の規則を満たす必要があります．課題はカテゴリ `new` の最初のステータスから始まります．必須項目は番号を割り当てる前に検査するため，拒否された `create` はキーを消費しません．

```sh
rs-tickets create --project DEMO --type Epic --summary "Launch the website"
rs-tickets create --project DEMO --type Task --summary "Write the landing page" \
  --parent DEMO-1 --priority High --due 2026-12-20 --label web
rs-tickets create --project DEMO --type Subtask --summary "Draft the hero copy" --parent DEMO-2
```

## duplicate

```text
rs-tickets duplicate <KEY> [--summary <SUMMARY>] [--parent <KEY> | --no-parent]
                     [--start <DATE>] [--due <DATE>] [--link]
```

元課題と同じプロジェクトに課題を1件作成します．種類，件名，親，優先度，ポイント，ラベル，説明を引き継ぎ，説明の本文はそのまま写します．件名を変えるには `--summary`，親を変えるには `--parent` または `--no-parent` を指定します．旧キーや `work:DEMO-2` のような台帳名付きキーも使えます．完了済み・アーカイブ済みの課題も複製できます．

新しい課題はカテゴリ `new` の最初のステータスで始まります．コメント，リンク，スプリントへの割り当て，子課題，履歴，完了日時，アーカイブ日時は引き継ぎません．サブタスクのスプリント表示は親に従います．開始日と期限は `--start` と `--due` で指定した場合だけ入ります．必須項目が足りない場合は `create` と同じ `missing_fields` エラーになり，課題番号は消費しません．

`--link` を指定すると，新しい課題から元課題へ `clones` リンクを張ります．課題作成，ラベルの追加，オプションのリンク追加をまとめて `duplicate` 操作1件として記録します．`--json` は新しい課題を `rs-tickets.issue/v1` で返します．

## show

課題を1件表示します．

```text
rs-tickets show <KEY> [--comments] [--history]
```

`--comments` はコメントを古い順に加えます．`--history` は，時刻・actor・種類・項目・変更前後の値からなる変更履歴を加えます．

```sh
rs-tickets show DEMO-4 --comments --history
rs-tickets --json show DEMO-4
```

## edit

課題の項目を変更します．指定したオプションの項目だけが変わります．

```text
rs-tickets edit <KEY> [--summary <TEXT>] [--type <ISSUE_TYPE>]
                [--parent <KEY> | --no-parent] [--priority <P> | --clear-priority]
                [--start <DATE> | --clear-start] [--due <DATE> | --clear-due]
                [--points <N> | --clear-points] [--add-label <L>]... [--remove-label <L>]...
                [--description <TEXT> | --description-file <PATH>] [--if-version <N>]
```

- `--type` で変えられるのは，`Epic` から `THEME` のように，同じ階層レベルの種類だけです．
- 変更後の開始日と期限は，組として検査します．
- 何も変わらない編集は `No changes` と表示し，version を増やしません．
- `--if-version` で楽観的ロックを使います（競合時は終了コード2）．

```sh
rs-tickets edit DEMO-4 --summary "Set up hosting and DNS" --add-label infra --clear-points
rs-tickets edit DEMO-4 --priority Low --if-version 2
rs-tickets edit DEMO-4 --description-file note.md
```

## transitions

課題が移れるステータスを，カテゴリと遷移名とともに表示します．

```text
rs-tickets transitions <KEY>
```

```console
$ rs-tickets transitions DEMO-2
DEMO-2  In Progress
Transitions:
Statuses | Category | Name
To Do    | new      | -
Done     | done     | -
```

## transition

課題を別のステータスへ移します．

```text
rs-tickets transition <KEY> <STATUS> [--if-version <N>] [--yes]
```

プロジェクトのワークフローの規則に従います．現在と同じステータスを指定すると `No changes` と表示します．

**子孫課題の一括完了．** 課題を `done` 以外のステータスからカテゴリ `done` のステータスへ移すとき，未完了の子孫課題（子・孫と続く課題のうち，ステータスがカテゴリ `done` でないもの）をすべて，同じトランザクションで同じステータスへ移します．そのどれか1件でも拒否されれば，何も変更しません．完了にしたキーは標準エラー出力に並べます．標準出力は，`--json` の場合に指定した課題自身の JSON を書くことも含めて，変わりません．`--if-version` は指定した課題だけに適用します．

```console
$ rs-tickets transition DEMO-1 Done --yes
completed 3 unfinished child issues of DEMO-1 (DEMO-2, DEMO-3, DEMO-4)
DEMO-1: To Do → Done
```

課題を未完了に戻しても，子孫課題は戻りません．

**開始日．** [`transition.set_start_date`](configuration.ja.md#transition) を `true` にすると (既定は `false`)，課題を進行中のステータスへ移すときに，同じ変更の中で開始日を今日にします．今日が期限より後なら開始日は変えません．その場合も課題は移り，終了コードは 0 で，標準エラー出力に警告を書きます．

## comment

コメントを追加します．`--body` と `--body-file` のどちらか一方が必要です．

```text
rs-tickets comment <KEY> (--body <TEXT> | --body-file <PATH>)
```

```sh
rs-tickets comment DEMO-4 --body "DNS records are ready."
printf 'Checked with the registrar.\n' | rs-tickets comment DEMO-4 --body-file -
```

## link と unlink

2件の課題の間のリンクを追加・削除します．リンクの種類をちょうど1つ指定します．

```text
rs-tickets link   (--relates | --blocks | --duplicates | --clones) <KEY> <OTHER>
rs-tickets unlink (--relates | --blocks | --duplicates | --clones) <KEY> <OTHER>
```

リンクは「`KEY` blocks `OTHER`」と読みます．`OTHER` 側には逆向きの表現（「is blocked by」）が表示されます．課題を自分自身にリンクすることはできません．既にあるリンクの追加や，無いリンクの削除は何も変えません．

```sh
rs-tickets link DEMO-4 --blocks DEMO-2
rs-tickets unlink DEMO-4 --blocks DEMO-2
```

## list

検索条件に合う課題を一覧します．

```text
rs-tickets list [--jql <QUERY>] [--view <NAME> [--project <PROJECT>]] [--tree] [--limit <N>] [--include-archived] [--all-stores]
```

- `--jql` を省くと，すべての課題をキー順に一覧します．
- `--tree` は結果を最上位の課題ごとにまとめ，エピック・タスク・サブタスクの順に並べます．合致した課題を配置するために必要でも，自身は条件に合わない親は，文脈として表示しますが数えません．
- `--limit` は課題の件数の上限です．JSON の `total` は上限に関係なく合致した件数を数えます．
- アーカイブ済みの課題は，`--include-archived` を付けない限り除外します．課題がアーカイブ済みになるのは Jira の取り込みによってだけです．
- `--view NAME` は保存ビューを適用します．`--project` を省く場合，その名前は全プロジェクトで一意でなければなりません．`--jql` も指定すると，その絞り込みをビューへ `AND` で加えます．保存済みの並び順が優先されます．
- `--all-stores` は，登録済みのすべての台帳の課題を，台帳名付きのキーで一覧します．一覧を合わせてから `--limit` を適用します．JSON では各課題に `store` 欄が付きます．`--db`・`--store` とは併用できません．[台帳をまたいで読む](sync.ja.md#台帳をまたいで読む)を参照してください．

```sh
rs-tickets list --jql "project = DEMO AND statusCategory != Done ORDER BY due"
rs-tickets list --tree --jql "sprint in openSprints()"
rs-tickets --json list --jql "type = Task" --limit 1
```

## view

プロジェクトごとの課題一覧の状態を保存・管理します．

```text
rs-tickets view list --project <PROJECT>
rs-tickets view show --project <PROJECT> <NAME>
rs-tickets view save --project <PROJECT> <NAME> --jql <QUERY> [--sort <KEY[:asc|desc]>] [--show-done] [--backlog] [--yes]
rs-tickets view rename --project <PROJECT> <OLD> <NEW>
rs-tickets view delete --project <PROJECT> <NAME> [--yes]
```

`save` は，空のフィルタと `--jql` の検索条件を持つ版1の定義を作ります．並び順のキーは `due`，`start`，`priority`，`status`，`issuetype`，`updated`，`created`，`key`，`summary` です．向きを省くと，そのキーに対する TUI の既定値を使います．同名のビューを上書きするには `--yes` が必要です．`delete` は `--yes` を付けないと削除予定の定義を表示するだけで，変更しません．保存・上書き・名前変更・削除は，それぞれ1個の操作として `--actor` を記録します．保存された種類名・ステータス名・優先度名が無くなっている場合は，警告を表示してその値を除きます．種類の旧名は alias から解決し，優先度名は大文字小文字を区別せずにプロジェクトの表記へ解決します．

```sh
rs-tickets view save --project DEMO "緊急バックログ" --jql 'priority in (Highest, High)' --sort priority:desc --backlog
rs-tickets list --view "緊急バックログ" --project DEMO
```

## stats

検索条件に合う課題を数えます．

```text
rs-tickets stats [--jql <QUERY>] [--all-stores]
```

合致した課題の件数をステータスのカテゴリごとに表示します（`by_category`）．残りの2つの件数は，階層レベル1より下（タスク・バグ・サブタスク）の未完了の課題だけを対象にします．`pinned_open` は固定表示のステータスにあるもの，`due_open` は期限切れか今日が期限のものを数えます．`--all-stores` を付けると，台帳ごとの件数と合計を表示します（JSON では `rs-tickets.stats-all-stores/v1`）．

```sh
rs-tickets stats --jql "project = DEMO"
```

## pick

キーの先頭部分や件名の文字列で，課題をすばやく探します．

```text
rs-tickets pick <TEXT> [--limit <N>] [--all-stores]
```

キー（または旧キー）が `TEXT` で始まる課題と，件名に `TEXT` を含む課題を，大文字小文字を区別せずに探します．未完了の課題を先に，次に更新の新しい順に並べます．既定の上限は20件です．アーカイブ済みの課題は除外します．`--all-stores` は登録済みのすべての台帳を探し，キーに台帳名を付けて表示します．

```sh
rs-tickets pick DEMO-
rs-tickets pick host --limit 5
```

## recur

繰り返し規則を一度登録し，毎日のジョブで作成対象の課題を生成します．

```text
rs-tickets recur add --project <PROJECT> <NAME> --summary <TEMPLATE> --type <TYPE>
  [--parent <KEY>] [--priority <P>] [--label <L>]...
  [--description <TEXT> | --description-file <PATH>] [--points <N>]
  --every <daily|weekly|monthly> [--interval <N>] [--weekday <mon..sun>]
  [--month-day <1..31>] [--duration <DAYS>] --from <DATE>
  [--until <DATE>] [--horizon <DAYS>]
rs-tickets recur list [--project <PROJECT>]
rs-tickets recur show --project <PROJECT> <NAME>
rs-tickets recur edit --project <PROJECT> <NAME> [add と対応するオプション]
rs-tickets recur pause|resume --project <PROJECT> <NAME>
rs-tickets recur remove --project <PROJECT> <NAME> [--yes]
rs-tickets recur run [--today <DATE>] [--dry-run] [--project <PROJECT>] [--rule <NAME>]
```

日次は `--from` から `--interval` 日ごとです．週次は `--weekday` の曜日を使い，`--from` を含む週から interval 週ごとに数えます．`--weekday` を省くと `--from` の曜日です．月次は `--month-day` が必要で，その日が存在しない月では月末日に丸めます．既定の期間は日次が1日，週次が7日，月次が最初の月の日数です．決まった値をルールへ保存し，`--duration` で上書きできます．期限は両端を含み，`due = start + duration - 1` です．

`--horizon` の既定値は14日です．`run` は `today + horizon` までの未記録の回を，`--from` と `--until` の範囲内で作ります．期限が今日より前の回は，occurrence 行を記録せずに飛ばします．その回は後の実行でもさらに古くなるため，作られません．作成済みの occurrence 行は重複防止の記録として残るので，課題を削除または完了しても再作成しません．1回の run が作った課題と occurrence 行は，1個の操作として記録します．`--dry-run` は同じ予定を表示し，DB を変更しません．

要約と説明のテンプレートでは，`{n}`，`{n:02}` のようなゼロ埋め連番，`{week}`，`{year}`，`{date}`，`{start}`，`{due}`，`{month}` を使えます．week は2桁の ISO 週です．週次の year は ISO 週基準年，それ以外は暦年です．`{{` と `}}` は波括弧そのものになります．未知のプレースホルダーや対応しない波括弧は，`add` と `edit` の時点で拒否します．

`list` は予定・次の回・一時停止状態を表示します．`show` は次の5回の日付と描画済み要約も表示します．`edit` は将来の生成だけに作用し，既存課題を変えません．`remove` は既存課題を残し，`--yes` が無ければ何も変更しません．add，edit，pause，resume，remove，課題を作った run は操作ログへ記録します．

```sh
rs-tickets recur add --project DEMO weekly-study \
  --summary '[W{n:02}] Study {week}' --type Task --every weekly \
  --weekday mon --duration 7 --from 2026-12-07 --horizon 14
rs-tickets recur run --dry-run
rs-tickets recur run
```

## sprint

スプリントを管理します．スプリントの ID は，すべてのプロジェクトで共通の番号です．

```text
rs-tickets sprint list --project <PROJECT> [--state <future|active|closed>]...
rs-tickets sprint show <ID> [--issues]
rs-tickets sprint create --project <PROJECT> [--name <NAME>] [--start <DATE>] [--end <DATE>] [--goal <TEXT>]
rs-tickets sprint edit <ID> [--name <NAME>] [--start <DATE> | --clear-start] [--end <DATE> | --clear-end] [--goal <TEXT>]
rs-tickets sprint start <ID>
rs-tickets sprint complete <ID> --carry-over <new|backlog|SPRINT_ID>
rs-tickets sprint delete <ID> [--yes]
rs-tickets sprint add <ID> <KEY>...
rs-tickets sprint remove <KEY>...
rs-tickets sprint burndown <ID>
```

スプリントの状態は `future`，`active`，`closed` のどれかです．1つのプロジェクトで `active` にできるスプリントは1つまでです．`future` にも `active` にもどのスプリントにも入っていない課題は，バックログにあります．

- **list** は，進行中のスプリント，開始日順の予定のスプリント，新しい順の終了したスプリントの順に表示します．`--state` は繰り返せます．
- **show** はスプリントを表示します．`--issues` でそのレベル0の課題を加えます．`days_left` は進行中のスプリントにだけ出ます．
- **create** は `future` のスプリントを作ります．既定値は次のとおりです．開始日は今日，またはプロジェクトの予定・進行中のスプリントで最も遅い終了日の翌日のうち遅いほう．終了日は開始日の6日後．名前は `Sprint-<開始日の ISO 週番号>`．
- **edit** は `future` または `active` のスプリントを変更します．終了したスプリントは編集できません．
- **start** は `future` のスプリントを `active` にします．プロジェクトに既に `active` のスプリントがあると失敗します．開始日の無いスプリントには今日を設定します．
- **complete** は `active` のスプリントを終了します．カテゴリ `done` でない課題はスプリントから出ます．`--carry-over backlog` はそれらをバックログに戻し，`--carry-over <ID>` は同じプロジェクトの別の `future` のスプリントへ移します．完了した課題は終了したスプリントに記録されたまま残ります（課題の JSON の `closed_sprints` を参照）．すべて1つのトランザクションで行い，移し先が不正なら何も変更しません．`--carry-over new` は次の予定スプリントを同じトランザクションで作り，未完了課題を移します．開始日は前の終了日の翌日です．終了日が無いか，翌日からの 7 日間が今日より前に終わる場合は，今日から 7 日間にします．名前は開始日の ISO 週番号（`Sprint-<週番号>`）です．
- **delete** は `future` または `active` のスプリントを削除し，その課題をバックログに戻します．終了したスプリントは，`--yes` の有無にかかわらず最初に断ります．それ以外で `--yes` が無ければ，戻る課題の件数を表示して終了コード1で終わります．
- **add** は，スプリントと同じプロジェクトのレベル0の課題を，`future` または `active` のスプリントに入れます．必要なら別の開いたスプリントから移します．エピックとサブタスクはコード `hierarchy` で拒否します．
- **remove** はレベル0の課題を，開いたスプリントからバックログへ戻します．
- **burndown** は，スプリントの各日（今日まで）について，全体・完了・残りの件数と，追加・除外された件数を復元します．スプリントには開始日が必要です．

```sh
rs-tickets sprint create --project DEMO
rs-tickets sprint create --project DEMO --name "Polish" --start 2026-12-14 --end 2026-12-20 --goal "Fix rough edges"
rs-tickets sprint add 1 DEMO-5 DEMO-6 DEMO-7
rs-tickets sprint start 1
rs-tickets sprint show 1 --issues
rs-tickets sprint complete 1 --carry-over 2
rs-tickets sprint remove DEMO-7
rs-tickets sprint delete 2 --yes
```

### 複数の台帳のスプリントを組にする

番号は台帳内の番号です．組の操作では `<台帳名>:<番号>` で指定します．

```text
rs-tickets sprint create --stores personal:TASK,work:WORK [--name NAME] [--start DATE] [--end DATE]
rs-tickets sprint link personal:3 work:8
rs-tickets sprint link personal:3 --create work:WORK
rs-tickets sprint unlink personal:3 [--force]
rs-tickets sprint groups [--all]
rs-tickets sprint start personal:3 --linked
rs-tickets sprint edit personal:3 --linked [--name NAME] [--start DATE | --clear-start] [--end DATE | --clear-end]
rs-tickets sprint complete personal:3 --linked --carry-over <new|backlog|ID>
rs-tickets sprint delete personal:3 --linked [--yes]
```

- `create --stores` は各台帳に同じ名前と期間の予定スプリントを作ります．プロジェクトを 1 つだけ持つ台帳は `:PROJECT` を省略できます．開始日を省略すると，各プロジェクトで単独作成した場合の開始日のうち最も遅い日を使います．`--project` は単独作成で使います．
- `link` は既存の 2 本を組にします．別の組に属するスプリントは指定できません．期間の食い違いは表示し，日付はそのままです．`link --create` は指定した台帳に名前と期間を写し，予定のスプリントを作ります．`unlink` は指定した側を組から外し，スプリント自体は残します．側が 2 つ未満になった組は消します．
- `groups` は各側の番号・名前・期間・状態と，項目の食い違いを表示します．すべての側が終了した組は `--all` で表示します．台帳の登録が無い，開けない，またはスプリントが消された側は「利用できない」と出ます．別の台帳に同じ開始日と終了日の未終了・未登録のスプリントがあれば候補として表示し，組にするには `link` を実行します．
- `--linked` は組の各側で実行します．省略すると指定した台帳だけを変更し，スプリントが組に属していれば標準エラーに「ほかの側は変えていない」と出ます．組の開始は進行中と終了済みの側を飛ばし，組の終了は未終了の側を進めます．
- ゴールは台帳ごとに `sprint edit` で設定します．`--stores` や `edit --linked` と `--goal` は併用できません．組で共有されるスプリントの項目は，明示的に複数台帳を指定した操作での名前と期間です．各台帳の DB・操作ログ・コミットはその台帳のデータだけを扱います．組の記録と作成予定は手元の `stores.toml` と同じ場所にある `sprint-groups.toml` に置きます．
- `complete --linked --carry-over new` は組の最も遅い終了日をもとに次の期間を一度だけ決め，各台帳に作って組にします．`--carry-over <ID>` は，指定したスプリントの組に移し元の全台帳の側がある場合に使えます．番号だけなら移し元として指定した台帳の番号です．`<台帳名>:<番号>` でも指定できます．課題は元の台帳内で移します．すでに終了した側の課題移動はやり直しません．
- `delete --linked` は `--yes` が無ければ台帳ごとの課題件数を表示し，終了コード 1 を返します．

変更前に各側を検査します．検査が通った後に書き込みに失敗した場合，成功した側はそのまま残り，失敗した側と理由を表示して終了コード 1 を返します．同じコマンドを再実行すると，済んだ側を飛ばして残りを処理します．作成途中であれば，記録済みの UID・名前・期間を使って再開します．`create --stores` で作成済みの組を再利用するのは，同じ `--start` を明示して同じ内容で実行し，全側のスプリントが残っている場合です．作成途中の組は，同じ操作をやり直すか，`unlink --force` で作成予定を取り消せます．強制解除では，スプリントが無い側や台帳を確認できない側も組から外します．作成済みのスプリントは残ります．`--json` の形式は [JSON ガイド](json.ja.md#スプリントの組) を参照してください．

## export

すべての表を JSON Lines で書き出します．表ごとに1ファイルと，`manifest.json` を作ります．

```text
rs-tickets export --format jsonl --out <DIR>
```

出力は決定的です．同じ DB からは常に同じバイト列が得られます．

```sh
rs-tickets export --format jsonl --out export
```

## restore

書き出したデータを空の DB へ読み込みます．

```text
rs-tickets restore <DIRECTORY>
```

読み込み先の DB に利用者のデータがあってはいけません．あれば `restore requires an empty database` で失敗します．`restore` は操作ログを通さずに書くため，台帳では使えません．`--db` で単一ファイルへ読み込んでください．

```sh
rs-tickets --db restored.db restore export
```

## backup

日付付きのオンラインバックアップと JSON Lines の書き出しを作り，世代を整理します．

```text
rs-tickets backup [--dir <DIR>]
```

実行するたびに `tickets-YYYYMMDD.db` と `jsonl-YYYYMMDD/` をディレクトリに書き，同じ日のものは置き換えます．`--dir` を省くと，台帳ではその `local/backups/` を，単一ファイルでは（`--db` がどこを指していても）OS ごとのデータディレクトリにある `backups/` を使います．世代の整理では，直近14日分の日付と，直近12か月それぞれの最初の日付を残し，これらの名前のファイルだけを削除します．`config.toml` に設定したミラーにも写しを置きます．[設定](configuration.ja.md#backup)を参照してください．台帳ではミラーをその `local/config.toml` から読みます．ファイル名に台帳の名前は入らないので，各台帳のミラーは台帳ごとに別のディレクトリを指すようにしてください．

```sh
rs-tickets --json backup --dir backups
```

## import

ファイルや台帳の inbox から課題を作る，Jira Cloud から課題を取得して変換する，または Jira と件数を比べます．

```text
rs-tickets import file <PATH|-> [--format <FORMAT>] [--project <KEY>] [--parent <KEY>] [--default-type <TYPE>]
                       [--default-due <DATE>] [--default-start <DATE>] [--default-priority <NAME>]
                       [--default-points <N>] [--default-description <TEXT>] [--default-label <LABEL>]... [--dry-run]
rs-tickets import inbox [import file と同じ既定値の引数] [--dry-run]
rs-tickets import formats [<FORMAT>]
rs-tickets import jira --site <SITE> --project <PROJECT> [--phase <fetch|convert|all>] [--since <RFC3339>]
                       [--start-field <ID>] [--sprint-field <ID>] [--points-field <ID>] [--dry-run]
rs-tickets import verify --site <SITE> --project <PROJECT>
```

`import file` は CSV・JSON・JSONL・TOML・YAML を読み，すべてのレコードを検査して，すべての課題を 1 回の書き込みで作るか，1 件も作らないかのどちらかになります．`import inbox` は，台帳の `inbox/` にコミットされたファイルを取り込んで削除します．remote のある台帳が必要です．`import formats` は，形式ごとの欄と例を表示します．DB は開きません．`import file` と `import inbox` は台帳でも使えます．レコード・既定値・形式・inbox は [課題ファイルの取り込み](import.ja.md#課題ファイルの取り込み)で説明します．

Jira については，認証情報，取得と変換の段階，競合の扱い，検証を [Jira の取り込み](import.ja.md#jira-の取り込み)で説明します．Jira のネットワーク機能は既定では無効です．`cargo install rs-tickets --features jira-import` で有効にしてください．フィーチャーが無くてもコマンドは存在し，`--phase convert` は取得済みデータを変換できます．fetch，`--phase all`，verify はインストール方法を表示します．`import jira` は台帳では使えません（`--phase convert --dry-run` を除く）．`--db` で単一ファイルへ取り込んでください．

## snapshot

ダッシュボード用スナップショット（`rs-tickets.snapshot/v1`）を書き出します．

```text
rs-tickets snapshot [--out <PATH>]
```

`--out` を省くと，`config.toml`（台帳ではその `local/config.toml`）の `[snapshot] path` を使います．どちらも無ければ失敗します．台帳から書き出したスナップショットは，`store` に台帳の名前を記録します．同じディレクトリの一時ファイルへ書いてから名前を付け替えます．ディレクトリは既に存在している必要があります．

```sh
rs-tickets snapshot --out snap.json
```

## doctor

スキーマのバージョン，SQLite の整合性，外部キーを検査します．

```text
rs-tickets doctor
```

```console
$ rs-tickets doctor
database: demo.db
schema version: 2
integrity: ok
foreign key violations: 0
```

プログラムより古いスキーマの DB を開くと，DB と同じディレクトリの `backups/pre-migrate-v<N>-<時刻>.db` に写しを書いてから移行します．新しいスキーマの DB は開きません．該当するものがあれば，`doctor` は，再適用で失敗して隔離された操作ログの操作と，一意であるべきなのに重複している番号や名前（振り直しを待つ間，2 つの課題が同じ番号を持つ場合など）も報告します．

## tui

対話的な画面を開きます．

```text
rs-tickets tui [--jql <QUERY>] [--graphics <auto|kitty|sixel|iterm2|off>]
```

[TUI ガイド](tui.ja.md)を参照してください．

## render

TUI を開かずに，図を PNG ファイルへ書き出します．

```text
rs-tickets render wbs --out <PATH> [--jql <QUERY>] [--from <DATE> --to <DATE> | --all] [--width <PX>]
rs-tickets render burndown <SPRINT_ID> --out <PATH> [--width <PX>]
```

- `render wbs` は，検索条件に合う課題のガントチャートを，WBS 画面と同じ番号を付けて描きます．期間は `--from` と `--to`（両方とも必要），`--all` なら日付を持つ全範囲に前後7日の余白を付けたもの，既定では今日の前後90日です．既定の幅は1200．
- `render burndown` は1つのスプリントのバーンダウンを描きます．既定の幅は960．
- 文字のフォントは `[render] font`，未設定なら OS ごとの候補を順に使います（[設定](configuration.ja.md#render)を参照）．設定したパスを使えない場合は，既定候補へ切り替えずエラーになります．既定候補をどれも使えない場合は，確認した全パスと `[render] font` の設定方法を示します．
- これらのコマンドは，`--json` を付けても普通の文章を出力します．

```sh
rs-tickets render wbs --out charts/wbs.png --jql "project = DEMO" --all --width 1200
rs-tickets render burndown 1 --out charts/burndown.png
```

## store

台帳を作る・取ってくる・管理します．

```text
rs-tickets store init <NAME> [--from <DB>] [--remote <URL>]
rs-tickets store clone <NAME> <URL>
rs-tickets store list
rs-tickets store default <NAME>
rs-tickets store remove <NAME>
rs-tickets store which
```

| サブコマンド | 働き |
|---|---|
| `init` | `<データディレクトリ>/stores/<NAME>` に git リポジトリとして台帳を作り，登録します．`--from` は既存の DB（読むだけ）の全状態を台帳の genesis にします．`--remote` は `origin` を登録して最初の commit を push します． |
| `clone` | 台帳を remote から clone し，DB を作って登録します．git が必要です． |
| `list` | 登録済みの台帳を一覧します．現在のディレクトリで使われる台帳に `*` を付け，その決まり方を示します． |
| `default` | 登録済みの台帳を既定にします． |
| `remove` | 台帳を `stores.toml` から外します．ディレクトリは残します． |
| `which` | 現在のディレクトリで選ばれる台帳またはファイルと，その理由を表示します．DB は開きません． |

名前は `[a-z][a-z0-9-]*` に限ります．`init` と `clone` は既定を変えません．詳しい説明と移行の手順は[台帳と git 同期](sync.ja.md)にあります．

```sh
rs-tickets store init personal --from ~/.local/share/rs-tickets/tickets.db --remote git@github.com:me/tickets.git
rs-tickets store default personal
rs-tickets store which
```

## sync

現在の台帳を git で同期する，またはその DB を検査・再構築します．

```text
rs-tickets sync
rs-tickets sync status
rs-tickets sync verify
rs-tickets sync rebuild
```

| サブコマンド | 働き |
|---|---|
| （なし） | fetch したコミットを検査し，残った書き込みを commit してから merge し，他のマシンの操作を反映し，このマシンが受け持つ振り直しを行い，push します．push は fetch からやり直して 3 回まで試みます．同じ台帳の別の同期が実行中なら `busy` と報告します．remote が無ければ commit だけを行います． |
| `status` | remote，未 push の commit，最後の成功と失敗，最近の振り直し，既知のレプリカを表示します． |
| `verify` | 操作ログから一時 DB を作り直し，手元の DB と比べます．違いがあれば終了コード 1． |
| `rebuild` | 手元の DB を，操作ログから作り直したものに置き換えます．古い DB は `local/backups/` に残します． |

これらのコマンドには台帳が必要です．`--db` と `RS_TICKETS_DB` は同期しない単一ファイルを指します．[同期](sync.ja.md#同期)を参照してください．

```sh
rs-tickets sync
rs-tickets --store work sync status
```

## points

台帳ごとの Point の規則を管理し，親の Point の再計算や，Point の案の確認と適用を行います．

```text
rs-tickets points rules
rs-tickets points rules add [--parent KEY] [--type TYPE] [--summary TEXT] --points N
rs-tickets points rules remove <NUMBER>
rs-tickets points recalc [KEY...] [--project PROJECT] [--apply]
rs-tickets points suggest [KEY...] [--project PROJECT] [--limit N] [--no-estimate] [--yes]
```

`rules` は，規則を適用順に番号・条件・Point とともに表示します．無効な規則には理由を表示します．`add` は条件を少なくとも 1 つ指定し，指定した親キーと種類を確認して規則を末尾に追加します．親を指定した場合は，親のプロジェクトの種類を確認します．`remove` には一覧の番号（1 から始まる）を指定します．規則は台帳の `local/config.toml`，単一ファイルの DB では隣の `config.toml` に保存します．

`recalc` は，階層 0 の親の Point がアーカイブされていない直接の子の合計と異なるとき，現在値と合計を表示します．既定では未完了・未アーカイブの親を対象にします．キーを指定すると，完了・アーカイブ済みの親もそのキーで選べます．`--project` で対象を絞れます．子の Point がすべて空の親は対象外です．`--apply` を付けると，手で付けた値も含めて合計に更新します．`points.sum_children` が `false` でも使えます．

`suggest` は，現在の Point，案の値，出所，題名，理由を表示します．キーを省略すると，未完了・未アーカイブで Point が空の階層 0 以下の課題が対象です．キーを指定すると Point がある課題も選べます．EPIC や THEME など階層 1 以上は対象外で，キーで指定するとエラーになります．`--project` で対象を絞り，`--limit` で対象件数に上限を設けられます．

階層 0 の親には子の合計を優先し，子に Point が無ければ判断なしとします．次に規則を適用し，残りを最大 15 件ずつ外部コマンドに渡します．`--no-estimate` で子の合計と規則だけを使います．外部コマンドの起動時に，送る件数を標準エラーに表示します．`points.suggest.external = false` の台帳は，CLI と TUI の両方で外部送信を禁止できます．課題の題名・説明，親と兄弟の課題の題名は，見積もりを依頼したときだけ，設定した外部コマンド（既定は Claude Code）を通じて外部へ送られます．

標準入力と標準出力がどちらも端末なら，`1,3-5` のような行番号，案をすべて選ぶ `a`，または何も書かずに進む Enter を入力できます．パイプ・リダイレクトや `--json` では，`--yes` を付けた場合に限り書き込みます．`--yes` が適用するのは Point が空だった課題の案だけです．案を作った後で変わった課題は飛ばし，残りの処理を続けます．見積もりや書き込みに失敗した課題がある場合は，他の結果も表示したうえで終了コードを非 0 にします．

どのサブコマンドでも `--json` を使えます．自動適用の条件は [Point の設定](configuration.ja.md#points) を参照してください．

## config

現在の台帳または単一ファイルの設定ファイルの設定を読む・変えます．

```text
rs-tickets config get <KEY>
rs-tickets config set <KEY> <VALUE>
rs-tickets config unset <KEY>
rs-tickets --store work config set --ledger create.default_due none
```

キーは `snapshot.path`，文書に載せた `sync.*`，`tui.footer`，`tui.layout`，`create.default_start`，`create.default_due`，`create.templates.<TYPE>`，`transition.set_start_date`，`points.sum_children`，および `points.suggest` の `external`・`model`・`command`・`guide_file`・`guide_heading`・`timeout_seconds` です．Start は `today`，`+Nd`，`none`，Due は `+Nd`，`none`，`transition.set_start_date`，`points.sum_children`，`points.suggest.external` は `true`，`false` を受け付けます．`sync.*` は台帳にだけあります．台帳で上書きできる起票設定，`transition.*`，Point の設定は項目ごとに この台帳 → 共有 → 組み込み既定 の順で解決します．`--ledger` の無いこれらの `set` と `unset` は共有側のデータディレクトリにある `config.toml` を書き，`get` は有効な設定値と出所ファイルを返します．`--ledger` は台帳の `create.*`・`transition.*`・`points.sum_children` に加え，`points.suggest.external`・`model`・`timeout_seconds` で使えます．`command`・`guide_file`・`guide_heading` は共有の設定に書きます．これらのキーの古い値を台帳から削除するには `config unset --ledger` を使います．台帳側の空テンプレートは共有テンプレートを打ち消します．[`rs-tickets config`](configuration.ja.md#rs-tickets-config)を参照してください．

```sh
rs-tickets config set snapshot.path ~/dashboard/rs-tickets.snapshot.json
rs-tickets --store work config set sync.auto false
rs-tickets config get sync.tui_fetch_minutes
rs-tickets config set tui.footer compact
rs-tickets config set create.default_start today
rs-tickets config set transition.set_start_date true
rs-tickets config set create.templates.Task "## 背景"
rs-tickets --store work config set --ledger create.templates.Task ""
```

## スプリント velocity

`rs-tickets sprint velocity --project DEMO --last 6` は closed スプリントの完了ポイントと件数を表示します．機械向け出力にはグローバルの `--json` を付けます．`--last` の既定値は 6 で，平均は利用可能な直近 3 スプリントから計算します．

## Obsidian ノート

`rs-tickets notes DEMO-12` は紐づくノートを表示します．`rs-tickets open DEMO-12 [N]` は 1 始まりの番号でノートを開き，省略時は 1 件目です．`--print` を付けると，アプリを起動せず URI だけを表示します．
