[English](query.md) | **日本語**

# 検索言語

`list --jql`，`stats --jql`，`render wbs --jql`，`tui --jql`，`[tui] default_jql`，TUI の検索欄は，すべて同じ検索言語を受け付けます．これは Jira の JQL の部分集合です．値は常にバインド変数として SQLite に渡すため，検索条件で SQL 文そのものを変えることはできません．

```sh
rs-tickets list --jql 'project = DEMO AND statusCategory != Done ORDER BY due ASC, priority DESC'
```

空の検索条件はすべての課題に合致し，キー順に並びます．

## 例に使うデータ

以下の例は，今日を 2026-12-07 として，次のデータに対して実行したものです．

| キー | 種類 | 親 | ステータス | 優先度 | ラベル | 開始日 | 期限 | スプリント |
|---|---|---|---|---|---|---|---|---|
| DEMO-1 | Epic | — | To Do | — | — | — | — | — |
| DEMO-2 | Task | DEMO-1 | In Progress | High | web | — | 2026-12-20 | Sprint-50（進行中） |
| DEMO-3 | Subtask | DEMO-2 | To Do | — | — | — | — | （DEMO-2 に従う） |
| DEMO-4 | Task | DEMO-1 | Done | — | infra | 2026-12-01 | 2026-12-04 | Sprint-49（終了） |
| DEMO-5 | Bug | — | To Do | Highest | web, urgent | — | — | Sprint-51（予定） |
| DEMO-6 | Task | — | To Do | Low | — | — | 2026-12-10 | Sprint-50（進行中） |

DEMO-4 には説明「Use the staging bucket first.」とコメント「Checked with the registrar.」があります．DEMO-6 は Sprint-49 に入っていましたが，そのスプリントの終了時にバックログへ戻り，その後 Sprint-50 に入りました．

## 構文

```text
query   := [ condition ] [ ORDER BY order { , order } ]
condition := term { OR term }
term      := factor { AND factor }
factor    := NOT factor | ( condition ) | clause
clause    := field operator value
           | field [NOT] IN ( value { , value } )
           | field [NOT] IN function()
           | field IS [NOT] EMPTY
order     := field [ ASC | DESC ]
```

- `AND` は `OR` より強く結び付きます．まとめるには括弧を使います．
- `NOT` は直後の要素を否定します．
- キーワード（`AND`，`OR`，`NOT`，`IN`，`IS`，`EMPTY`，`NULL`，`ORDER BY`，`ASC`，`DESC`），項目名，関数名は，大文字小文字を区別しません．

```text
type = Task AND (priority = High OR due < 2026-12-15)     → DEMO-2, DEMO-4, DEMO-6
type = Task AND priority = High OR type = Bug             → DEMO-2, DEMO-5
NOT statusCategory = Done                                 → DEMO-1, DEMO-2, DEMO-3, DEMO-5, DEMO-6
not type = Epic and priority is empty                     → DEMO-3, DEMO-4
```

## 値

- 引用符の無い語は，空白または `( ) , = ! < > ~ ' "` のどれかが現れるまで続きます．`タスク` のような ASCII 以外の文字も使えます．
- 空白やこれらの文字を含む値は，`"` か `'` で囲みます．引用符の中で使えるエスケープは `\\`，`\"`，`\'` だけです．
- `IN` には，括弧で囲んだカンマ区切りの並びを渡します．例外は関数1つだけの場合で，`sprint in openSprints()` と書けます．
- `IS EMPTY` と `IS NULL` は同じ意味です．`IS NOT EMPTY` はその否定です．
- `priority = Urgent` のように何も指さない値はエラーにならず，何にも合致しません．

```text
status = "In Progress"                 → DEMO-2
summary ~ "say \"hi\""                 → （該当なし）
summary ~ 'FAQ'                        → DEMO-6
```

引用符の無い `status = In Progress` は，条件の後に `Progress` が余るため，検索条件の誤りになります．

## 項目

| 項目 | 別名 | 演算子 | `IN` | `IS EMPTY` |
|---|---|---|:---:|:---:|
| `project` | | `=` `!=` | 可 | 不可 |
| `key` | `issuekey`，`id` | `=` `!=` `>` `>=` `<` `<=` | 可 | 不可 |
| `type` | `issuetype` | `=` `!=` | 可 | 不可 |
| `hierarchy` | `issuetype.hierarchyLevel` | `=` `!=` `>` `>=` `<` `<=` | 不可 | 不可 |
| `status` | | `=` `!=` | 可 | 不可 |
| `statusCategory` | `category` | `=` `!=` | 可 | 不可 |
| `priority` | | `=` `!=` | 可 | 可 |
| `labels` | `label` | `=` `!=` | 可 | 可 |
| `parent` | | `=` `!=` | 可 | 可 |
| `sprint` | | `=` `!=` | 可 | 可 |
| `due` | `duedate` | `=` `!=` `>` `>=` `<` `<=` | 不可 | 可 |
| `start` | `startdate` | `=` `!=` `>` `>=` `<` `<=` | 不可 | 可 |
| `created` | | `=` `!=` `>` `>=` `<` `<=` | 不可 | 不可 |
| `updated` | | `=` `!=` `>` `>=` `<` `<=` | 不可 | 不可 |
| `resolved` | `resolutiondate` | `=` `!=` `>` `>=` `<` `<=` | 不可 | 可 |
| `summary` | | `~` `!~` | 不可 | 不可 |
| `description` | | `~` `!~` | 不可 | 不可 |
| `comment` | | `~` `!~` | 不可 | 不可 |
| `text` | | `~` | 不可 | 不可 |

項目が受け付けない演算子を使うと検索条件の誤りになり，その項目で使える演算子がメッセージに示されます．

### 空の値と `!=`

`priority`，`parent`，`due`，`start`，`resolved` では，`=`，`!=`，`<` などの比較は，その項目が空の課題には決して合致しません．特に `!=` は空の値を含みません．

```text
priority != High        → DEMO-5, DEMO-6          （DEMO-1, DEMO-3, DEMO-4 は優先度が無い）
parent != DEMO-1        → DEMO-3
due != 2026-12-10       → DEMO-2, DEMO-4
```

空の課題も含めるには `OR 項目 is EMPTY` を加えます．`labels` と `sprint` は集合として扱うため，後で説明します．

### project，key，parent

大文字小文字を区別せずに照合し，`project rename` で残った旧キーも受け付けます．`key` の `<`，`>` などは，同じプロジェクトの中で番号を比べます．

```text
project = DEMO                 → 6件すべて
key in (DEMO-1, DEMO-4)        → DEMO-1, DEMO-4
key >= DEMO-3                  → DEMO-3, DEMO-4, DEMO-5, DEMO-6
parent = DEMO-1                → DEMO-2, DEMO-4
parent is EMPTY                → DEMO-1, DEMO-5, DEMO-6
```

### type と hierarchy

`type` は課題の種類の名前とその別名に，大文字小文字を区別せずに合致します．`hierarchy` は課題の種類の階層レベルを比べます．エピックは `1`，タスクとバグは `0`，サブタスクは `-1` です．

```text
type = Bug                     → DEMO-5
issuetype in (Task, Bug)       → DEMO-2, DEMO-4, DEMO-5, DEMO-6
type = タスク                  → DEMO-2, DEMO-4, DEMO-6
hierarchy >= 0                 → DEMO-1, DEMO-2, DEMO-4, DEMO-5, DEMO-6
```

### status と statusCategory

`status` はステータス名に，大文字小文字を区別せずに合致します．`statusCategory` はステータスのカテゴリに合致し，値は次のように読み替えます．

| 書き方 | カテゴリ |
|---|---|
| `Done`，`done` | `done` |
| `"To Do"`，`todo`，`new` | `new` |
| `"In Progress"`，`indeterminate` | `indeterminate` |

```text
status in ("To Do", "In Progress")     → DEMO-1, DEMO-2, DEMO-3, DEMO-5, DEMO-6
statusCategory = Done                  → DEMO-4
statusCategory != Done                 → DEMO-1, DEMO-2, DEMO-3, DEMO-5, DEMO-6
category in (new, indeterminate)       → DEMO-1, DEMO-2, DEMO-3, DEMO-5, DEMO-6
```

### priority

優先度名はプロジェクトごとの設定リストから取得し，大文字小文字を区別せずに照合します．`必ずやる` のように空白を含まない ASCII 以外の名前は引用符なしで使えます．空白を含む名前は引用符で囲みます．

```text
priority = Highest                     → DEMO-5
priority in (High, Highest)            → DEMO-2, DEMO-5
priority is EMPTY                      → DEMO-1, DEMO-3, DEMO-4
```

`priority` には `<` や `>` を使えません．`IN` か `ORDER BY priority` を使ってください．

### labels

課題はラベルの集合を持ちます．`labels = X` は「ラベル X を持つ」，`labels != X` は「ラベル X を持たない」を意味し，後者にはラベルの無い課題も含まれます．`IN` は「どれかを持つ」，`NOT IN` は「どれも持たない」です．大文字小文字は区別しません．

```text
labels = web                   → DEMO-2, DEMO-5
labels != web                  → DEMO-1, DEMO-3, DEMO-4, DEMO-6
labels in (infra, urgent)      → DEMO-4, DEMO-5
labels is EMPTY                → DEMO-1, DEMO-3, DEMO-6
```

### sprint

スプリントの値には，スプリントの ID か名前（大文字小文字を区別しない）を使います．サブタスクは親のスプリントへの所属で判定します．

- `sprint = X` は，スプリント X に現在記録されている課題に，スプリントの状態にかかわらず合致します．完了した課題は終了したスプリントに記録されたまま残ります．一方，スプリントの終了時に持ち越された課題やバックログに戻った未完了の課題は残りません．
- `sprint in openSprints()` は予定または進行中のスプリントへの所属，`futureSprints()` は予定のスプリント，`closedSprints()` は終了したスプリントへの所属に合致します．1つの並びに関数と値を混ぜられます．
- `sprint is EMPTY` は「予定にも進行中にもどのスプリントにも入っていない」，つまりバックログにあることを意味します．終了したスプリントにだけ記録されている課題も空とみなします．

```text
sprint = 2                     → DEMO-2, DEMO-3, DEMO-6
sprint = "Sprint-49"             → DEMO-4
sprint in openSprints()        → DEMO-2, DEMO-3, DEMO-5, DEMO-6
sprint in futureSprints()      → DEMO-5
sprint in closedSprints()      → DEMO-4
sprint in (2, futureSprints()) → DEMO-2, DEMO-3, DEMO-5, DEMO-6
sprint is EMPTY                → DEMO-1, DEMO-4
```

### 日付: due，start，created，updated，resolved

日付の値は次のどれかです．

| 値 | 意味 |
|---|---|
| `2026-12-10` | 厳密な `YYYY-MM-DD` 形式の日付．引用符は任意． |
| `7d`，`-3d`，`2w`，`-1w`，`0d` | 今日に日数（`d`）または週数（`w`）を足した，または引いた日． |
| `now()` | `created`，`updated`，`resolved` では現在の時刻，`due` と `start` では今日． |
| `startOfDay()` | 今日の始まり． |
| `endOfDay()` | 今日の終わり． |

「今日」はそのマシンのローカル日付です．

`due` と `start` は日付を持つため，上のどの書き方も日付になり，日付として比べます．

`created`，`updated`，`resolved` は時刻を持ちます．日付や相対日付を使う場合，`=` はローカル時刻でのその日1日全体に合致し，`!=` はその日以外に合致します．`<`，`<=`，`>`，`>=` はその日の始まりと比べます．そのため `created > 2026-12-07` には 2026-12-07 中に作られた課題も含まれます．「その日より後」なら `created >= 2026-12-08` と書きます．`endOfDay()` は今日の最後の1ミリ秒です．

```text
due < 2026-12-15               → DEMO-4, DEMO-6
due < 0d                       → DEMO-4                 （ステータスにかかわらず期限切れ）
due <= 7d                      → DEMO-4, DEMO-6
due >= -1w                     → DEMO-2, DEMO-4, DEMO-6
due is EMPTY                   → DEMO-1, DEMO-3, DEMO-5
start = 2026-12-01             → DEMO-4
created = 2026-12-07           → 6件すべて
created >= startOfDay()        → 6件すべて
updated >= -1d                 → 6件すべて
resolved >= -1w                → DEMO-4
```

未完了で期限切れの課題を探すには，`statusCategory != Done` と組み合わせます．

### 文字列: summary，description，comment，text

`~` は大文字小文字を区別しない部分一致，`!~` はその否定です．`text ~` は件名・説明・すべてのコメントを探し，`!~` は使えません．大文字小文字の同一視は ASCII の英字に対して行います．

```text
summary ~ landing              → DEMO-2
summary ~ "landing page"       → DEMO-2
summary !~ write               → DEMO-1, DEMO-3, DEMO-4, DEMO-5
description ~ staging          → DEMO-4
comment ~ registrar            → DEMO-4
text ~ registrar               → DEMO-4
```

## ORDER BY

```text
ORDER BY field [ASC|DESC] { , field [ASC|DESC] }
```

既定は `ASC` です．指定した項目の後には，常にプロジェクトキーと課題番号の順が続きます．

| 項目 | 別名 | 備考 |
|---|---|---|
| `key` | `issuekey`，`id` | プロジェクトキー，次に番号． |
| `due` | `duedate` | 空の値はどちらの向きでも最後． |
| `start` | `startdate` | 空の値はどちらの向きでも最後． |
| `resolved` | `resolutiondate` | 空の値はどちらの向きでも最後． |
| `created`，`updated` | | 時刻． |
| `priority` | | 各課題のプロジェクトにある位置を使う．`DESC` は位置0を先頭にし，`ASC` は逆順．空の値はどちらの向きでも最後． |
| `status` | | カテゴリ（`new`，`indeterminate`，`done`）の順，次にステータスの位置． |
| `summary` | | 大文字小文字を区別しない． |
| `type` | `issuetype` | 種類の名前，大文字小文字を区別しない． |

```text
ORDER BY priority DESC         → DEMO-5, DEMO-2, DEMO-6, DEMO-1, DEMO-3, DEMO-4
ORDER BY due                   → DEMO-4, DEMO-6, DEMO-2, DEMO-1, DEMO-3, DEMO-5
ORDER BY due DESC              → DEMO-2, DEMO-6, DEMO-4, DEMO-1, DEMO-3, DEMO-5
ORDER BY status DESC, key      → DEMO-4, DEMO-2, DEMO-1, DEMO-3, DEMO-5, DEMO-6
```

複数のプロジェクトにまたがる検索や `--all-stores` では，各課題について，そのプロジェクト内の位置を使います．同じ位置は同順位になり，後続の並び項目，プロジェクトキー，課題番号で順序を決めます．

TUI が最初のプロジェクトに使う既定の検索条件は次のとおりです．

```text
project = DEMO AND statusCategory != Done ORDER BY due ASC, priority DESC, created DESC
```

## エラー

誤った検索条件は，コード `query` と終了コード1で終わります．メッセージには，文字位置（0から数える Unicode 文字単位），見つかった文字列，期待したものが示されます．`--json` では同じ値が `details` に入ります．

```console
$ rs-tickets list --jql 'status = In Progress'
query error at character 12: unexpected trailing input; found "Progress", expected end of input
$ rs-tickets --json list --jql 'labels ~ web'
{"code":"query","details":{"expected":"=, !=, IN, NOT IN, or IS EMPTY","found":"~","position":7},"message":"query error at character 7: operator is not valid for field; found \"~\", expected =, !=, IN, NOT IN, or IS EMPTY","schema":"rs-tickets.error/v1"}
```

ほかの誤りの例: 未知の項目（`foo = bar`），`IN` の後の括弧の無い値（`project in DEMO`），不正な日付（`due < 2026-1-5`），使えない場所の関数（`key in openSprints()`），`text !~ x`．
