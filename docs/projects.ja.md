[English](projects.md) | **日本語**

# プロジェクト，キー，課題の種類，優先度

## 優先度の設定

各プロジェクトは，固有の順序付き優先度リストを持ちます．位置0が最も高い優先度です．新しいプロジェクトは `Highest`，`High`，`Medium`，`Low`，`Lowest` から始まりますが，名前と順序は自由に変更できます．

```sh
rs-tickets priority list TODO
rs-tickets priority add TODO "必ずやる" --position 0
rs-tickets priority move TODO "必ずやる" 1
rs-tickets priority remove TODO Medium
rs-tickets priority remove TODO Low --clear --yes
```

名前は大文字小文字を区別せずに照合し，プロジェクトに設定した表記で保存します．使用中の優先度は，`--clear` を付けない限り削除できません．`--clear --yes` を付けると，アーカイブ済みを含む全課題と定期課題テンプレートから優先度を1個の操作で消します．`--yes` を省くと対象の課題数とテンプレート数を表示し，何も変更しません．優先度リストは空にできます．

## プロジェクトキーの変更

`--yes` を省くと，変更対象になる課題・スプリント・コメント・ラベル・リンク・イベントの件数だけを表示し，DB は変更しません．

```sh
rs-tickets --db ./tickets.db project rename DEMO TODO
rs-tickets --db ./tickets.db project rename DEMO TODO --name "Todo" --yes
```

確認したコマンドは，数値の連番を変えずに `DEMO-n` を `TODO-n` へ変更します．`--json` は `rs-tickets.project-renamed/v1` を返し，`old`，`new`，`name` と対象件数を含みます．

以前のプロジェクトキーと全課題キーは別名として残ります．プロジェクトの絞り込み，親，遷移，コメント，リンク，スプリント所属など，プロジェクトキーや課題キーを受け取る引数では別名を使えます．検索式の `project`，`key`，`parent` の値も別名を解決します．出力には常に現在のキーを使います．説明文，コメント本文，過去のイベント値，Jira の生データに含まれる文字列は変更しません．

`import jira --project` に以前のプロジェクトキーを渡すと，改名後のプロジェクトと重複するため，Jira へ接続する前に拒否します．

## 課題の種類の追加と改名

```sh
rs-tickets project type add TODO THEME --hierarchy 1
rs-tickets project type add TODO TASK --hierarchy 0 --position 10
rs-tickets project type rename TODO Task TASK
```

hierarchy は `-1`，`0`，`1` のいずれかです．`--position` を省くと，既存の種類の後ろへ追加します．改名時は課題と必須項目の設定を更新し，以前の名前を別名として残します．そのため，`create --type Task` のような古い指定も使い続けられます．`EPIC` から `THEME` のように，同じ hierarchy の種類へ変更できます．

TUI で `n` を押して子課題を作る場合，hierarchy `1` の課題の下では hierarchy `0`，hierarchy `0` の課題の下では hierarchy `-1` の種類を初期値にします．同じ hierarchy に複数の種類がある場合，設定した position が最小のものを選びます．
