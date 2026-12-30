[English](sync.md) | **日本語**

# 台帳と git 同期

既定の `rs-tickets` は，1 台のマシンの 1 個の SQLite ファイルにすべてを保存します．**台帳**（ledger）を使うと，git リポジトリを介して同じチケットを複数のマシン（macOS・Linux・Windows）で読み書きでき，私用と仕事用のように互いに独立したチケットの集まりを並べて持てます．

台帳を作るまでは何も変わりません．単一ファイルはこれまでどおり使え，`--db` と `RS_TICKETS_DB` は常に同期しない単一ファイルを指します．

## 目次

- [台帳とは](#台帳とは)
- [台帳を作る・取ってくる](#台帳を作る取ってくる)
- [台帳の管理](#台帳の管理)
- [コマンドが使う台帳の決まり方](#コマンドが使う台帳の決まり方)
- [台帳名付きのキー](#台帳名付きのキー)
- [台帳をまたいで読む](#台帳をまたいで読む)
- [同期](#同期)
- [同時の編集](#同時の編集)
- [課題キーとスプリント番号の振り直し](#課題キーとスプリント番号の振り直し)
- [git の要件](#git-の要件)
- [既存の DB を台帳へ移す](#既存の-db-を台帳へ移す)
- [制限](#制限)

## 台帳とは

台帳は，git の作業ツリーでもあるディレクトリです．書き込みのたびに，書いたマシン専用の**操作ログ**へ 1 行を追記します．SQLite の DB は全マシンのログから組み立てた手元の写しにすぎません．各マシンは自分のログファイルに書き込みます．ほかのマシンの書き込みを取得・検査して取り込むには，`rs-tickets sync` を使います．

台帳はデータディレクトリ（Linux と macOS では `$HOME/.local/share/rs-tickets/`，Windows では `%APPDATA%\rs-tickets\`）の `stores/` の下に置きます．

```text
rs-tickets/
├── stores.toml                 # registered ledgers and the default (this machine only)
├── config.toml                 # settings that do not depend on the ledger
├── tickets.db                  # the single file, used when no ledger is chosen
└── stores/
    └── personal/               # one ledger = one git working tree
        ├── ledger.toml         # ledger id, name, format version (committed)
        ├── .gitattributes      # "* -text": line endings are never converted
        ├── .gitignore          # "local/"
        ├── inbox/              # files waiting for `import inbox` (optional)
        ├── ops/
        │   └── <replica-id>/   # one directory per machine; only that machine writes here
        │       ├── replica.toml          # replica id, host name, creation time
        │       ├── 0000-genesis.jsonl    # the whole state at `store init --from`
        │       └── 2026-12.jsonl         # one append-only file per month
        └── local/              # this machine only (not committed)
            ├── tickets.db      # the database built from the logs
            ├── config.toml     # snapshot, backup mirrors, and sync settings of this ledger
            ├── sync.log, sync-state.json, sync.lock
            ├── inbox-archive/  # copies of the files `import inbox` removed
            └── backups/        # `backup` output, pre-migration and pre-rebuild copies
```

マシンは，その台帳に初めて書き込んだとき（または台帳を作ったとき）に**レプリカ ID** を得ます．`replica.toml` のホスト名は表示のためだけに使います．

## 台帳を作る・取ってくる

```text
rs-tickets store init <NAME> [--from <DB>] [--remote <URL>]
rs-tickets store clone <NAME> <URL>
```

台帳の名前は `[a-z][a-z0-9-]*` に限ります．台帳は常に `<データディレクトリ>/stores/<NAME>` に作られ，`stores.toml` に登録されます．どちらのコマンドも，新しい台帳を既定にはしません．既定にするには [`store default`](#台帳の管理) を使います．

**`store init`** は台帳を作り，そのディレクトリをブランチ `main` の git リポジトリにして最初の commit を 1 つ作ります．

- `--from` を省くと，空の台帳になります．
- `--from <DB>` を付けると，既存の DB の全状態が台帳の出発点，**genesis**（`ops/<replica>/0000-genesis.jsonl`）になります．元のファイルは読むだけです．読み取り専用で写しを取り，写しの側を移行します．genesis だけから作り直した DB が写しと一致しなければならず，一致しないときはコマンドが失敗し，何も残しません．出力には，台帳にしたことで変わったもの（フィールドの時計などの同期用の記録）が並びます．
- `--remote <URL>` を付けると，その remote を `origin` として登録し，最初の commit を `main` へ push します．空のリポジトリ，たとえば README の無い新しい GitHub の private リポジトリを使ってください．push に失敗しても台帳は作られます．失敗は警告として表示され，次の同期でもう一度 push します．
- git が無くても，警告を出したうえで台帳は作られます．ただし git リポジトリにはならず，同期しません．`--remote` には git が必要です．

`--remote` なしで作った台帳には，あとから git で remote を足せます．次の `rs-tickets sync` がそこへ push します．

```sh
git -C ~/.local/share/rs-tickets/stores/work remote add origin git@github.com:me/tickets-work.git
rs-tickets --store work sync
```

**`store clone`** は，既存の台帳を remote から `<データディレクトリ>/stores/<NAME>` へ clone し，全ログから `local/tickets.db` を作って登録します．checkout の前に，取得したコミットが手元専用の `local` を追跡していないことを確認します．git が必要です．途中で失敗すると，作りかけのディレクトリを片付け，登録せずに終わります．

## 台帳の管理

```text
rs-tickets store list
rs-tickets store default <NAME>
rs-tickets store remove <NAME>
rs-tickets store which
```

| コマンド | 働き |
|---|---|
| `store list` | 登録済みの台帳を，ディレクトリ・`(default)`・remote とともに一覧します．`*` は現在のディレクトリで使われる台帳を示し，最後の行にその決まり方を示します．決まり方の判定に失敗した場合（未登録の台帳を指す `.rs-tickets.toml` など）も，理由を添えて一覧は表示します． |
| `store default <NAME>` | 登録済みの台帳を既定にします． |
| `store remove <NAME>` | 台帳を `stores.toml` から外します（既定だった場合は `default` も外します）．ディレクトリは残します． |
| `store which` | 現在のディレクトリで選ばれる台帳またはファイルと，その理由を表示します．DB は開きません． |

`stores.toml` はマシンごとのファイルで，書き換えは原子的に行います．

```toml
default = "personal"

[stores.personal]
path = "/home/me/.local/share/rs-tickets/stores/personal"

[stores.work]
path = "/home/me/.local/share/rs-tickets/stores/work"
```

`~/` で始まる `path` は `HOME` を基準に展開します．

## コマンドが使う台帳の決まり方

各コマンドは，台帳かファイルを 1 つだけ開きます．次の表で上から順に見て，最初に名前を与えたものが決めます．

| 順 | 元 | 開くもの |
|---:|---|---|
| 1 | `--db <PATH>` | その単一ファイル（同期しない） |
| 2 | `--store <NAME>` | その台帳 |
| 3 | `work:TASK-12` のような台帳名付きのキー | その台帳 |
| 4 | `RS_TICKETS_DB` | その単一ファイル（同期しない） |
| 5 | `RS_TICKETS_STORE` | その台帳 |
| 6 | 現在のディレクトリから上位へたどって最初に見つかる `.rs-tickets.toml` の `store = "<NAME>"` | その台帳 |
| 7 | `stores.toml` の `default` | その台帳 |
| 8 | 上のどれも無い | 単一ファイル `<データディレクトリ>/tickets.db` |

コマンドラインの指定（1〜3）は，常に環境変数（4・5）に勝ちます．次の組み合わせはエラー（終了コード 1）です: `--db` と `--store`，`--db` と台帳名付きのキー，`--store` と別の台帳を指すキー．`stores.toml` に無い名前を指定すると，`rs-tickets store clone <NAME> <URL>` を促して終了コード 1 で止まります．

`.rs-tickets.toml` は，仕事用のリポジトリのようなディレクトリ以下がどの台帳に属するかを示す目印です．台帳そのものではなく，キーは 1 つだけです．

```toml
store = "work"
```

TOML として不正なファイルや，`store` が無い・名前として正しくないファイルは，そのファイルを示すエラーになります．

## 台帳名付きのキー

課題キーを受け取る引数には，どれも台帳名を付けられます．`work:TASK-12` は台帳 `work` の `TASK-12` で，このキーは台帳の選択も兼ねます（上の 3 段目）．台帳名の無いキーは，コマンドが使う台帳で探します．台帳が違えば，同じキーのプロジェクトがあってかまいません．

```sh
rs-tickets show work:TASK-12
rs-tickets transition work:TASK-12 Done
```

1 つのコマンドで 2 つの台帳には触れません．`rs-tickets link personal:TASK-1 relates work:TASK-2` は拒否されます．台帳をまたぐリンクと親子関係は扱わないためです．

Obsidian の frontmatter（[設定](configuration.ja.md#obsidian)を参照）では，`TASK-12` のような台帳名の無いキーは既定の台帳の課題を，`work:TASK-12` は台帳 `work` の課題を指します．

## 台帳をまたいで読む

`list`・`stats`・`pick` は `--all-stores` を受け付けます．

```sh
rs-tickets list --all-stores --jql "statusCategory != Done ORDER BY due"
rs-tickets stats --all-stores
rs-tickets pick deploy --all-stores
```

- 登録済みのすべての台帳を読みます．結果を合わせてから，並べ替えと `--limit` を適用します．
- キーは台帳名付き（`work:TASK-12`）で表示します．JSON ではキーは台帳名なしのままで，各課題に `store` 欄が付きます．`stats` は台帳ごとの値と合計を返します（`rs-tickets.stats-all-stores/v1`）．[JSON 出力契約](json.ja.md)を参照してください．
- 開けない台帳は，標準エラー出力に警告を出して飛ばします．
- 台帳が 1 つも登録されていなければ，単一ファイルを読みます．
- `--all-stores` は `--db`・`--store` と併用できません．書き込みのコマンドが複数の台帳に作用することはありません．

TUI では `A` で全台帳を表示し，`L` で台帳を切り替えます．[端末 UI](tui.ja.md#台帳) を参照してください．

## 同期

### 書き込みのたびに自動で

台帳の中では，成功した書き込みのコマンド（と TUI からの書き込み）のたびに次を行います．

1. 操作をこのマシンのログへ追記し，手元の DB に反映する．
2. ログファイルを手元の git リポジトリへ commit する．
3. `rs-tickets sync` を切り離した背景プロセスとして起動し，すぐに戻る．

2 と 3 が書き込みを失敗させることはありません．git が無い場合，書き込みは保たれ，後の同期で commit されます．このとき警告を表示します．同期に失敗すると，失敗を `local/sync.log` と `local/sync-state.json` に記録し，同期が成功するまで，以後のコマンドのたびに 1 行の警告を表示します．

背景の同期が起動するのは，台帳に remote があり，`[sync] auto` が `false` でなく，`RS_TICKETS_NO_AUTO_SYNC` が未設定（または `0`）のときだけです．

課題やスプリントを作るときは，先に他のマシンの書き込みを短時間だけ fetch して取り込みます（上限は `[sync] create_fetch_timeout_ms`，既定 3 秒）．新しい番号を他のマシンの番号の後に続けるためです．fetch が遅い・失敗した・別の同期が実行中のときは，fetch なしで作成を続けます．

### `sync`

```text
rs-tickets sync
rs-tickets sync status
rs-tickets sync verify
rs-tickets sync rebuild
```

`sync` は前景で動きます．fetch したコミットを検査し，残っていた手元の書き込みを commit してから merge します．次に，他のマシンの新しい操作を反映し，このマシンが受け持つ振り直しを行い（[後述](#課題キーとスプリント番号の振り直し)），push します．他のマシンが先に push していたら fetch からやり直します（push は 3 回まで）．取り込んだ操作グループの数と push した commit の数を表示します．remote が無ければ commit だけを行います．

最上位の `local` は，手元のデータ専用です．同期元のコミットがこの名前を追跡している場合，大文字小文字や種類（ディレクトリ，ファイル，シンボリックリンク，submodule）を問わず，merge や push の前に止まります．同期元のブランチの先端からその項目を取り除き，再実行してください．背景の同期，起票前の取り込み，inbox の取り込みにも同じ検査を行います．

1 つの台帳で同時に走る同期は 1 つだけです（`local/sync.lock` の OS のファイルロック）．ロックを取れなかった同期は，実行中の同期にもう 1 周するよう頼み，`busy` と報告します．同期で何かを取り込んだか振り直した場合は，その台帳のスナップショットを書き直します．

| コマンド | 働き |
|---|---|
| `sync status` | remote，まだ remote に無い commit の数，最後の成功と失敗，最近の振り直し，既知の全レプリカ（ホスト名と最後の時計の値）を表示します． |
| `sync verify` | ログから一時 DB を作り直し，手元の DB と比べます．違いがあれば一覧し，終了コード 1 で終わります．手元の `HEAD` がすでに `local` を追跡していれば，標準エラーに警告を出します． |
| `sync rebuild` | 手元の DB を，ログから作り直したものに置き換えます．古い DB は `local/backups/pre-rebuild-<時刻>.db` に残します．このマシンにしか無いもの（Jira の生データ，genesis より前の履歴，レプリカ ID）は引き継ぎます．DB が壊れたときに使います． |

4 つとも台帳が必要です．`--db` や `RS_TICKETS_DB` では失敗します．

### 設定

同期の設定は台帳の `local/config.toml` に置き，[`rs-tickets config`](configuration.ja.md#rs-tickets-config) で変えられます．

```toml
[sync]
auto = true                    # false: writes do not start a background sync
tui_fetch_minutes = 5          # how often the TUI starts a background sync; 0 turns it off
tui_import_inbox = false       # import the inbox when the TUI opens or switches ledgers
create_fetch_timeout_ms = 3000 # how long a create waits for the fetch before it
```

| キー | 既定値 | 意味 |
|---|---|---|
| `sync.auto` | `true` | `false` にすると，書き込みの後・作成の前・TUI からの背景の同期を止めます．`rs-tickets sync` は使えます． |
| `sync.tui_fetch_minutes` | `5` | TUI を開いている間の背景の同期の間隔．`0` で定期の同期を止めます（起動時の同期は行います）． |
| `sync.tui_import_inbox` | `false` | `true` にすると，TUI の起動時と台帳の切り替え時に，背景の同期が先に inbox を取り込みます．定期の同期では取り込みません． |
| `sync.create_fetch_timeout_ms` | `3000` | 課題やスプリントを作る前の fetch の上限． |

## 同時の編集

2 台のマシンが同じ台帳をオフラインで編集してもかまいません．ログが出会うと，操作が届く順序によらず，すべてのマシンが同じ状態になります．操作はハイブリッド論理時計（壁時計の時刻・カウンタ・レプリカ ID）で順序づけます．

- 課題の各項目（題・説明・状態・優先度・日付・ポイント・親・アーカイブ）は，最後に書かれた値が残ります．2 台が 1 つの課題の別々の項目を編集すれば，両方の変更が残ります．
- ラベル・リンク・スプリントの所属は集合として扱います．2 台で同時に追加と削除をした場合は，追加が残ります．
- 別々のマシンで書いたコメントは，すべて残ります．
- 保存ビューと定期課題の定義は，最後に書かれた定義で丸ごと置き換わります．
- ワークフローの検査は，操作を作るときにだけ行い，合流のときには行いません．そのため，合流の結果としてワークフローが許さない状態になることがあります．その場合も元には戻しません．

`--if-version` は，コマンドを実行した時点でこのマシンが知っている版と比べます．

undo はありません．誤りは通常の書き込みで修正し，`local/backups/` の日次バックアップに以前の状態を残します．

## 課題キーとスプリント番号の振り直し

課題キー（`TASK-12`）とスプリント番号は，台帳の中で連番です．同期せずに課題を作った 2 台のマシンは，同じ番号を振ることがあります．ログが出会うと次のようになります．

1. その番号を名乗った時計の値が最も早い課題が，番号を保ちます．どのマシンでも判断は同じです．
2. もう一方の課題は，振り直されるまで `TASK-12~7Q2C`（内部 ID の末尾 4 文字）という仮のキーで表示され，このキーで指定できます．
3. もう一方の課題を振り直すのは，それを作ったマシンだけです．次の同期の後か，次の書き込みのコマンドの前に，空いている次の番号へ振り直します．仮のキーは別名として残るので，`rs-tickets show TASK-12~7Q2C` は引き続き使えます．`TASK-12` は番号を保った課題を指します．
4. 振り直しは，標準エラー出力（`TASK-12~7Q2C → TASK-15`），`sync --json`（`rekeyed`），`sync status` で知らせます．背景の同期が行った振り直しは，次のコマンドが 1 回だけ知らせます．

スプリントも同じ規則です．振り直されるまで，もう一方のスプリントは `12~7Q2C` と表示されます．コマンドラインのスプリント番号は番号を保ったスプリントを指します．TUI では，もう一方のスプリントも開いて計画し，完了できます．

別名が 2 つ以上の課題を指しうる場合，コマンドは候補を示して終了コード 1 で止まります．

## git の要件

- `git` コマンドが `PATH` にあること．rs-tickets は子プロセスとして git を呼びます．Windows では Git for Windows があれば足ります．
- 認証は，利用者の git の設定（SSH 鍵・資格情報ヘルパなど）をそのまま使います．rs-tickets は `GIT_TERMINAL_PROMPT=0` を設定するので，資格情報が無いと入力を待たずに同期が失敗します．台帳のディレクトリで `git fetch` が対話なしで通ることを確かめてください．
- commit の作者は `rs-tickets <replica-id>@rs-tickets.invalid` です．利用者の名前やメールアドレスは台帳の履歴に入りません．commit のフックは飛ばし，push のフックは実行されます．
- 台帳はブランチ `main` を使います．remote は空から始め，private にしてください．

## 既存の DB を台帳へ移す

単一ファイルを `personal` という台帳へ移し，2 台目のマシンを加える手順です．

1. **DB をバックアップする．**

   ```sh
   rs-tickets backup --dir ~/rs-tickets-before-ledger
   ```

2. **空の private リポジトリを作る．** GitHub（など）に，README なしで作ります．

3. **DB から台帳を作る．** 元のファイルは読むだけです．

   ```sh
   rs-tickets store init personal \
     --from ~/.local/share/rs-tickets/tickets.db \
     --remote git@github.com:me/tickets-personal.git
   ```

4. **既定の台帳にする．** `--store` を付けないコマンドがこの台帳を使うようになります．

   ```sh
   rs-tickets store default personal
   rs-tickets store which
   ```

5. **台帳ごとの設定を移す．** 台帳では，`[snapshot]` と `[backup]` をデータディレクトリの `config.toml` ではなく，台帳の `local/config.toml` から読みます（[設定](configuration.ja.md#台帳の設定)を参照）．スナップショットの出力先を設定し直します．

   ```sh
   rs-tickets config set snapshot.path ~/notes/Dashboard/_data/rs-tickets.snapshot.json
   ```

   `--dir` を省いた `backup` は，台帳の `local/backups/` に書くようになります．`[backup] mirrors` を使っているなら，`~/.local/share/rs-tickets/stores/personal/local/config.toml` へ手で書いてください．その台帳専用のディレクトリを指すようにします（例: `mirrors = ["/Volumes/backup/rs-tickets-backups/personal"]`）．`--db` を渡す・`RS_TICKETS_DB` を設定する定期実行は，古いファイルを使い続けます．`--store personal` に変えるか，指定を外してください．

6. **2 台目のマシンで，** 同じ版の rs-tickets を入れ，リポジトリからの `git fetch` が対話なしで通ることを確かめてから，次を実行します．

   ```sh
   rs-tickets store clone personal git@github.com:me/tickets-personal.git
   rs-tickets store default personal
   ```

   そのマシンでもスナップショットを書くなら，`snapshot.path` を設定します．設定の無いマシンは書き出しません．

移した後は，古い `tickets.db` に書き込まないでください．書き込んでも台帳には届きません．バックアップとしては使えます．

Jira の生データ（`import_raw`）と，移す前に記録された課題の履歴は genesis に含まれません．`store init` を実行したマシンの DB にだけ残ります（そこでの `sync rebuild` も引き継ぎます）．他のマシンでは，各課題の履歴は移した時点から始まります．

## 制限

- **課題の物理削除はありません．** 課題の削除はアーカイブで表します．
- **台帳をまたぐリンクと親子関係はありません．** 1 つのコマンドで 2 つの台帳のキーは指定できません．
- **`import jira` と `restore` は台帳では使えません．** 操作ログを通さずに書くためです．`--db` で単一ファイルに対して実行してください．`import file` と `import inbox` は操作ログを通して書くので，台帳で使えます（[課題ファイルの取り込み](import.ja.md#課題ファイルの取り込み)）．
- **バックアップは台帳ごとです．** `--dir` を省いた `backup` は，台帳の `local/backups/` に書きます．ファイル名（`tickets-YYYYMMDD.db`，`jsonl-YYYYMMDD/`）に台帳の名前は入らないので，各台帳の `[backup] mirrors`（その `local/config.toml`）は，`/Volumes/backup/rs-tickets-backups/personal` のように台帳ごとに別のディレクトリを指すようにしてください．
- **新しい形式に出会うと同期が止まります．** この版が知らない操作に出会うと，rs-tickets の更新を求めて同期を止めます．飛ばすことはしません．新しい形式の `ledger.toml` は拒否します．
