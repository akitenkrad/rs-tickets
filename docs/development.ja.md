[English](development.md) | **日本語**

# 開発

## ビルドとテスト

このプロジェクトは Rust edition 2024 を使う単一パッケージです．依存はローカルの Cargo キャッシュから取得できるため，ネットワークに接続せず検査できます．

```sh
cargo build --locked --offline
cargo fmt --check
cargo clippy --all-targets --locked --offline -- -D warnings
cargo clippy --all-targets --locked --offline --no-default-features -- -D warnings
cargo test --locked --offline
```

結合テストは常に一時 DB をアプリケーションへ渡します．`$HOME` 配下の通常の DB は使いません．

## ソース構成

| パス | 役割 |
|---|---|
| `src/main.rs` | CLI の解析，コマンドの振り分け，エラーから終了コードへの変換 |
| `src/cli.rs` | global オプションとサブコマンドの定義 |
| `src/lib.rs` | バイナリと結合テストが使うライブラリとしてモジュールを公開 |
| `src/build_info.rs` | `build.rs` が埋め込む版と git のハッシュ |
| `src/i18n.rs` | 利用者向けの英語と日本語の文言 |
| `src/error.rs` | アプリケーションエラー，安定したコード，終了状態の定義 |
| `src/clock.rs` | アプリケーション時刻とテスト用の固定時刻 |
| `src/time.rs` | jiff による日付と時刻の解釈・書式・計算．保存と表示の形を変えないための規則 |
| `src/text.rs` | 端末の表示幅に合わせた文字列の切り詰めと，ポイントの書式 |
| `src/file.rs` | 各 OS でのファイルの原子的な置き換え |
| `src/config.rs` | 選択した DB の隣にある `config.toml` を読み，コメントを保って更新する |
| `src/snapshot.rs` | 決定的なダッシュボード用スナップショットを組み立て，原子的に置き換える |
| `src/jira.rs` | 差し替え可能なクライアントで Jira JSON を取得し，`import_raw` をオフライン変換 |
| `src/markdown/` | ADF から Markdown への変換と Obsidian ノートリンクの抽出 |
| `src/archive.rs` | 決定的な JSON Lines の書き出しと復元 |
| `src/backup.rs` | オンラインバックアップ，写し，世代管理 |
| `src/model/` | DB に依存しないドメイン値と検証 |
| `src/query.rs` | 対応する JQL 部分集合の解析と，検証済み AST からバインド SQL への変換 |
| `src/views.rs` | CLI と TUI が共有する保存ビューと，そこから作る JQL |
| `src/obsidian.rs` | 説明欄の Obsidian リンクと vault の frontmatter の逆引き，opener の起動 |
| `src/commands/` | CLI 引数から store 操作と出力整形への振り分け |
| `src/output.rs` | JSON と人向けの出力の書式．端末に出す文字列の制御文字の無害化 |
| `src/doctor.rs` | DB の整合性検査と結果の整形 |
| `src/store/` | DB パスの解決，SQLite の設定，スキーマ移行，トランザクション内の永続化操作，台帳と操作ログ・git 同期・課題の取り込み |
| `src/sync/` | 操作ログの操作の形式，ハイブリッド論理時計，ID，併合の規則 |
| `src/git.rs` | 台帳の同期のために `git` コマンドを子プロセスとして実行 |
| `src/import/` | 課題ファイル（CSV・JSON・JSONL・TOML・YAML）を形式によらない取り込みのモデルに変換し，各形式の説明を持つ |
| `src/tui/` | TUI の状態・キー処理を，ratatui 描画・エディタ用の端末切り替え・イベントループから分離 |
| `src/viz/` | 暦日の座標計算，3 図の画像版・文字版，端末画像のキャッシュ，PNG 書き出し |
| `tests/all/` | 1 つの結合テスト実行ファイルから CLI と store を検査 |
| `tests/perf/` | 4,000 件で release ビルドの一覧検索時間を計測 |

## CI とリリース

CI（`.github/workflows/ci.yml`）は，整形と clippy を Linux で，テストを Linux・macOS・Windows で走らせます．Linux はテストのすべての対象（性能テストと doctest を含む）を，既定の機能と全機能の両方で走らせます．macOS はライブラリ・バイナリ・結合テスト（`--lib --bins --test all`）を両方の機能で走らせます．Windows は結合テスト 1 回に約 10 分かかるため，同じ対象を全機能で 1 回だけ走らせます．

CI は push や pull request では動きません．`v*` タグの push で始まるリリースのワークフロー（`.github/workflows/release.yml`）の最初の段として走るほか，Actions タブから手で起動できます．リリースのワークフローは続いて，タグが `Cargo.toml` の版と一致するかを確かめ，Linux（x86_64，aarch64）・macOS（Apple シリコン，Intel）・Windows（x86_64）向けのバイナリをビルドし，SHA-256 の一覧とその版の CHANGELOG の節を添えて GitHub リリースとして公開します．push の前に，`cargo fmt --all -- --check`・clippy・テストを手元で走らせてください．

リリースのタグを付ける前に，`Cargo.lock` の依存を確かめてください．`cargo audit`（`cargo install cargo-audit --locked` で入れます）が脆弱性も yanked の版も報告しないこと，`cargo update --dry-run` で互換性のある更新が出ていないかを見ます．公開するクレートには `Cargo.lock` が入るので，`cargo install rs-tickets --locked` はちょうどこの版でビルドされます．

リリースは次の順に進めます．

1. `Cargo.toml` の版を上げ，`cargo update -p rs-tickets` で `Cargo.lock` を合わせます．`CHANGELOG.md` の `## [Unreleased]` を `## [X.Y.Z] - YYYY-MM-DD` にし，リンクを `compare/v前の版...vX.Y.Z` に向けます．
2. 整形・clippy・テスト・`cargo audit`・`cargo publish --dry-run --locked` を走らせます．
3. `Release X.Y.Z` としてコミットし，`main` を push します．
4. 注釈付きのタグ `vX.Y.Z` を作って push します．これでリリースのワークフローが始まります．
5. ワークフローのすべてのジョブが成功し，GitHub リリースに 5 つのアーカイブと `SHA256SUMS` が載ったら，`cargo publish --locked` を打ちます．

crates.io への公開はワークフローに入っていません．公開は取り消せないので最後に行います．ワークフローが失敗しても，crates.io に出す前なら直してタグを付け直せます．

## テスト

`cargo test` は 3 種類のテストを走らせます．

- `src/` の単体テスト．検査するコードの隣にあります．
- `tests/all/` の結合テスト．ここのファイルはすべて 1 つのテスト実行ファイル（`tests/all/main.rs`）のモジュールです．新しいファイルは `tests/` の直下ではなくここに置き，`mod` で足してください．テストのリンクが 1 回で済みます．多くは一時的な DB に対して CLI を動かし，その多くは `RS_TICKETS_NOW` で時刻を固定します．
- `tests/perf/` の性能テスト．4,000 件とダッシュボードの既定の検索で，release ビルドの一覧検索の時間を測ります．

`cargo test --test all <モジュール>::` で 1 ファイル分を走らせられます．`cargo test -- --list` でテストの名前を一覧できます．以下の表は，`tests/all/` の各ファイルが何を確かめているかを示します．

### 課題とコマンドライン

| ファイル | 確かめていること |
|---|---|
| `create.rs` | キーの割り当て，既定値，種類の別名，標準入力からの説明，作成の履歴 |
| `edit.rs` | 全項目の編集，値の消去，何も変えない編集，`--if-version` による楽観ロック |
| `hierarchy.rs` | 正しい親と誤った親，階層の中と階層をまたぐ種類の変更 |
| `required.rs` | 作成と編集での必須項目．後から必須にした項目を含む |
| `dates.rs` | 日付の検査，開始日と期限の組，受け付ける日付の書き方，扱える日付の範囲 |
| `transition.rs` | 遷移の候補，ワークフローの規則，解決日時 |
| `labels.rs` | ラベルの追加・削除・並び・検査 |
| `links.rs` | リンクの種類と向き，`relates` の対称性，自分へのリンク |
| `comments.rs` | コメントの順序と，標準入力からのコメント |
| `pick.rs` | キーの前方一致と題での一致，その並び |
| `stats.rs` | カテゴリ・固定・期限の件数．JQL の有無の両方 |
| `tree.rs` | エピック・タスク・サブタスクの木，欠けた親，グループの集計 |
| `due_state.rs` | 期限の状態の境界と，UTC の日付をまたぐときの地域の日付 |
| `errors.rs` | 終了コードとエラーのスキーマ |
| `human_output.rs` | 人向けの表と詳細の英語版と日本語版 |
| `terminal_sanitize.rs` | 値に含まれる制御文字が，人向けの出力と TUI では無害化され，JSON ではそのまま残ること |
| `log.rs` | 最近の操作の履歴と，その時刻の形 |
| `version.rs` | `--version` がパッケージの版と git のハッシュを出すこと |
| `paths.rs` | 各 OS での既定の DB の場所と `RS_TICKETS_DB` |

### プロジェクトと設定

| ファイル | 確かめていること |
|---|---|
| `project.rs` | プロジェクトの作成，既定の種類とステータス，プロジェクトの設定コマンド |
| `priorities.rs` | プロジェクトごとの優先度，その並び，使われている名前の削除 |
| `status_remove.rs` | ステータスの削除と，拒否される場合 |
| `rename.rs` | プロジェクトの改名，以前のキー，古い DB の移行 |
| `views.rs` | CLI からの保存ビューと，TUI での利用 |
| `recur.rs` | 繰り返しの規則，日程と日付の端，何度実行しても同じ結果になること |
| `config.rs` | コメントや知らない節を残したままの `config.toml` の読み書き |
| `obsidian.rs` | 説明欄のリンク，vault の frontmatter の逆引き，opener |
| `note_links.rs` | 説明欄からのノートリンクの抽出と復号 |

### 検索言語

| ファイル | 確かめていること |
|---|---|
| `query_parse.rs` | 文法，優先順位，文字単位のエラー位置，値のバインド |
| `query_eval.rs` | 全項目と全演算子，ラベルの集合，文字列検索 |
| `query_order.rs` | 並び順，空の値，同順の扱い |
| `query_compat.rs` | ダッシュボードの検索がすべて解析・実行できること |

### スプリントと図

| ファイル | 確かめていること |
|---|---|
| `sprint_create.rs` | 既定の名前と日付，誤った日付，扱える範囲の端の日付 |
| `sprint_lifecycle.rs` | スプリントの開始，残り日数，編集，一覧 |
| `sprint_complete.rs` | バックログや別のスプリントへの持ち越しを伴う完了と，その巻き戻し |
| `sprint_membership.rs` | 課題の追加と削除，サブタスクが親に従うこと |
| `sprint_query.rs` | 課題の出力と検索でのスプリントの値 |
| `burndown.rs` | 日ごとのバーンダウンの再構成．Jira で改名されたステータスを含む |
| `planning.rs` | 2 つの表による計画とベロシティ |
| `viz_geometry.rs` | ガントチャートの暦日の座標 |
| `viz_pixels.rs` | ガントチャートとバーンダウンの画像版，画像のキャッシュ |
| `viz_text.rs` | ガントチャート・バーンダウン・進捗の文字版 |
| `render.rs` | フォントの選び方と PNG の書き出し |

### 保存・バックアップ・JSON

| ファイル | 確かめていること |
|---|---|
| `migrate.rs` | すべての旧版からのスキーマ移行と，繰り返し開いたときの挙動 |
| `doctor.rs` | 整合性の検査とその報告 |
| `backup.rs` | オンラインバックアップ，世代管理，写し |
| `export_restore.rs` | 復元後の書き出しがバイト単位で同じになること．キーの別名を含む |
| `snapshot.rs` | ダッシュボード用スナップショットを書く時機と，決定的な中身 |
| `json_contract.rs` | [JSON 出力の約束](json.ja.md) のキーの一覧が出力と一致すること |

### 課題の取り込み

| ファイル | 確かめていること |
|---|---|
| `import_file.rs` | 全形式での `import file`，既定値とその優先順位，書き込む前の検査，`--dry-run` |
| `import_formats.rs` | `import formats` とその日本語化，例がそのまま取り込めること |
| `import_inbox.rs` | `import inbox`: git によるファイルの確保，不合格のファイルと無視するファイル，2 台のマシン，`--dry-run` |
| `adf.rs` | Jira の ADF から Markdown への変換 |
| `import_convert.rs` | Jira のデータからプロジェクト・課題・コメント・リンク・スプリント・履歴への変換 |
| `import_fields.rs` | Jira のカスタムフィールドの検出と認証情報の扱い |
| `import_idempotent.rs` | 同じ Jira のデータを 2 回変換しても何も変わらないこと |
| `import_since.rs` | `--since` による Jira からの差分の取得 |

### 台帳と同期

| ファイル | 確かめていること |
|---|---|
| `sync_hlc.rs` | ハイブリッド論理時計: 単調な刻み，時計が戻ったとき，文字列の順序 |
| `sync_op.rs` | 操作がバイト単位で往復すること，知らない操作を拒否すること |
| `sync_model.rs` | 併合の規則: 後勝ちの項目と observed-remove の集合 |
| `sync_convergence.rs` | 部分的な同期や再送があってもレプリカが収束すること |
| `sync_sqlite_equivalence.rs` | SQLite への操作の適用が併合の規則と一致すること |
| `sync_oplog_rebuild.rs` | すべての書き込みコマンドが，同じ DB を作り直せる操作ログを残すこと |
| `sync_r2_determinism.rs` | 操作の適用が届く順序に左右されないこと |
| `sync_p1_review.rs` | 操作ログの細部: グループの見出し，時計の桁，ID の順序，読むだけのコマンド |
| `sync_r3_review.rs` | 連番のカウンタとスプリントの番号が，移行・復元・振り直しの後も保たれること |
| `sync_p2_ledger.rs` | `store init`，既存の DB からの genesis，`sync verify`，`sync rebuild` |
| `sync_p2_origin.rs` | 操作に載せた Jira の出所 |
| `sync_p3_git.rs` | bare リモートを介した 2 台の同期，push の競合，届かないリモート，ロック |
| `sync_p4_rekey.rs` | オフラインで衝突した課題キーとスプリントの番号の振り直しと，以前のキーで引けること |
| `sync_p5_stores.rs` | コマンドが使う台帳の決まり方と `store` コマンド |
| `sync_p6_snapshot.rs` | 台帳ごとのスナップショットとその設定 |
| `sync_p6_tui.rs` | TUI での台帳の選択と，すべての台帳をまとめた表示 |

### TUI

| ファイル | 確かめていること |
|---|---|
| `tui_list.rs` | 課題の一覧: 列，木とその折りたたみ，絞り込み，並べ替え，検索，進捗 |
| `tui_detail.rs` | 詳細画面の英語版と日本語版 |
| `tui_navigation.rs` | 画面の間と一覧の中の移動 |
| `tui_layout.rs` | 表示幅，全角文字を含む表，見出しのタブ |
| `tui_footer.rs` | フッターの表示の切り替えとその幅 |
| `tui_command.rs` | `:` のコマンド行: 解析，補完，履歴，ダイアログ |
| `tui_create.rs` | 作成のダイアログ: 種類，優先度，親 |
| `tui_properties.rs` | 詳細画面からの項目の編集 |
| `tui_actions.rs` | TUI からの書き込み，その操作者，スナップショット |
| `tui_refresh.rs` | 変更後の再読み込みと強制的な更新 |
| `tui_backlog.rs` | バックログの表示と，スプリントへの課題の追加 |
| `tui_sprint.rs` | スプリント画面とスプリントへの書き込み |
| `tui_wbs.rs` | WBS 画面，その縮尺，日付の編集 |
| `tui_calendar.rs` | カレンダー画面とその段 |
| `tui_settings.rs` | 設定画面とエディタの設定 |

### 補助

| ファイル | 中身 |
|---|---|
| `support.rs` | テストで CLI と TUI を動かすための共通の補助 |
| `sync_test_env.rs` | 同期のテスト用に分離したデータディレクトリと git の設定 |
