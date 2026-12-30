[English](configuration.md) | **日本語**

# 設定

`rs-tickets` はデータを1個の SQLite ファイル，または git で同期する[台帳](sync.ja.md)に保存します．任意の設定は `config.toml` に書きます．単一ファイルではその隣に置き，台帳ではデータディレクトリと台帳の 2 か所に分けて置きます．

## DB の場所

台帳が無い場合，DB は次の優先順で選びます．

1. `--db PATH`．
2. 環境変数 `RS_TICKETS_DB`．
3. Linux と macOS では `$HOME/.local/share/rs-tickets/tickets.db`，Windows では `%APPDATA%\rs-tickets\tickets.db`．

台帳を作ると，`--store`，`work:TASK-12` のようなキー，`RS_TICKETS_STORE`，`.rs-tickets.toml`，`stores.toml` の既定も選択に加わります．全体の順序は[コマンドが使う台帳の決まり方](sync.ja.md#コマンドが使う台帳の決まり方)にあります．現在のディレクトリでの結果は `rs-tickets store which` で確かめられます．

ファイルと親ディレクトリは，最初に使うときに作られます．既定のデータディレクトリは，Linux と macOS では `$HOME/.local/share/rs-tickets/`，Windows では `%APPDATA%\rs-tickets\` です．内容は次のようになります．

```text
rs-tickets/
├── tickets.db        # the single-file database (SQLite, WAL mode)
├── config.toml       # optional settings
├── stores.toml       # registered ledgers and the default (when ledgers exist)
├── stores/           # one directory per ledger, see docs/sync.md
└── backups/          # `backup` output and pre-migration copies
```

古いスキーマの DB を開くと，まず DB と同じディレクトリの `backups/pre-migrate-v<N>-<時刻>.db` に写しを書き，それから移行します．

## config.toml

単一ファイルでは，設定ファイルは DB と同じディレクトリにある `config.toml` です．`--db ./work/tickets.db` なら `./work/config.toml` です．台帳では設定を 2 つのファイルに分けます．[台帳の設定](#台帳の設定)を参照してください．ファイルが無ければ，すべての設定が既定値になります．ファイルが不正な場合や値の型が違う場合，そのファイルを読むコマンドは，キー名を示す `invalid` エラーで失敗します．ただし，2 個の `create.default_*` に不明な文字列がある場合，TUI は不正な値を状態行で知らせ，次の設定層または組み込み既定へ落とします．`[sync]` の真偽値，`transition.set_start_date`，`points.sum_children` も例外で，真偽値でない値は未設定として扱います．

キーはすべて任意です．

```toml
[tui]
default_jql = "project = DEMO AND statusCategory != Done ORDER BY due ASC"
editor = "code -w"
footer = "compact"
layout = "dvorak"

[tui.keys]
up = "t"
down = "h"
left = "d"
right = "n"
transition = "s"

[create]
default_start = "today"
default_due = "+7d"

[create.templates]
TASK = """
## 背景
"""

[transition]
set_start_date = true

[snapshot]
path = "/home/me/dashboard/rs-tickets.snapshot.json"

[backup]
mirrors = ["/Volumes/backup/rs-tickets"]

[render]
font = "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc"
```

| キー | 型 | 使う場面 | 既定値 |
|---|---|---|---|
| `tui.default_jql` | 文字列 | `--jql` を省いた `tui` の最初の検索条件 | 最初のプロジェクトの未完了課題 |
| `tui.editor` | 文字列 | TUI で説明とコメントを書くエディタ | [エディタ](#エディタ)を参照 |
| `tui.footer` | `full`，`compact`，`hidden` のいずれか | TUI のキー案内の段階 | `compact` |
| `tui.layout` | `qwerty` または `dvorak` | TUI の移動文字キープリセット | `qwerty` |
| `tui.keys.up` / `.down` / `.left` / `.right` / `.transition` | それぞれ印字可能な1文字 | 個別の移動キーとステータス遷移ショートカットの上書き | 選んだ配列の移動キーと `s` |
| `create.default_start` | `today`，`+Nd`，`none` のいずれか | TUI の起票ダイアログに入れる開始日 | `today` |
| `create.default_due` | `+Nd` または `none` | TUI の起票ダイアログに入れる期限．Start 基準で，Start が空なら今日が基準 | `+7d` |
| `create.templates.<TYPE>` | Markdown 文字列 | その課題タイプの TUI 起票本文 | テンプレートなし |
| `transition.set_start_date` | 真偽値 | 課題を進行中のステータスへ移したときに，開始日を今日にするか | `false` |
| `snapshot.path` | 文字列 | `--out` を省いた `snapshot` と，書き込みごとの自動スナップショット | 自動スナップショットなし |
| `backup.mirrors` | 文字列の配列 | `backup` が作る追加の写し | ミラーなし |
| `render.font` | 文字列 | `render` の PNG に描く文字 | 下記の OS 別候補で最初に使えるもの |

`snapshot.path`，`backup.mirrors`，`render.font` の相対パスは，`config.toml` のディレクトリではなく，コマンドを実行したときのカレントディレクトリを基準に解決されます．絶対パスで書いてください．

ファイルはコマンドのたびに読むため，読み直しの操作はありません．プログラム自身が設定を書き込むのは，TUI の設定画面，`F` キー（`tui.footer`），[`rs-tickets config`](#rs-tickets-config) です．これらの書き込みでは，コメント・書式・未知の節を保ちます．

## 台帳の設定

[台帳](sync.ja.md)では，このマシンでその台帳に属する設定と，台帳によらない設定を分けて置きます．

| ファイル | git で共有 | 中身 |
|---|:---:|---|
| `<データディレクトリ>/config.toml` | しない | `[tui]`・共有の `[create]`・`[transition]`・`points.sum_children`・`[points.suggest]`・`[render]`・`[obsidian]` |
| `<台帳>/local/config.toml` | しない | この台帳の `[snapshot]`・`[backup]`・`[sync]`・`[points]` と，任意の `[create]`・`[transition]` 上書き．共有側だけで指定できるキーは [Point の見積もり](#point-の見積もり)を参照 |
| `<データディレクトリ>/stores.toml` | しない | 登録済みの台帳と既定（[台帳の管理](sync.ja.md#台帳の管理)を参照） |
| `<台帳>/ledger.toml` | する | 台帳の ID・名前・形式の版．`store init` が書く |

台帳では，データディレクトリの `config.toml` にある `[snapshot]` と `[backup]` は読まず，台帳の `local/config.toml` にある `[tui]`・`[render]`・`[obsidian]` も読みません．`[create]` は，日付の各キーとテンプレートの各タイプを別々に，台帳 → 共有 → 組み込み既定 の順で決めます．台帳側の `none` は日付既定を明示的に無くし，空文字列のテンプレートは共有テンプレートを打ち消します．台帳側の日付が不正なら，TUI で知らせ，その項目だけ共有側へ落とします．`[transition]` も同じ順で決めます．単一ファイルでは，隣の `config.toml` 1 つにすべての節を置き，従来どおり動きます．そこでの `[sync]` には意味がありません．

`[sync]` のキー:

| キー | 型 | 使う場面 | 既定値 |
|---|---|---|---|
| `sync.auto` | 真偽値 | 書き込み・作成・TUI が背景の同期を起動するか | `true` |
| `sync.tui_fetch_minutes` | 整数 | TUI の背景の同期の間隔（分）．`0` で止める | `5` |
| `sync.tui_import_inbox` | 真偽値 | TUI で台帳を開く・切り替えるときに inbox を取り込んでから同期するか | `false` |
| `sync.create_fetch_timeout_ms` | 整数 | 課題やスプリントを作る前の fetch の上限（ミリ秒） | `3000` |

詳しくは[同期](sync.ja.md#設定)で説明します．

## rs-tickets config

`rs-tickets config` は，現在の台帳または単一ファイルが使う設定ファイルの設定を，DB を開かずに読み書きします．

```text
rs-tickets config get <KEY>
rs-tickets config set <KEY> <VALUE>
rs-tickets config unset <KEY>
rs-tickets config set --ledger <LAYERED-KEY> <VALUE>
```

| キー | 値 | 書き込む先 |
|---|---|---|
| `snapshot.path` | 空でないパス | 台帳の `local/config.toml`，または単一ファイルの隣の `config.toml` |
| `sync.auto` | `true` または `false` | 台帳の `local/config.toml`（台帳のみ） |
| `sync.tui_fetch_minutes` | 0 以上の整数 | 台帳の `local/config.toml`（台帳のみ） |
| `sync.tui_import_inbox` | `true` または `false` | 台帳の `local/config.toml`（台帳のみ） |
| `sync.create_fetch_timeout_ms` | 0 以上の整数 | 台帳の `local/config.toml`（台帳のみ） |
| `tui.footer` | `full`，`compact`，`hidden` のいずれか | データディレクトリの `config.toml`，または単一ファイルの隣の `config.toml` |
| `tui.layout` | `qwerty` または `dvorak` | データディレクトリの `config.toml`，または単一ファイルの隣の `config.toml` |
| `create.default_start` | `today`，`+Nd`，`none` のいずれか | 通常は共有側．`--ledger` では台帳の `local/config.toml` |
| `create.default_due` | `+Nd` または `none` | 通常は共有側．`--ledger` では台帳の `local/config.toml` |
| `create.templates.<TYPE>` | 空文字列を含む Markdown 文字列 | 通常は共有側．`--ledger` では台帳の `local/config.toml` |
| `transition.set_start_date` | `true` または `false` | 通常は共有側．`--ledger` では台帳の `local/config.toml` |
| `points.sum_children` | `true` または `false` | 通常は共有側．`--ledger` では台帳の `local/config.toml` |
| `points.suggest.external` | 真偽値（既定は `true`） | 通常は共有側．`--ledger` では台帳側 |
| `points.suggest.model` | 先頭が `-` でないモデル名 | 通常は共有側．`--ledger` では台帳側 |
| `points.suggest.command` | 実行ファイルと引数の TOML 配列 | 共有側のみ |
| `points.suggest.guide_file`・`points.suggest.guide_heading` | Markdown のパス・見出しの先頭文字列 | 共有側のみ |
| `points.suggest.timeout_seconds` | 0 以上の整数 | 通常は共有側．`--ledger` では台帳側 |

どのサブコマンドも，キー・値・ファイルを表示します（例: `snapshot.path = /home/me/snap.json  (/home/me/.local/share/rs-tickets/stores/personal/local/config.toml)`）．`create.*` と `transition.*` の `get` は，`--ledger` が無ければ有効な設定値とその出所ファイルを返します．どちらの層にもキーが無い場合は，組み込みの既定が使われても `（未設定）`（JSON では `null`．`rs-tickets.config/v1`）のままです．`--ledger` の無い `set` と `unset` は共有側を変えます．`--ledger` は台帳の `create.*`・`transition.*`・`points.sum_children` に加え，`points.suggest.external`・`model`・`timeout_seconds` で使え，その `local/config.toml` を対象にします．共有側だけで指定できるキーの古い値は，`config unset --ledger` で削除できます．`config unset --ledger create.default_due` は共有値へ戻し，`config set --ledger create.templates.TASK ""` は共有テンプレートを明示的に打ち消します．`tui.editor`，`tui.keys.*`，`backup.mirrors` などほかのキーは，ファイルを直接編集します．個別の `tui.keys.*` 上書きはこのコマンドでは扱いません．単一ファイルで `sync.*` を指定するとエラーです．台帳はほかのコマンドと同じように選ぶので，`rs-tickets --store work config set sync.auto false` は台帳 `work` の設定を変えます．

### tui

`default_jql` は TUI が最初に使う検索条件です．優先順は，`tui --jql`，`default_jql`，`project = <最初のプロジェクト> AND statusCategory != Done ORDER BY due ASC, priority DESC, created DESC` の順です．[検索言語](query.ja.md)を参照してください．

`footer` はキー案内の段階を保存します．`full` では，画面固有の分類ごとに1行を使い，最後に共通キーを1行で表示します．端末の高さが20行未満なら，画面固有の分類を1行にまとめます．設定が無い場合や値が不明な場合は `compact` を使い，不明な値は TUI の状態行で知らせます．`F` を押すか，設定画面の «キー案内» を変えるか，`config set tui.footer VALUE` を実行すると，共通の設定ファイルへすぐ書きます．

`layout` は文字キーのプリセットを選びます．`qwerty` は上 / 下 / 左 / 右に `k` / `j` / `h` / `l` を使います．`dvorak` は同じ物理位置にある `t` / `h` / `d` / `n` を使います．ステータス遷移のショートカットは，どちらのプリセットでも `s` です．矢印キーは配列にかかわらず使えます．`rs-tickets config set tui.layout dvorak` で切り替え，TUI を開き直すと反映されます．意味の変わるキーは[キーボード配列](tui.ja.md#キーボード配列)にまとめてあります．

`[tui.keys]` の各値は，プリセットのキーを1個ずつ上書きします．値は印字可能な1文字である必要があり，空白，`:`，`1`〜`6`，`?`，`q` は使えません．解決後の5個のキーは互いに異なる必要があります．不正な `layout` は `qwerty` へ戻り，不正な個別の上書きは，そのキーだけを選択中のプリセットへ戻します．解決後に重複があれば，`[tui.keys]` の上書きをすべて無視し，選択中のプリセットを使います．どの場合も，TUI を開けなくする代わりに状態行で知らせます．検索，コマンドライン，作成欄，親課題選択の絞り込みなど，文字を入力している間は文字キーを移動として解釈しません．

### create

`default_start` は起票ダイアログを開いたローカル日付を基準にします．`today` と `+0d` はその日，`+Nd` は N 日後です．N は 0 以上の整数です．`none` は Start を空にします．`default_due` は `+Nd` または `none` を受け付け，Start を基準にします．Start が空なら，ダイアログを開いた日を基準にします．既定の `+7d` は基準の日のちょうど 7 日後です．Due を編集していない間は，Start を入力すると Start から計算し直します．

台帳では，`default_start`，`default_due`，テンプレートの各タイプを別々に，台帳の `local/config.toml`，共有のデータディレクトリの `config.toml`，組み込み既定の順で解決します．キーが無ければ継承し，`none` と台帳側の空テンプレートは継承を止める明示値です．ほかの設定を保存しても有効値を別の層へ書き写さず，変更していないテンプレート文字列の TOML 表記も保ちます．

`[create.templates]` の各キーは課題タイプで，値は起票時の Markdown 本文です．タイプ名は大文字小文字を区別せずに照合します．空白や日本語を含むタイプ名は TOML の引用符付きキーで書けます．本文が未編集の間にタイプを変えると，そのタイプのテンプレートへ差し替えます．これらの既定値とテンプレートを使うのは TUI の `:create` / `:new` だけです．CLI の `create`，`import`，`recur` は使わず，省略した必須項目を従来どおり報告します．

### transition

`set_start_date = true` にすると，カテゴリが `new` または `done` のステータスから `indeterminate` (進行中) のステータスへ課題を移したときに，開始日を，移した時点のローカル日付にします．

- 開始日が無い課題には，今日の日付を入れます．
- 開始日をあらかじめ入れてある課題は，`new` のステータスから移り，過去に一度も `indeterminate` のステータスになっていなければ，今日の日付で上書きします．
- それ以外では開始日を変えません．`indeterminate` 同士の移動，開始日がある `done` の課題の差し戻し，`new` へ戻した課題の再開が当たります．

今日が期限より後なら，ステータスは移しますが，開始日は変えずに警告を出します．CLI は標準エラー出力に，TUI は状態行に出します．期限が今日の場合は，期限を過ぎたとは扱いません．

過去に進行中になったかは，手元の DB にあるステータスの履歴と，プロジェクトのステータスの現在のカテゴリで判定します．プロジェクトから削除したステータスは数えません．台帳へ移す前の履歴も，それを持たないマシンでは数えません ([同期](sync.ja.md)を参照)．

この設定は，`rs-tickets transition` と，TUI でのすべてのステータス変更に適用します．設定は書き込むときに読み，同期では決まった日付だけを送るため，ほかのマシンの設定には左右されません．値は，台帳の `local/config.toml`，共有の `config.toml`，`false` の順で決めます．台帳 `work` 以外のすべての台帳で有効にする例:

```sh
rs-tickets config set transition.set_start_date true
rs-tickets --store work config set --ledger transition.set_start_date false
```

### points

規則は台帳の `local/config.toml` に書きます．単一ファイルの DB では，隣の `config.toml` を使います．

```toml
[points]
sum_children = true

[[points.rules]]
parent = "PROJ-12"
type = "SUBTASK"
summary = "Weekly"
points = 8
```

`parent`，`type`，`summary` のうち少なくとも 1 つを指定します．指定した条件すべてに合う最初の規則を使います．`parent` は直接の親で，旧キーも解決します．`type` は種類名または別名で，大文字小文字を区別しません．`summary` は大文字小文字を区別しない部分文字列です．`points` には 0 以上の有限な数が必要です．無効な規則は飛ばし，`rs-tickets points rules` で理由を確認できます．共有設定の規則は読みません．

規則は新しい課題の Point が空のときに，必須項目の検査より先に適用します．CLI と TUI の作成，元課題の Point が空の複製，ファイルと inbox の取り込み，Point を指定していない繰り返し課題の生成が対象です．Jira 取り込み，genesis，アーカイブの復元，操作ログの再適用では保存済みの値を使います．

`points.sum_children` は，台帳 → 共有 → 既定（`false`）の順で決まります．`config get points.sum_children` で有効値を確認できます．台帳だけで有効にするには `config set --ledger points.sum_children true` を使います．

有効にすると，子の作成，Point の変更，親の付け替えに合わせて，階層 0 の親の Point を更新します．直接の子のうち，アーカイブされていない子を合計し，完了済みの子も含めます．親の値が空か変更前の合計と一致するときだけ，値のある新しい合計を書き込みます．親の値が変更前の合計と異なる場合や，子の Point がすべて空の場合は，親の値を保ちます．階層 1 の EPIC や THEME，アーカイブや復元による変更は自動合計の対象外です．親の更新は子と同じ操作グループに入り，親の履歴と version に反映されます．

### Point の見積もり

`model`・`scale`・`timeout_seconds`・`external` は，項目ごとに台帳 → 共有 → 組み込みの既定値の順で決まります．モデル名の先頭に `-` は使えません．`command`・`guide_file`・`guide_heading` は，データディレクトリの共有の `config.toml` に書きます．この 3 項目のいずれかが台帳の `local/config.toml` にあると，見積もりはエラーで止まります．必要な設定を共有側に移し，古い値を `config unset --ledger` で削除してください．

**課題の題名・説明，親・兄弟・子の課題の題名は，設定した外部コマンド（既定は Claude Code）を通じて外部のサービスへ送られることがあります．** 送信するのは `points suggest` や `:points suggest` を実行したときだけで，外部での見積もりが必要な課題に限ります．基準と，参考にする未完了の兄弟課題の Point も渡します．コメントは送りません．CLI で `--no-estimate` を指定すると子の合計と規則だけを使います．

台帳からの外部送信を禁止するには，`rs-tickets --store work config set --ledger points.suggest.external false` を使います．CLI と TUI は子の合計と規則を使い，残りの課題を `undecided` と表示します．外部コマンドは起動せず，送信件数も表示しません．有効な値が真偽値でない場合や設定ファイルを読み取れない場合も送信を禁止します．

```toml
[points.suggest]
external = true
model = "sonnet"
guide_file = "~/estimation.md"
guide_heading = "Point の目安"
scale = [1, 2, 3, 5, 8, 13]
timeout_seconds = 180
# command = ["/path/to/estimator", "--json"]
```

- `command` は実行ファイルと引数の配列です．コマンドは空の一時ディレクトリで直接起動し，標準入力からプロンプトを受け取り，標準出力に JSON を返します．設定した引数をそのまま使い，`model` は無視します．省略すると，ツール・セッション保存・MCP の設定探索・設定ファイルの読み込みを無効にした `claude -p --model sonnet` を使い，JSON スキーマを指定します．
- `guide_file` は Markdown のパスで，先頭の `~` はホームディレクトリに展開します．省略時は，8 を約 6 時間とする相対見積もりの基準を使います．`guide_heading` を指定すると，その文字列で始まる最初の見出しから，次の同じか上の水準の見出しの手前までを使います．コードブロック内は見出しとして扱いません．基準を読めない場合や見出しが無い場合はエラーになります．
- `scale` には許可する有限で 0 以上の値を並べます．含まれない値は「判断できない」として扱います．`timeout_seconds` は 1 回の呼び出しの上限です．一度に最大 15 件を送り，最大 3 回の呼び出しを並行して実行します．

`config get/set/unset` は[上の表](#rs-tickets-config)のキーを扱います．`get` では送信可否・モデル・時間の既定値を表示し，基準の未設定項目は JSON で `null` と表示します．`scale` は TOML ファイルで設定します．

### エディタ

TUI は `e`（説明）と `c`（コメント）で外部エディタを開きます．コマンドは，空の値を飛ばしながら次の順で選びます．

1. `config.toml` の `[tui] editor`．
2. 環境変数 `VISUAL`．
3. 環境変数 `EDITOR`．
4. `vi`．

コマンドは空白でプログラムと引数に分け，一時 Markdown ファイルのパスを最後に加えます．たとえば `code -w` は `code -w /tmp/rs-tickets-editor-….md` として実行します．引用符は解釈しません．エディタは終了コード0で終わる必要があります．戻ったときにファイルが変わっていなければ「変更なし」とみなし，何も書きません．一時ファイルはモード 0600 で作り，終わったら削除します．

TUI の設定画面（`6`）で `[tui] editor` を編集できます．既存のパスでも `PATH` 上でも見つからないプログラムは受け付けません．空にするとキーを削除します．

### snapshot

`path` は，ダッシュボード用スナップショット（`rs-tickets.snapshot/v1`．[JSON 出力契約](json.ja.md)を参照）を書き出す場所です．設定すると，DB を変更するコマンドが成功するたび，また TUI から書き込むたびに，スナップショットを書き直します．`log` などの読み取り専用コマンドでは書き直しません．台帳では `path` を台帳の `local/config.toml` から読みます．そのため台帳ごとに別のスナップショットを書き，`path` の無いマシンは書き出しません．何かを取り込んだか振り直した同期の後にも書き直します．同じディレクトリの一時ファイルへ書いてから名前を付け替えます．ディレクトリは存在している必要があります．失敗は警告として表示され，書き込みはそのまま残ります．

### backup

`mirrors` には，バックアップの写しを受け取るディレクトリを並べます．ミラーごとに次のように扱います．

- ミラーの親ディレクトリが無い場合（たとえば，マウントしていないボリューム）は飛ばし，`skipped_mirrors` に記録します．コマンドは成功します．
- そうでなければ，必要に応じてディレクトリを作り，その日の DB ファイルと JSON Lines のディレクトリを普通のファイルとして一時的な名前で写してから名前を付け替え，同じ世代管理を適用します．

世代管理は，バックアップのディレクトリとそれぞれのミラーに適用し，次を残します．

- 直近14日分のバックアップの日付．
- 直近12か月それぞれの最初のバックアップの日付．

対象は `tickets-YYYYMMDD.db` という名前のファイルと `jsonl-YYYYMMDD` という名前のディレクトリだけで，ほかのものには触れません．同じ日に2回バックアップすると，その日のファイルを置き換えます．

バックアップのディレクトリ自体は `backup --dir` で指定します．省くと，台帳ではその `local/backups/` を，単一ファイルでは（`--db` で別の場所を選んでいても）OS ごとのデータディレクトリにある `backups/` を使います．台帳では `mirrors` を台帳の `local/config.toml` から読みます．ファイル名に台帳の名前は入らないので，ミラーは台帳ごとに別のディレクトリを指すようにしてください．

```toml
# ~/.local/share/rs-tickets/stores/personal/local/config.toml
[backup]
mirrors = ["/Volumes/backup/rs-tickets-backups/personal"]
```

### render

`font` は TrueType または OpenType のファイル（`.ttf`，`.otf`，`.ttc`．フェイス番号 0 を使う）です．設定した場合は，そのパスだけを使います．設定したファイルを読めない，または解析できない場合，`render` はパスを示すエラーで失敗し，既定候補へ切り替えません．

`font` を設定していない場合，OS ごとに次の順で，存在して解析できる最初のファイルを使います．

- macOS: `/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc`，`/System/Library/Fonts/Hiragino Sans GB.ttc`，`/Library/Fonts/Arial Unicode.ttf`，`/System/Library/Fonts/Supplemental/Arial Unicode.ttf`．
- Linux: `/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc`，`/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc`，`/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc`，`/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc`，`/usr/share/fonts/opentype/ipafont-gothic/ipagp.ttf`，`/usr/share/fonts/truetype/fonts-japanese-gothic.ttf`，`/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf`．最後の候補は代替用で，日本語を表示できません．
- Windows: `%WINDIR%\Fonts\YuGothM.ttc`，`%WINDIR%\Fonts\meiryo.ttc`，`%WINDIR%\Fonts\msgothic.ttc`，`%WINDIR%\Fonts\arial.ttf`．`WINDIR` が無い場合は `C:\Windows` を使います．

どの候補も使えない場合，`render` は確認した全パスを列挙し，`config.toml` に `[render] font` を設定するよう示して失敗します．有効なフォントに収録されていない文字の扱いは従来どおりです．

## `recur` を毎日実行する

`recur run` は，1日1回のスケジューラーから実行するためのコマンドです．重複を防ぐため，再実行しても安全です．スケジューラーから `rs-tickets` と対象 DB を見つけられるようにしてください．既定のデータディレクトリを使わない場合は，`--db` に絶対パスを指定します．

毎日 06:00 に実行する cron:

```cron
0 6 * * * rs-tickets --db /path/to/tickets.db recur run
```

毎日実行する launchd の `ProgramArguments` と時刻:

```xml
<key>ProgramArguments</key><array><string>/usr/local/bin/rs-tickets</string><string>--db</string><string>/path/to/tickets.db</string><string>recur</string><string>run</string></array>
<key>StartCalendarInterval</key><dict><key>Hour</key><integer>6</integer><key>Minute</key><integer>0</integer></dict>
```

毎日 06:00 に実行する Windows Task Scheduler:

```bat
schtasks /Create /SC DAILY /ST 06:00 /TN "rs-tickets recur" /TR "rs-tickets --db C:\path\to\tickets.db recur run"
```

## 環境変数

| 変数 | 意味 |
|---|---|
| `RS_TICKETS_DB` | `--db`・`--store`・台帳名付きのキーのどれも無いときの，単一ファイルの DB のパス． |
| `RS_TICKETS_STORE` | コマンドラインが台帳を指定せず，`RS_TICKETS_DB` も無いときに使う台帳の名前．[コマンドが使う台帳の決まり方](sync.ja.md#コマンドが使う台帳の決まり方)を参照． |
| `RS_TICKETS_NO_AUTO_SYNC` | 空と `0` 以外の値を設定すると，`[sync] auto = false` と同じく，書き込み・作成・TUI が背景の同期を起動しません． |
| `HOME` | Linux と macOS で使う，既定の DB とバックアップ先の基点． |
| `APPDATA` | Windows で使う，既定の DB とバックアップ先の基点． |
| `WINDIR` | Windows のフォント候補の基点．無い場合は `C:\Windows`． |
| `VISUAL`，`EDITOR` | TUI のエディタの代替（[エディタ](#エディタ)を参照）． |
| `PATH` | TUI の設定画面で入力したエディタの確認に使う． |
| `RS_TICKETS_JIRA_EMAIL`，`RS_TICKETS_JIRA_TOKEN` | `import` で使う Jira の認証情報．[Jira の取り込み](import.ja.md#jira-の取り込み)を参照． |
| `RS_TICKETS_NOW` | 現在時刻の代わりに使う RFC 3339 の時刻．テストや再現可能な例のためのもの． |

言語を指定する環境変数はありません．日本語で表示するには `--lang ja` を付けます．

## Obsidian

```toml
[obsidian]
vault_name = "MyVault"
vault_path = "~/notes/MyVault"
frontmatter_keys = ["tickets"]
exclude = [".obsidian", ".trash", "node_modules"]
opener = ""
```

`vault_name` は wikilink の URI 生成，`vault_path` は frontmatter の再帰的な逆引きに使います．`vault_path` の `~` は展開します．上記の `frontmatter_keys` と `exclude` が既定値です．`exclude` とは別に，名前が `.` で始まるディレクトリには常に降りません．`opener` が空なら OS 既定（macOS は `open`，Linux は `xdg-open`，Windows は `explorer`）を使います．opener はシェルを通さずに直接起動し，渡すのは空白・制御文字・引用符を含まない `obsidian://` の URI だけです．`RS_TICKETS_OPENER` は設定より優先し，URI を 1 引数で受け取ります．この節がなくても，説明欄にある既存の `obsidian://` URI は開けます．wikilink は表示しますが，開く URI は作りません．

台帳を使う場合，frontmatter の `TASK-12` のような値は既定の台帳の課題を（単一ファイルもこの形を読みます），`work:TASK-12` は台帳 `work` の課題を指します．各台帳は，自分の課題を指すノートだけを表示します．
