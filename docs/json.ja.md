[English](json.md) | **日本語**

# JSON 出力契約

この文書は `--json` 出力の正本です．**先頭の表は `tests/all/json_contract.rs` が読みます．** 見出しと3列の Markdown 形式を変えないでください．キーは直列化順にカンマで区切ります．末尾の `?` は，条件に応じて現れるキーです．テストは，必須キーが存在し，文書にないキーが出力されないことを検査します．

各コマンドは，コンパクトな JSON オブジェクト1個と改行を標準出力へ書きます．エラーは標準エラー出力へ書きます．時刻はミリ秒精度の UTC RFC 3339，日付は `YYYY-MM-DD` です．同じ DB と `RS_TICKETS_NOW` では，オブジェクトのキーと配列の順序が安定します．

| Schema | Top-level keys in serialization order | Produced by |
|---|---|---|
| `rs-tickets.issue/v1` | `schema`, `key`, `project`, `seq`, `type`, `hierarchy`, `parent`, `summary`, `description`, `note_links`, `status`, `category`, `pinned`, `priority`, `start`, `due`, `story_points`, `labels`, `links`, `sprint`, `closed_sprints`, `created`, `updated`, `resolved`, `archived`, `version`, `comments?`, `history?` | `create`，`show`，`edit`，`transition`，`comment`，`link`，`unlink` |
| `rs-tickets.list/v1` | `schema`, `query`, `total`, `issues` | `list` |
| `rs-tickets.tree/v1` | `schema`, `query`, `groups` | `list --tree` |
| `rs-tickets.stats/v1` | `schema`, `by_category`, `pinned_open`, `due_open` | `stats` |
| `rs-tickets.pick/v1` | `schema`, `issues` | `pick` |
| `rs-tickets.transitions/v1` | `schema`, `key`, `current`, `available` | `transitions` |
| `rs-tickets.project/v1` | `schema`, `key`, `name`, `next_seq`, `issue_types`, `statuses`, `transitions`, `required_fields` | project の設定コマンド |
| `rs-tickets.project-renamed/v1` | `schema`, `old`, `new`, `name`, `issues`, `sprints`, `comments`, `labels`, `links`, `events` | `project rename --yes` |
| `rs-tickets.sprint/v1` | `schema`, `id`, `project`, `name`, `state`, `start`, `end`, `goal`, `created`, `completed`, `days_left`, `issues?` | sprint の作成・表示・編集・開始・完了・追加 |
| `rs-tickets.sprints/v1` | `schema`, `sprints` | `sprint list` |
| `rs-tickets.burndown/v1` | `schema`, `sprint`, `days` | `sprint burndown` |
| `rs-tickets.snapshot/v1` | `schema`, `generated_at`, `revision`, `today`, `projects`, `issues`, `sprints`, `links`, `views` | `snapshot` と自動スナップショット |
| `rs-tickets.view/v1` | `schema`, `project`, `name`, `definition`, `resulting_jql`, `created`, `updated`, `warnings` | `view save`，`view show`，`view rename` |
| `rs-tickets.views/v1` | `schema`, `views` | `view list` |
| `rs-tickets.view-deleted/v1` | `schema`, `project`, `name`, `definition`, `deleted` | `view delete` |
| `rs-tickets.import-report/v1` | `schema`, `issue_types?`, `categories?`, `sprints?`, `comments?`, `links?`, `lossy_adf?`, `unmapped_priorities?`, `unmapped_link_types?`, `missing_parents?`, `browse_links?`, `local_conflicts?`, `deleted?`, `unchanged?`, `phase?`, `project?` | `import jira` |
| `rs-tickets.import-verify/v1` | `schema`, `project`, `jira_total`, `database_total`, `jira_done`, `database_done`, `matches` | `import verify` |
| `rs-tickets.export/v1` | `schema`, `schema_version`, `tables` | `export`，`restore` |
| `rs-tickets.doctor/v1` | `schema`, `db`, `schema_version`, `integrity`, `foreign_key_violations` | `doctor` |
| `rs-tickets.error/v1` | `schema`, `code`, `message`, `details` | reportable import differences 以外の失敗 |
| `rs-tickets.projects/v1` | `schema`, `projects` | `project list` |
| `rs-tickets.backup/v1` | `schema`, `directory`, `database`, `export`, `skipped_mirrors` | `backup` |
| `rs-tickets.sprint-membership/v1` | `schema`, `removed` | `sprint remove` |
| `rs-tickets.recur-rule/v1` | `schema`, `id`, `project`, `name`, `summary_template`, `type`, `parent`, `priority`, `labels`, `description_template`, `story_points`, `frequency`, `interval`, `weekday`, `month_day`, `duration_days`, `first_date`, `until_date`, `horizon_days`, `paused`, `created`, `updated` | `recur add`，`recur edit`，`recur pause`，`recur resume` |
| `rs-tickets.recur-rules/v1` | `schema`, `rules` | `recur list` |
| `rs-tickets.recur-show/v1` | `schema`, `rule`, `next` | `recur show` |
| `rs-tickets.recur-removed/v1` | `schema`, `project`, `name`, `removed` | `recur remove` |
| `rs-tickets.recur-run/v1` | `schema`, `today`, `dry_run`, `created` | `recur run` |
| `rs-tickets.operations/v1` | `schema`, `operations` | `undo --list` |
| `rs-tickets.undo/v1` | `schema`, `operation`, `affected_issues`, `affected_sprints`, `undone` | `undo` |

この表は CLI が出力するすべての JSON スキーマを記載しています．

## 共通の入れ子オブジェクト

| オブジェクト | キーと型 | NULL を許す項目 |
|---|---|---|
| 一覧の課題 | 課題から `description` と条件つき展開を除き，`due_state: string` を追加．サブタスクの `sprint` は親に従い，現在の future または active スプリントがない場合だけ NULL．`closed_sprints` は常に整数配列 | `parent`，`priority`，`start`，`due`，`story_points`，`sprint`，`resolved`，`archived` |
| リンク | `type: string`，`direction: string`，`verb: string`，`key: string` | 無し |
| スプリント参照 | `id: integer`，`name: string`，`state: string` | 無し |
| スプリント | `schema: string`，`id: integer`，`project: string`，`name: string`，`state: string`，`start: string`，`end: string`，`goal: string`，`created: string`，`completed: string`，`days_left: integer` | `start`，`end`，`completed`，`days_left` |
| プロジェクトの種別 | `name: string`，`hierarchy: integer`，`aliases: string[]` | 無し |
| プロジェクトのステータス | `name: string`，`category: string`，`position: integer`，`pinned: boolean` | 無し |
| 必須項目 | `type: string`，`field: string` | 無し |

## スキーマの詳細

### `rs-tickets.issue/v1`

| キー | 型 | NULL | 説明・例 |
|---|---|:---:|---|
| `schema` | string | 不可 | `rs-tickets.issue/v1` |
| `key`，`project`，`type`，`summary`，`status`，`category` | string | 不可 | `DEMO-1`，`Task`，`To Do`，`new` |
| `seq`，`hierarchy`，`version` | integer | 不可 | `1`，`0`，`1` |
| `parent`，`priority`，`start`，`due`，`resolved`，`archived` | string | 可 | 日付は `YYYY-MM-DD`，時刻は RFC 3339 |
| `description` | string | 不可 | Markdown．一覧とスナップショットでは省く |
| `note_links` | string[] | 不可 | 説明から抽出した Obsidian ノートパス，最大5件 |
| `pinned` | boolean | 不可 | ステータスの固定状態 |
| `story_points` | number | 可 | `3.5` |
| `labels`，`closed_sprints` | string[] / integer[] | 不可 | 決定的な順序 |
| `links` | link[] | 不可 | 種別と課題キー順 |
| `sprint` | sprint reference | 可 | 現在の future または active スプリント |
| `created`，`updated` | string | 不可 | UTC 時刻 |
| `comments` | object[] | キーを省略可能 | `{id,body,created,updated,source}`，古い順 |
| `history` | object[] | キーを省略可能 | `{at,actor,kind,field,old,new}`，古い順．末尾3値は NULL 可 |

例: `{"schema":"rs-tickets.issue/v1","key":"DEMO-1","project":"DEMO","seq":1,"type":"Task","hierarchy":0,"parent":null,"summary":"Example","description":"","note_links":[],"status":"To Do","category":"new","pinned":false,"priority":null,"start":null,"due":null,"story_points":null,"labels":[],"links":[],"sprint":null,"closed_sprints":[],"created":"2026-12-02T03:04:05.678Z","updated":"2026-12-02T03:04:05.678Z","resolved":null,"archived":null,"version":1}`

### クエリ結果のスキーマ

| スキーマ | キー | 型 | NULL | 説明・例 |
|---|---|---|:---:|---|
| `list/v1` | `query` | string | 不可 | 入力クエリ |
| `list/v1` | `total` | integer | 不可 | `--limit` 適用前の件数 |
| `list/v1` | `issues` | list issue[] | 不可 | `ORDER BY` がなければキー順 |
| `tree/v1` | `query` | string | 不可 | 入力クエリ |
| `tree/v1` | `groups` | object[] | 不可 | `{epic,extra,tasks,stats}`．`epic` は NULL 可 |
| `stats/v1` | `by_category` | object | 不可 | `{new,indeterminate,done}` の整数件数 |
| `stats/v1` | `pinned_open`，`due_open` | integer | 不可 | 独立した件数 |
| `pick/v1` | `issues` | object[] | 不可 | `{key,summary,type,status,category,sprint,closed_sprints}`．スプリント値は一覧の課題と同じ規則 |
| `transitions/v1` | `key`，`current` | string | 不可 | 課題キーと現在のステータス |
| `transitions/v1` | `available` | object[] | 不可 | `{status,category,name}`．`name` は NULL 可 |

例: `{"schema":"rs-tickets.list/v1","query":"","total":0,"issues":[]}`．`{"schema":"rs-tickets.stats/v1","by_category":{"new":0,"indeterminate":0,"done":0},"pinned_open":0,"due_open":0}`．

tree の task は `{issue,extra,subtasks,subtask_progress}` です．`subtask_progress` は `{done,total,pct}` です．グループ集計は `{total,done,open,overdue,today,soon,nearest_due,task_count,subtask_count,updated}` で，`nearest_due` と `updated` は NULL を許します．

### `rs-tickets.project/v1`

| キー | 型 | NULL | 説明・例 |
|---|---|:---:|---|
| `schema` | string | 不可 | `rs-tickets.project/v1` |
| `key`，`name` | string | 不可 | `DEMO`，`Demo` |
| `next_seq` | integer | 不可 | 次の課題連番 |
| `issue_types` | object[] | 不可 | `{name,hierarchy,aliases}` |
| `statuses` | object[] | 不可 | `{name,category,position,pinned}` |
| `transitions` | object[] | 不可 | `{from,to,name}`．`from` と `name` は NULL 可 |
| `required_fields` | object[] | 不可 | `{type,field}` |

例: `{"schema":"rs-tickets.project/v1","key":"DEMO","name":"Demo","next_seq":1,"issue_types":[],"statuses":[],"transitions":[],"required_fields":[]}`．

`rs-tickets.project-renamed/v1` は以前のキー，現在のキー，変更後のプロジェクト名，対象になった課題・スプリント・コメント・ラベル・リンク・イベントの件数を返します．キーは契約表に記した順序で出力します．

### スプリントのスキーマ

| スキーマ | キー | 型 | NULL | 説明・例 |
|---|---|---|:---:|---|
| `sprint/v1` | sprint の各項目 | 共通 sprint object を参照 | 同左 | トップレベルへ展開 |
| `sprint/v1` | `issues` | issue[] | キーを省略可能 | `sprint show --issues` だけで出す．サブタスクは含めない |
| `sprints/v1` | `sprints` | sprint[] | 不可 | active，future，closed の順 |
| `burndown/v1` | `sprint` | sprint | 不可 | スプリント情報 |
| `burndown/v1` | `days` | object[] | 不可 | `{date,total,done,remaining,added,removed}`．`date` 以外は整数 |

例: `{"schema":"rs-tickets.sprints/v1","sprints":[]}`．

### `rs-tickets.snapshot/v1`

| キー | 型 | NULL | 説明・例 |
|---|---|:---:|---|
| `schema` | string | 不可 | `rs-tickets.snapshot/v1` |
| `generated_at` | string | 不可 | UTC の生成時刻 |
| `revision` | integer | 不可 | events の最大 id．無ければ `0` |
| `today` | string | 不可 | ローカル暦日 |
| `projects` | object[] | 不可 | `{key,name,aliases,issue_types,statuses,required_fields}`，キー順．aliases は並べ替える |
| `issues` | object[] | 不可 | アーカイブ済みを含む全課題，プロジェクトキー・数値連番順 |
| `sprints` | sprint[] | 不可 | プロジェクト，id 順．issues は含めない |
| `links` | object[] | 不可 | `{type,source,target}`，type/source/target 順 |
| `views` | object[] | 不可 | `{project,name,jql}`，プロジェクト・名前の順 |

スナップショットの課題は `schema: "rs-tickets.issue/v1"` を残し，`description` を含まず，`aliases: string[]`，`due_state: string`，`note_links: string[]`，`has_description: boolean`，`comment_count: integer` を加えます．`sprint` と `closed_sprints` は残します．aliases は並べ替えます．スプリントは `schema: "rs-tickets.sprint/v1"` を残します．`due_state` は `none`，`overdue`，`today`，`soon`，`later` のいずれかです．

例: `{"schema":"rs-tickets.snapshot/v1","generated_at":"2026-12-02T03:04:05.678Z","revision":0,"today":"2026-12-02","projects":[],"issues":[],"sprints":[],"links":[],"views":[]}`．

### 保存ビューのスキーマ

ビュー定義は `{"version":1,"query":string|null,"filter":{"types":string[],"statuses":string[],"priorities":string[],"priority_none":boolean,"labels":string[],"due":"all"|"overdue"|"within_seven_days"|"none","text":string},"sort":{"key":string,"descending":boolean}|null,"show_done":boolean,"backlog":boolean}` です．フィルタ値には DB の id ではなく名前を使います．`warnings` は，ビューの評価時に解決できなかった名前の一覧です．`views/v1` の各要素は `{project,name,summary,updated}` です．確認後の削除は `deleted: true` の `view-deleted/v1` を出力します．`--yes` を付けない確認表示は通常のエラースキーマを使い，何も変更しません．

### 取り込み・書き出し・検査のスキーマ

| スキーマ | キーと型 | NULL | 説明・例 |
|---|---|:---:|---|
| `import-report/v1` | map: `issue_types`，`categories`，`sprints`．integer: `comments`，`links`，`browse_links`，`unchanged`．array: `lossy_adf`，`unmapped_priorities`，`unmapped_link_types`，`missing_parents`，`local_conflicts`，`deleted` | キーが条件つき | convert/all の報告 |
| `import-report/v1` | `phase: string`，`project: string` | キーが条件つき | fetch だけの報告 |
| `import-verify/v1` | `project: string`，`jira_total: integer`，`database_total: integer`，`jira_done: integer`，`database_done: integer`，`matches: boolean` | 不可 | 件数の照合 |
| `export/v1` | `schema_version: integer`，`tables: object<string,integer>` | 不可 | 決定的なテーブル行数．現在の書き出しは版5，復元は版1から5に対応 |
| `doctor/v1` | `db: string`，`schema_version: integer`，`integrity: string`，`foreign_key_violations: integer` | 不可 | DB の検査結果．現在の DB はスキーマ版5 |

例: `{"schema":"rs-tickets.import-verify/v1","project":"DEMO","jira_total":1,"database_total":1,"jira_done":0,"database_done":0,"matches":true}`．

### `rs-tickets.error/v1`

| キー | 型 | NULL | 説明・例 |
|---|---|:---:|---|
| `schema` | string | 不可 | `rs-tickets.error/v1` |
| `code` | string | 不可 | 下表の安定したコード |
| `message` | string | 不可 | `--lang` に応じた文言 |
| `details` | object | 不可 | コマンド固有の構造化情報．空の場合もある |

| 終了コード | code |
|---:|---|
| 0 | 成功．自動スナップショットの失敗は警告だけ |
| 1 | `invalid`，`not_found`，`missing_fields`，`hierarchy`，`workflow`，`query` |
| 2 | `conflict` |
| 3 | `internal` |

エラーは標準エラー出力へ JSON 1行で出し，標準出力は空です．取り込みの差分は，終了コード1と report schema を標準エラー出力へ出します．

### 追加スキーマ

| スキーマ | キーと型 | NULL | 例 |
|---|---|:---:|---|
| `projects/v1` | `projects: {key:string,name:string,next_seq:integer}[]` | 不可 | `{"schema":"rs-tickets.projects/v1","projects":[]}` |
| `backup/v1` | `directory:string`，`database:string`，`export:string`，`skipped_mirrors:string[]` | 不可 | バックアップ成果物の名前 |
| `sprint-membership/v1` | `removed:string[]` | 不可 | `{"schema":"rs-tickets.sprint-membership/v1","removed":[]}` |
| `recur-rule/v1` | 契約表に示した定期課題ルールの項目 | `parent`，`priority`，`story_points`，`weekday`，`month_day`，`until_date` | add/edit/pause/resume の結果 |
| `recur-rules/v1` | `rules:{project,name,schedule,next,paused}[]` | 各項目の `next` | プロジェクト・名前順 |
| `recur-show/v1` | `rule: RecurRule`，`next:{date,seq,summary,start,due}[]` | ルール内の NULL 可項目 | 次の5回のプレビュー |
| `recur-removed/v1` | `project:string`，`name:string`，`removed:boolean` | 不可 | `--yes` が無いと `removed` は false |
| `recur-run/v1` | `today:string`，`dry_run:boolean`，`created:{key,project,rule,occurrence_date,seq,summary,start,due,parent}[]` | 各項目の `parent` | プロジェクト・ルール内では occurrence 日付順 |
| `operations/v1` | `operations: Operation[]` | 不可 | 各操作は `id`，`at`，`actor`，`kind`，`summary`，`undone`，`undoable` を持つ |
| `undo/v1` | `operation: Operation`，`affected_issues: integer`，`affected_sprints: integer`，`undone: boolean` | 不可 | 確認時は `undone` が false，`--yes` で実行した後は true |

## スプリント velocity

```json
{"sprints":[{"id":7,"name":"Sprint 7","start_date":"2026-01-01","end_date":"2026-01-07","completed_at":"2026-01-07T09:00:00Z","completed_points":13.0,"completed_issues":4}],"average_last_3":11.5}
```

closed スプリントがなければ `average_last_3` は `null` です．

## Obsidian ノート

```json
{"key":"DEMO-12","notes":[{"label":"Architecture","path":"Design/Architecture","uri":"obsidian://open?vault=MyVault&file=Design/Architecture","source":"description"},{"label":"Review","path":"Reviews/Review","uri":null,"source":"frontmatter"}]}
```

`source` は `description` または `frontmatter` です．開けないノートの `uri` は `null` です．
