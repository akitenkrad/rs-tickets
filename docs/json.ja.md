[English](json.md) | **日本語**

# JSON 出力契約

この文書は `--json` 出力の正本です．**先頭の表は `tests/all/json_contract.rs` が読みます．** 見出しと3列の Markdown 形式を変えないでください．キーは直列化順にカンマで区切ります．末尾の `?` は，条件に応じて現れるキーです．テストは，必須キーが存在し，文書にないキーが出力されないことを検査します．

各コマンドは，コンパクトな JSON オブジェクト1個と改行を標準出力へ書きます．エラーは標準エラー出力へ書きます．時刻はミリ秒精度の UTC RFC 3339，日付は `YYYY-MM-DD` です．同じ DB と `RS_TICKETS_NOW` では，オブジェクトのキーと配列の順序が安定します．

| Schema | Top-level keys in serialization order | Produced by |
|---|---|---|
| `rs-tickets.issue/v1` | `schema`, `key`, `project`, `seq`, `type`, `hierarchy`, `parent`, `summary`, `description`, `note_links`, `status`, `category`, `pinned`, `priority`, `start`, `due`, `story_points`, `labels`, `links`, `sprint`, `closed_sprints`, `created`, `updated`, `resolved`, `archived`, `version`, `comments?`, `history?` | `create`，`duplicate`，`show`，`edit`，`transition`，`comment`，`link`，`unlink` |
| `rs-tickets.list/v1` | `schema`, `query`, `total`, `issues` | `list` |
| `rs-tickets.tree/v1` | `schema`, `query`, `groups` | `list --tree` |
| `rs-tickets.stats/v1` | `schema`, `by_category`, `pinned_open`, `due_open` | `stats` |
| `rs-tickets.stats-all-stores/v1` | `schema`, `stores`, `total` | `stats --all-stores` |
| `rs-tickets.pick/v1` | `schema`, `issues` | `pick` |
| `rs-tickets.transitions/v1` | `schema`, `key`, `current`, `available` | `transitions` |
| `rs-tickets.project/v1` | `schema`, `key`, `name`, `next_seq`, `issue_types`, `statuses`, `priorities`, `transitions`, `required_fields` | project の設定コマンド |
| `rs-tickets.priorities/v1` | `schema`, `project`, `priorities` | `priority list` |
| `rs-tickets.project-renamed/v1` | `schema`, `old`, `new`, `name`, `issues`, `sprints`, `comments`, `labels`, `links`, `events` | `project rename --yes` |
| `rs-tickets.sprint/v1` | `schema`, `id`, `project`, `name`, `state`, `start`, `end`, `goal`, `created`, `completed`, `days_left`, `issues?` | sprint の作成・表示・編集・開始・完了・追加 |
| `rs-tickets.sprints/v1` | `schema`, `sprints` | `sprint list` |
| `rs-tickets.sprint-groups/v1` | `schema`, `groups`, `candidates` | `sprint groups` |
| `rs-tickets.sprint-group-result/v1` | `schema`, `results`, `mismatch` | `sprint create --stores`, `link`, `unlink`, `start/edit/complete/delete --linked` |
| `rs-tickets.burndown/v1` | `schema`, `sprint`, `days` | `sprint burndown` |
| `rs-tickets.snapshot/v1` | `schema`, `generated_at`, `revision`, `today`, `projects`, `issues`, `sprints`, `links`, `views`, `store`, `default_store` | `snapshot` と自動スナップショット |
| `rs-tickets.view/v1` | `schema`, `project`, `name`, `definition`, `resulting_jql`, `created`, `updated`, `warnings` | `view save`，`view show`，`view rename` |
| `rs-tickets.views/v1` | `schema`, `views` | `view list` |
| `rs-tickets.view-deleted/v1` | `schema`, `project`, `name`, `definition`, `deleted` | `view delete` |
| `rs-tickets.import-report/v1` | `schema`, `issue_types?`, `categories?`, `sprints?`, `comments?`, `links?`, `lossy_adf?`, `unmapped_priorities?`, `unmapped_link_types?`, `missing_parents?`, `browse_links?`, `local_conflicts?`, `deleted?`, `unchanged?`, `phase?`, `project?` | `import jira` |
| `rs-tickets.import-verify/v1` | `schema`, `project`, `jira_total`, `database_total`, `jira_done`, `database_done`, `matches` | `import verify` |
| `rs-tickets.import-file/v1` | `schema`, `source`, `format`, `dry_run`, `created` | `import file` |
| `rs-tickets.import-inbox/v1` | `schema`, `store`, `dry_run`, `files`, `ignored` | `import inbox` |
| `rs-tickets.import-formats/v1` | `schema`, `formats`（一覧）または `name`, `extensions`, `defaults`, `fields`, `default_keys`, `example`（1 つの形式） | `import formats` |
| `rs-tickets.export/v1` | `schema`, `schema_version`, `tables` | `export`，`restore` |
| `rs-tickets.doctor/v1` | `schema`, `db`, `schema_version`, `integrity`, `foreign_key_violations`, `quarantined_ops?`, `duplicates?` | `doctor` |
| `rs-tickets.error/v1` | `schema`, `code`, `message`, `details` | reportable import differences と `import inbox` のファイルの失敗以外の失敗 |
| `rs-tickets.projects/v1` | `schema`, `projects` | `project list` |
| `rs-tickets.backup/v1` | `schema`, `directory`, `database`, `export`, `skipped_mirrors` | `backup` |
| `rs-tickets.sprint-membership/v1` | `schema`, `removed` | `sprint remove` |
| `rs-tickets.sprint-deleted/v1` | `schema`, `id`, `project`, `name`, `state`, `returned_to_backlog` | `sprint delete --yes` |
| `rs-tickets.recur-rule/v1` | `schema`, `id`, `project`, `name`, `summary_template`, `type`, `parent`, `priority`, `labels`, `description_template`, `story_points`, `frequency`, `interval`, `weekday`, `month_day`, `duration_days`, `first_date`, `until_date`, `horizon_days`, `paused`, `created`, `updated` | `recur add`，`recur edit`，`recur pause`，`recur resume` |
| `rs-tickets.recur-rules/v1` | `schema`, `rules` | `recur list` |
| `rs-tickets.recur-show/v1` | `schema`, `rule`, `next` | `recur show` |
| `rs-tickets.recur-removed/v1` | `schema`, `project`, `name`, `removed` | `recur remove` |
| `rs-tickets.recur-run/v1` | `schema`, `today`, `dry_run`, `created` | `recur run` |
| `rs-tickets.log/v1` | `schema`, `operations` | `log` |
| `rs-tickets.store-init/v1` | `schema`, `name`, `path`, `ledger_id`, `replica`, `from`, `genesis`, `comparison`, `source_changes`, `git`, `seconds` | `store init` |
| `rs-tickets.store-clone/v1` | `schema`, `name`, `path`, `url`, `ledger_id`, `groups`, `operations`, `seconds` | `store clone` |
| `rs-tickets.store-list/v1` | `schema`, `stores`, `current`, `error` | `store list` |
| `rs-tickets.store-which/v1` | `schema`, `store`, `database`, `source`, `file`, `variable` | `store which` |
| `rs-tickets.store-default/v1` | `schema`, `default`, `file` | `store default` |
| `rs-tickets.store-remove/v1` | `schema`, `name`, `path`, `was_default`, `directory_kept` | `store remove` |
| `rs-tickets.sync/v1` | `schema`, `ledger`, `status`, `remote`, `rounds`, `push_attempts`, `imported_groups`, `pushed_commits`, `committed_pending`, `rekeyed` | `sync` |
| `rs-tickets.sync-status/v1` | `schema`, `ledger`, `git`, `remote`, `unpushed`, `last_success`, `last_failure`, `failing`, `replicas`, `recent_rekeys` | `sync status` |
| `rs-tickets.sync-verify/v1` | `schema`, `ledger`, `groups`, `operations`, `same`, `comparison`, `seconds` | `sync verify` |
| `rs-tickets.sync-rebuild/v1` | `schema`, `ledger`, `groups`, `operations`, `backup`, `replica`, `carried`, `changes`, `seconds` | `sync rebuild` |
| `rs-tickets.config/v1` | `schema`, `file`, `key`, `value` | `config get`，`config set`，`config unset` |
| `rs-tickets.points-rules/v1` | `schema`, `rules` | `points rules`, `points rules add`, `points rules remove` |
| `rs-tickets.points-recalc/v1` | `schema`, `applied`, `changes` | `points recalc` |
| `rs-tickets.points-suggest/v1` | `schema`, `suggestions` | `points suggest` |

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
| プロジェクトの優先度 | `name: string`，`position: integer` | 無し |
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
| `priorities` | object[] | 不可 | `{name,position}`．位置0が最も高い |
| `transitions` | object[] | 不可 | `{from,to,name}`．`from` と `name` は NULL 可 |
| `required_fields` | object[] | 不可 | `{type,field}` |

例: `{"schema":"rs-tickets.project/v1","key":"DEMO","name":"Demo","next_seq":1,"issue_types":[],"statuses":[],"priorities":[],"transitions":[],"required_fields":[]}`．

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

### スプリントの組

`rs-tickets.sprint-groups/v1` の `groups` は `sides`・`mismatch`・`pending` を持つ配列です．`mismatch` は利用できる側同士の名前・期間・状態のいずれかが異なるときに `true` です．`pending` は作成予定の組で `true` です．`candidates` は開始日と終了日が等しい未終了・未登録スプリントをまとめた配列で，各要素は複数の台帳の側を含みます．各側の `store` は台帳名，`sprint` はスプリントの要約です．利用できない側は `sprint: null` と `reason` を返します．利用できる側の `reason` は `null` です．

`rs-tickets.sprint-group-result/v1` の `results` は台帳ごとの結果です．各結果は `store`・`sprint`（不明なら `null`）・`status`（`applied`，`already`，`failed` のいずれか）・`reason`（通常は `null`）を持ちます．終了時に次のスプリントを作ると `next` にその要約を返します．削除や確認時に件数を取得できれば `issue_count` が付きます．台帳への書き込み後，手元の組の確定に失敗した場合は最上位の `reason` に理由が入ります．あらかじめ検査して止まった場合や一部の書き込みが失敗した場合は，結果を標準出力に出して終了コード 1 を返します．引数や記録ファイルのエラーは標準エラーに出ます．単独の `complete --carry-over new` は従来の `rs-tickets.sprint/v1` で終了したスプリントを返します．

スプリントの要約には `id`・`project`・`name`・`start`・`end`・`state` が含まれます．番号の衝突がある場合は `provisional_id` も含まれます．開始日か終了日が空の場合は `null` です．


### `rs-tickets.snapshot/v1`

| キー | 型 | NULL | 説明・例 |
|---|---|:---:|---|
| `schema` | string | 不可 | `rs-tickets.snapshot/v1` |
| `generated_at` | string | 不可 | UTC の生成時刻 |
| `revision` | integer | 不可 | events の最大 id．無ければ `0` |
| `today` | string | 不可 | ローカル暦日 |
| `projects` | object[] | 不可 | `{key,name,aliases,issue_types,statuses,priorities,required_fields}`，キー順．aliases は並べ替え，priorities は位置順 |
| `issues` | object[] | 不可 | アーカイブ済みを含む全課題，プロジェクトキー・数値連番順 |
| `sprints` | sprint[] | 不可 | プロジェクト，id 順．issues は含めない |
| `links` | object[] | 不可 | `{type,source,target}`，type/source/target 順 |
| `views` | object[] | 不可 | `{project,name,jql}`，プロジェクト・名前の順 |
| `store` | string | 可 | スナップショットを書き出した台帳．単一ファイルでは `null` |
| `default_store` | string | 可 | 書き出した時点の `stores.toml` の `default`．無ければ `null`（単一ファイルでは常に `null`） |

スナップショットの課題は `schema: "rs-tickets.issue/v1"` を残し，`description` を含まず，`aliases: string[]`，`due_state: string`，`note_links: string[]`，`has_description: boolean`，`comment_count: integer` を加えます．`sprint` と `closed_sprints` は残します．aliases は並べ替えます．スプリントは `schema: "rs-tickets.sprint/v1"` を残します．`due_state` は `none`，`overdue`，`today`，`soon`，`later` のいずれかです．

例: `{"schema":"rs-tickets.snapshot/v1","generated_at":"2026-12-02T03:04:05.678Z","revision":0,"today":"2026-12-02","projects":[],"issues":[],"sprints":[],"links":[],"views":[],"store":null,"default_store":null}`．

### 保存ビューのスキーマ

ビュー定義は `{"version":1,"query":string|null,"filter":{"types":string[],"statuses":string[],"priorities":string[],"priority_none":boolean,"labels":string[],"due":"all"|"overdue"|"within_seven_days"|"none","text":string},"sort":{"key":string,"descending":boolean}|null,"show_done":boolean,"backlog":boolean}` です．フィルタ値には DB の id ではなく名前を使います．`warnings` は，ビューの評価時に解決できなかった名前の一覧です．`views/v1` の各要素は `{project,name,summary,updated}` です．確認後の削除は `deleted: true` の `view-deleted/v1` を出力します．`--yes` を付けない確認表示は通常のエラースキーマを使い，何も変更しません．

### 取り込み・書き出し・検査のスキーマ

| スキーマ | キーと型 | NULL | 説明・例 |
|---|---|:---:|---|
| `import-report/v1` | map: `issue_types`，`categories`，`sprints`．integer: `comments`，`links`，`browse_links`，`unchanged`．array: `lossy_adf`，`unmapped_priorities`，`unmapped_link_types`，`missing_parents`，`local_conflicts`，`deleted` | キーが条件つき | convert/all の報告 |
| `import-report/v1` | `phase: string`，`project: string` | キーが条件つき | fetch だけの報告 |
| `import-verify/v1` | `project: string`，`jira_total: integer`，`database_total: integer`，`jira_done: integer`，`database_done: integer`，`matches: boolean` | 不可 | 件数の照合 |
| `import-file/v1` | `source: string`，`format: string`，`dry_run: boolean`，`created: {key,summary,type,parent,ref,rule_points?}[]` | 要素の `parent`，`ref` | `source` はパスか `-`．`created` は作った順で，`dry_run` では振られる予定のキーを並べる．規則が適用された課題だけに `rule_points`（数値）が入る |
| `import-inbox/v1` | `store: string`，`dry_run: boolean`，`files: {path,format,status,created,problems,archive}[]`，`ignored: {path,reason}[]` | 要素の `archive` | `status` は `imported`・`invalid`・`claimed_elsewhere`・`push_failed`・`failed_after_claim` のどれか．`created` は `import-file/v1` と同じ．`problems` は下の `details.problems` と同じ．`archive` は `local/inbox-archive/` の写し |
| `import-formats/v1` | `formats: {name,extensions,defaults}[]` | 不可 | 形式を指定しないとき．`defaults` はファイルに既定値を書ける形式かどうか |
| `import-formats/v1` | `name: string`，`extensions: string[]`，`defaults: boolean`，`fields: {name,type,required,description}[]`，`default_keys: string[]`，`example: string` | 不可 | 形式を指定したとき |
| `export/v1` | `schema_version: integer`，`tables: object<string,integer>` | 不可 | 決定的なテーブル行数．現在の書き出しは版6，復元は版1から6に対応 |
| `doctor/v1` | `db: string`，`schema_version: integer`，`integrity: string`，`foreign_key_violations: integer` | 不可 | DB の検査結果．現在の DB はスキーマ版6 |

`doctor/v1` は，適用に失敗して隔離された操作ログの操作があるときだけ `quarantined_ops: integer` を，一意であるべき値が重複しているときだけ `duplicates: {kind,project,value,count}[]` を加えます（`kind` は `issue_seq`，`sprint_seq`，`active_sprint`，`view_name`，`recur_name` のいずれか）．

`import file` は，入力の問題を code `invalid` の `rs-tickets.error/v1` で報告します．`details.problems` には，すべての問題を `{position,field,message}` で並べます．`position` は行番号（CSV・JSONL），0 から数えたレコードの添字（JSON・TOML・YAML），または文字列 `defaults` です．`import inbox` は，`invalid`・`push_failed`・`failed_after_claim` のファイルがあると終了コード 1 になり，報告を標準エラーに出します．このとき標準出力は空です．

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
| `sprint-deleted/v1` | `id:integer`, `project:string`, `name:string`, `state:string`, `returned_to_backlog:string[]` | 不可 | `state` は削除前の状態（`future` か `active`）．`returned_to_backlog` はバックログに戻った階層 0 の課題キーを番号順に並べる |
| `recur-rule/v1` | 契約表に示した定期課題ルールの項目 | `parent`，`priority`，`story_points`，`weekday`，`month_day`，`until_date` | add/edit/pause/resume の結果 |
| `recur-rules/v1` | `rules:{project,name,schedule,next,paused}[]` | 各項目の `next` | プロジェクト・名前順 |
| `recur-show/v1` | `rule: RecurRule`，`next:{date,seq,summary,start,due}[]` | ルール内の NULL 可項目 | 次の5回のプレビュー |
| `recur-removed/v1` | `project:string`，`name:string`，`removed:boolean` | 不可 | `--yes` が無いと `removed` は false |
| `recur-run/v1` | `today:string`，`dry_run:boolean`，`created:{key,project,rule,occurrence_date,seq,summary,start,due,parent,rule_points?}[]` | 各項目の `parent` | プロジェクト・ルール内では occurrence 日付順．規則が適用された課題だけに `rule_points`（数値）が入る |
| `log/v1` | `operations: Operation[]` | 不可 | 新しい順．各操作は `id`，`at`，`actor`，`kind`，`summary` を持つ |

### 台帳と同期のスキーマ

[台帳と同期](sync.ja.md)のコマンドが出力するスキーマです．パスは絶対パスの文字列です．`seconds` はコマンドの所要時間で，実行ごとに変わります．

| スキーマ | キー | 型 | NULL | 説明・例 |
|---|---|---|:---:|---|
| `store-which/v1` | `store` | string | 可 | 台帳の名前．単一ファイルでは `null` |
| `store-which/v1` | `database` | string | 不可 | コマンドが開く DB |
| `store-which/v1` | `source` | string | 不可 | `db-flag`，`store-flag`，`key`，`db-env`，`store-env`，`project-file`，`default`，`single-file` のいずれか |
| `store-which/v1` | `file` | string | 可 | 台帳を指定した `.rs-tickets.toml` または `stores.toml` |
| `store-which/v1` | `variable` | string | 可 | 決め手が環境変数のときの `RS_TICKETS_DB` または `RS_TICKETS_STORE` |
| `store-list/v1` | `stores` | object[] | 不可 | `{name,path,default,current,remote}`，名前順．`remote` は null になりうる |
| `store-list/v1` | `current` | store-which オブジェクト | 可 | 現在の台帳の決まり方．決められなかったときは `null` |
| `store-list/v1` | `error` | string | 可 | 決められなかった理由 |
| `store-default/v1` | `default`，`file` | string | 不可 | 新しい既定と `stores.toml` のパス |
| `store-remove/v1` | `name`，`path` | string | 不可 | 外した登録とそのディレクトリ |
| `store-remove/v1` | `was_default`，`directory_kept` | boolean | 不可 | `directory_kept` は常に `true` |
| `store-init/v1` | `name`，`path`，`ledger_id`，`replica` | string | 不可 | 新しい台帳と，このマシンのレプリカ ID |
| `store-init/v1` | `from` | string | 可 | `--from` の DB |
| `store-init/v1` | `genesis` | object | 不可 | `{file,groups,operations,bytes}` |
| `store-init/v1` | `comparison`，`source_changes` | 比較 | 不可 | 台帳の DB と genesis から作り直した DB の比較（常に `same: true`），および元の DB を台帳にしたことで変わったもの |
| `store-init/v1` | `git` | object | 不可 | `{repository,remote,pushed,warning}`．`remote` と `warning` は null になりうる |
| `store-clone/v1` | `name`，`path`，`url`，`ledger_id` | string | 不可 | clone した台帳 |
| `store-clone/v1`，`sync-verify/v1`，`sync-rebuild/v1` | `groups`，`operations` | integer | 不可 | ログから読んだ操作グループと操作の数 |
| `sync/v1` | `ledger`，`status` | string | 不可 | `status` は `ok`，または別の同期がロックを持っていたときの `busy` |
| `sync/v1` | `remote`，`committed_pending` | boolean | 不可 | 台帳に remote があるか．残っていた書き込みを先に commit したか |
| `sync/v1` | `rounds`，`push_attempts`，`imported_groups`，`pushed_commits` | integer | 不可 | `imported_groups` は反映した他のレプリカのグループ数 |
| `sync/v1` | `rekeyed` | object[] | 不可 | `{kind,old,new}`．`kind` は `issue` か `sprint`．例 `{"kind":"issue","old":"DEMO-2~D7E3","new":"DEMO-3"}` |
| `sync-status/v1` | `ledger` | string | 不可 | 台帳の名前 |
| `sync-status/v1` | `git`，`failing` | boolean | 不可 | git とリポジトリが使えるか．直近の同期が失敗したか |
| `sync-status/v1` | `remote` | string | 可 | `origin` の URL |
| `sync-status/v1` | `unpushed` | integer | 可 | remote の `main` に無い commit の数．remote が無ければ `null` |
| `sync-status/v1` | `last_success`，`last_failure` | object | 可 | `{at,message}` |
| `sync-status/v1` | `replicas` | object[] | 不可 | `{replica,host,created_at,last_hlc,own}`．`host`，`created_at`，`last_hlc` は null になりうる |
| `sync-status/v1` | `recent_rekeys` | object[] | 不可 | `{at,kind,old,new}`，新しいものが最後 |
| `sync-verify/v1` | `same` | boolean | 不可 | 2 つの DB が一致するか．一致しなければ終了コードは 1 |
| `sync-verify/v1` | `comparison` | 比較 | 不可 | 下記を参照 |
| `sync-rebuild/v1` | `backup`，`replica` | string | 可 | 置き換えた DB の写し．このマシンのレプリカ ID |
| `sync-rebuild/v1` | `carried` | object | 不可 | `{import_raw,events,operations}`．古い DB から引き継いだ行数 |
| `sync-rebuild/v1` | `changes` | 比較 | 可 | 作り直した DB と，置き換えた DB の比較 |
| `config/v1` | `file` | string | 不可 | 読んだ，または書いた設定ファイル |
| `config/v1` | `key` | string | 不可 | `snapshot.path`，`sync.auto`，`sync.tui_fetch_minutes`，`sync.tui_import_inbox`，`sync.create_fetch_timeout_ms`，`tui.footer`，`tui.layout`，`create.*`，`transition.set_start_date`，`points.sum_children`，`points.suggest.*` の真偽値・数値・文字列設定のいずれか |
| `config/v1` | `value` | string，boolean，integer のいずれか | 可 | コマンド実行後の値．設定されていなければ `null` |
| `stats-all-stores/v1` | `stores` | object[] | 不可 | `store` 欄を加えた `stats/v1` オブジェクト．台帳ごとに 1 つ |
| `stats-all-stores/v1` | `total` | `stats/v1` オブジェクト | 不可 | 全台帳の合計 |

比較は `{same,canonical_same,differing_rows,differing_columns,differences}` です．`same` と `canonical_same` は真偽値，`differing_rows` は整数，`differing_columns` は `{table,column,rows,left_only,right_only}[]`（列名 `*` は片方にしか無い行），`differences` は最大 20 件の例 `{table,row,column,left,right}` です．`left` と `right` は null になりえます．

`--all-stores` を付けた `list/v1` と `pick/v1` は形を変えず，各課題の末尾に `store: string` 欄を加えます（台帳が登録されておらず単一ファイルを読んだときは `null`）．課題の `key` は台帳名なしのままです．

例: `{"schema":"rs-tickets.store-which/v1","store":"personal","database":"/home/me/.local/share/rs-tickets/stores/personal/local/tickets.db","source":"default","file":"/home/me/.local/share/rs-tickets/stores.toml","variable":null}`，`{"schema":"rs-tickets.config/v1","file":"/home/me/.local/share/rs-tickets/stores/personal/local/config.toml","key":"sync.auto","value":null}`．

### Point 規則と再計算

`points-rules/v1` の `rules` は `{number,parent,type,summary,points,reason}[]` です．`number` は 1 から始まる整数です．`parent`，`type`，`summary`，`reason` は文字列または `null`，`points` は数値または `null` です．無効な規則の `reason` には英語で理由が入ります．`add` と `remove` は変更後の一覧を返します．

`points-recalc/v1` の `applied` は `--apply` を付けた場合に `true` です．`changes` は `{key,old,total}[]` です．`key` は課題キー，`old` は数値または `null`，`total` は数値です．

### Point の提案

```json
{"schema":"rs-tickets.points-suggest/v1","suggestions":[{"key":"PROJ-12","summary":"復旧手順を書く","current":null,"points":3.0,"source":"estimate","reason":"手順が決まっており，説明にまとめる作業です．","status":"suggested"}]}
```

`key`・`summary`・`reason` は文字列，`current` と `points` は数値または `null` です．`source` は `children`（子の合計），`rule`（規則），`estimate`（外部見積もり）のいずれかです．`status` は `suggested`（案あり），`undecided`（判断なし），`failed`（見積もりか書き込みの失敗），`applied`（適用済み），`skipped`（見送り）のいずれかです．JSON 出力では確認の入力を求めません．`--yes` を付けると，Point が空だった課題に案を適用します．課題ごとの失敗はこの出力に含まれ，終了コードは 1 です．基準が無いなどコマンド全体のエラーは，標準エラーに `rs-tickets.error/v1` で出ます．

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
