[English](configuration.md) | **日本語**

# 設定

`rs-tickets` はすべてのデータを1個の SQLite ファイルに保存します．任意の設定は，そのファイルの隣にある `config.toml` に書きます．

## DB の場所

DB は次の優先順で選びます．

1. `--db PATH`．
2. 環境変数 `RS_TICKETS_DB`．
3. Linux と macOS では `$HOME/.local/share/rs-tickets/tickets.db`，Windows では `%APPDATA%\rs-tickets\tickets.db`．

ファイルと親ディレクトリは，最初に使うときに作られます．既定のデータディレクトリは，Linux と macOS では `$HOME/.local/share/rs-tickets/`，Windows では `%APPDATA%\rs-tickets\` です．内容は次のようになります．

```text
rs-tickets/
├── tickets.db        # the database (SQLite, WAL mode)
├── config.toml       # optional settings
└── backups/          # `backup` output and pre-migration copies
```

古いスキーマの DB を開くと，まず DB と同じディレクトリの `backups/pre-migrate-v<N>-<時刻>.db` に写しを書き，それから移行します．

## config.toml

設定ファイルは，常に選んだ DB と同じディレクトリにある `config.toml` です．`--db ./work/tickets.db` なら `./work/config.toml` です．ファイルが無ければ，すべての設定が既定値になります．ファイルが不正な場合や値の型が違う場合，そのファイルを読むコマンドは，キー名を示す `invalid` エラーで失敗します．

キーはすべて任意です．

```toml
[tui]
default_jql = "project = DEMO AND statusCategory != Done ORDER BY due ASC"
editor = "code -w"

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
| `snapshot.path` | 文字列 | `--out` を省いた `snapshot` と，書き込みごとの自動スナップショット | 自動スナップショットなし |
| `backup.mirrors` | 文字列の配列 | `backup` が作る追加の写し | ミラーなし |
| `render.font` | 文字列 | `render` の PNG に描く文字 | 下記の OS 別候補で最初に使えるもの |

`snapshot.path`，`backup.mirrors`，`render.font` の相対パスは，`config.toml` のディレクトリではなく，コマンドを実行したときのカレントディレクトリを基準に解決されます．絶対パスで書いてください．

ファイルはコマンドのたびに読むため，読み直しの操作はありません．プログラム自身が書き込む設定は，TUI の設定画面から変える `tui.editor` だけです．この書き込みでは，コメント・書式・未知の節を保ちます．

### tui

`default_jql` は TUI が最初に使う検索条件です．優先順は，`tui --jql`，`default_jql`，`project = <最初のプロジェクト> AND statusCategory != Done ORDER BY due ASC, priority DESC, created DESC` の順です．[検索言語](query.ja.md)を参照してください．

### エディタ

TUI は `e`（説明）と `c`（コメント）で外部エディタを開きます．コマンドは，空の値を飛ばしながら次の順で選びます．

1. `config.toml` の `[tui] editor`．
2. 環境変数 `VISUAL`．
3. 環境変数 `EDITOR`．
4. `vi`．

コマンドは空白でプログラムと引数に分け，一時 Markdown ファイルのパスを最後に加えます．たとえば `code -w` は `code -w /tmp/rs-tickets-editor-….md` として実行します．引用符は解釈しません．エディタは終了コード0で終わる必要があります．戻ったときにファイルが変わっていなければ「変更なし」とみなし，何も書きません．一時ファイルはモード 0600 で作り，終わったら削除します．

TUI の設定画面（`4`）で `[tui] editor` を編集できます．既存のパスでも `PATH` 上でも見つからないプログラムは受け付けません．空にするとキーを削除します．

### snapshot

`path` は，ダッシュボード用スナップショット（`rs-tickets.snapshot/v1`．[JSON 出力契約](json.ja.md)を参照）を書き出す場所です．設定すると，DB を変更するコマンドが成功するたび，また TUI から書き込むたびに，スナップショットを書き直します．同じディレクトリの一時ファイルへ書いてから名前を付け替えます．ディレクトリは存在している必要があります．失敗は警告として表示され，変更は取り消されません．

### backup

`mirrors` には，バックアップの写しを受け取るディレクトリを並べます．ミラーごとに次のように扱います．

- ミラーの親ディレクトリが無い場合（たとえば，マウントしていないボリューム）は飛ばし，`skipped_mirrors` に記録します．コマンドは成功します．
- そうでなければ，必要に応じてディレクトリを作り，その日の DB ファイルと JSON Lines のディレクトリを普通のファイルとして一時的な名前で写してから名前を付け替え，同じ世代管理を適用します．

世代管理は，バックアップのディレクトリとそれぞれのミラーに適用し，次を残します．

- 直近14日分のバックアップの日付．
- 直近12か月それぞれの最初のバックアップの日付．

対象は `tickets-YYYYMMDD.db` という名前のファイルと `jsonl-YYYYMMDD` という名前のディレクトリだけで，ほかのものには触れません．同じ日に2回バックアップすると，その日のファイルを置き換えます．

バックアップのディレクトリ自体は `backup --dir` で指定します．省くと，`--db` で別の場所を選んでいても，OS ごとのデータディレクトリにある `backups/` を使います．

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
| `RS_TICKETS_DB` | `--db` が無いときの DB のパス． |
| `HOME` | Linux と macOS で使う，既定の DB とバックアップ先の基点． |
| `APPDATA` | Windows で使う，既定の DB とバックアップ先の基点． |
| `WINDIR` | Windows のフォント候補の基点．無い場合は `C:\Windows`． |
| `VISUAL`，`EDITOR` | TUI のエディタの代替（[エディタ](#エディタ)を参照）． |
| `PATH` | TUI の設定画面で入力したエディタの確認に使う． |
| `RS_TICKETS_JIRA_EMAIL`，`RS_TICKETS_JIRA_TOKEN` | `import` で使う Jira の認証情報．[Jira の取り込み・書き出し・バックアップ](import.ja.md)を参照． |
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
