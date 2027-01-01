# <img src="assets/custom-cursor.png" width="32" height="32" alt=""> Custom Cursor (CC)

[简体中文](README.md) · [日本語](README.ja.md) · [English](README.en.md)

[公式サイト](https://cc.neko-tail.wang/ja.html) · [ワークショップ](https://cc.neko-tail.wang/workshop/?lang=ja) · [紹介とブラウザー体験版](https://neko-tail.wang/projects/cat-cursor/) · [体験版のソース](pages/)

<p align="center"><img src="assets/shaoye.png" width="130" alt="首をかしげるメインクーンのシャオイエ"></p>

**カーソルを動かして、シャオイエと遊んでみましょう。** 初めて CC を起動すると、シルバータビーのメインクーン「少爷（シャオイエ）」が現れます。カーソルを少し動かすと目で追い、遠くに動かすと小走りで追いかけてきます。大きく円を描くと、近道をすることもあります。

CC はデスクトップの最前面にキャラクターを描きます。いつものカーソルは見えたままで、クリックやドラッグ、スクロールはそのまま背後のアプリに届きます。ほかの人が公開したスキンを使ったり、見た目や性格、しぐさを自分で決めたりできます。

[公式サイト](https://cc.neko-tail.wang/ja.html)のデモには[トゥーン調のガレヲン](examples/galleon-cel/)を使っています。リポジトリのルートで `cat-cursor --config examples/galleon-cel/config.toml` を実行すると、のんびり歩いたり、浮島を抱えて眠ったりする姿を楽しめます。

## ダウンロードと起動

[Git のリリースページ](https://git.neko-tail.wang/aria/cat-cursor/releases) または [GitHub Releases](https://github.com/enorsona/cat-cursor/releases) からお使いの環境に合うファイルを選んでください。ZIP と tar.gz は展開してから起動します。

| 環境 | ファイル名の末尾 | 起動方法 |
| --- | --- | --- |
| macOS（Apple シリコン） | `macos-arm64.dmg` | ディスクイメージを開き、**Custom Cursor** を「アプリケーション」にドラッグしてからダブルクリック |
| macOS（Apple シリコン） | `macos-arm64.tar.gz` | ターミナルで `./cat-cursor` を実行 |
| Windows x64 | `windows-x86_64.zip` | `cat-cursor.exe` をダブルクリック |
| Linux x86_64（Hyprland） | `linux-x86_64.tar.gz` | Hyprland のセッション内で `./cat-cursor` を実行 |

起動するとメニューバーにドット絵の猫が表示されます。コマンドライン版から移行する場合は先に旧版を終了してください。ログイン時の起動を使っていた場合は、アプリ版で一度オフにしてからオンにすると起動先が更新されます。設定とスキンは共通です。アプリ版では署名を検証してアプリ全体を更新します。ターミナルからは `"/Applications/Custom Cursor.app/Contents/MacOS/cat-cursor"` も使えます。

このガイドは現在のソースコードに対応しています。配布版で使える機能は各リリースの説明をご確認ください。実行ファイルと設定フォルダーには従来の `cat-cursor` という名前を使っています。以下のコマンドは `PATH` が通っている前提です。展開先から実行する場合は、`cat-cursor` を `./cat-cursor` に、PowerShell では `.\cat-cursor.exe` に置き換えてください。

Windows では、ダブルクリックやサインイン時の自動起動でコンソールは開きません。同じログインセッションで再度ダブルクリックしても、起動中のキャラクターだけが動き続けます。起動中もコマンドラインからスキンのインストールや更新の確認ができます。

トラブルシューティングの際は、トレイから CC を終了し、展開先のフォルダーで PowerShell を開いて `.\cat-cursor.exe --debug` を実行してください。詳細ログはその起動時だけ表示されます。

## シャオイエのしぐさ

メニューバーまたはシステムトレイから CC を開きます。以前選んだスキンはそのまま引き継がれます。「スキン → メインクーン（シャオイエ）」で初期スキンに戻せます。「サイズ」で 35%～300% に調整したり、「動きをプレビュー → 鳴く（音声なし）」を試したりできます。

| マウス操作 | シャオイエの反応 |
| --- | --- |
| 左クリック | 左前足でカーソルをたたく |
| 右クリック、または Ctrl + 左クリック | 右前足でたたく |
| ホイールを押す | ジャンプして両前足を振り下ろす |
| 左ボタンでドラッグ | 前足を伸ばしてつかもうとする。ボタンを離すとまた追いかける |
| 縦または横にスクロール | スクロールの向きに転がる。Ctrl を押しながらの操作では転がらない |
| カーソルを左右に振る | 小刻みに振るとハートを散らして回り、素早く大きく振ると宙返りする |

追いかける速さは気分や距離で変わり、ドラッグ中もスキンごとの上限を守ります。カーソルが止まると、後ろ足でそっと足元を確かめ、ツールチップが見えるようにゆっくり下がります。しばらくすると、横になって昼寝を始めます。Windows と macOS では、隣のディスプレイがメイン画面の左や上にあっても、歩調を変えずに画面の境目を渡ります。

Hyprland でクリックやスクロールに反応するには、該当する evdev デバイスの読み取り権限が必要です。カーソルは追うのにクリックに反応しない場合は、マウスのデバイス権限を確認してください。

## スキンを探す・共有する

[ワークショップ](https://cc.neko-tail.wang/workshop/?lang=ja) の閲覧とダウンロードにログインは不要です。公式サイト、ワークショップ、アプリはいずれも日本語、簡体字中国語、英語に対応しています。

- **ワークショップから取り込むには**、「ワークショップ → ダウンロード一覧を更新」で ↓ の付いたスキンを選び、「スキン」で切り替えます。作者が更新すると CC から新版を取得できます。
- **ファイルから取り込むには**、「スキン → インポートとエクスポート → 取り込みフォルダを開く」で `.ccskin` を入れ、「フォルダからインストール」を選びます。同じ ID のスキンがワークショップにあっても、手元の作品は上書きされません。
- **評価やコメントの投稿には**、スキンの詳細ページで[猫尾アカウント](https://user.neko-tail.wang/)を使ってログインします。星 1～5 個で評価でき、あとから評価を変更したり、自分のコメントを削除したりできます。
- **自作スキンを公開するには**、「ワークショップ → 猫尾にログイン」から始めます。自分で開始した操作で、CC とブラウザーに表示される 8 文字のコードが一致した場合のみ承認してください。自作スキンに切り替えて「現在のスキンを公開」を選びます。更新できるのはその ID を最初に公開したアカウントだけです。ファイルを渡すだけなら「現在のスキンを書き出す」を使えます。ログインは不要です。

ネットワーク機能には `curl` が必要です。旧 LAN 版から移行した場合は再度ログインしてください。[アカウントページ](https://cc.neko-tail.wang/workshop/account?lang=ja) でデスクトップからの公開許可を取り消せます。

## AI とキャラクターを作る

[キャラクター制作ガイド](CHARACTER.md) と短い説明を AI に渡してみてください。ガイドは中国語ですが、ユーザーの言語で答えるよう AI に指示しています。

> ぜんまい仕掛けの小さなスズメを作って。近くではぴょんぴょん跳ねて、カーソルが遠くなると飛んで追いかけます。左クリックでつつき、ダブルクリックで喜んで 2 回羽ばたき、止まると翼に頭を隠します。制作ファイル一式と、読み込める .ccskin をください。

`skin.json` に大きさ、基準点、プレビュー、歩き・早歩き・走り・後退の速度を指定します。コマ送りのアニメーションには `sprite.png` と `sprite.json`、向きに応じて立体的に描くセルルックの 3D モデルには `model.json` を使います。どちらも `behavior` に操作や気分、発生確率、連続動作のルールを書けます。

リポジトリのルートで[小惑星 Orbit のサンプル](examples/orbit)を検証し、書き出してみましょう。書き出すとローカルにファイルが作成され、保存先が表示されます。アップロードは行いません。

```sh
cat-cursor --validate-skin examples/orbit
cat-cursor --share-skin examples/orbit
```

## よく使う設定

「設定 → 言語 / Language」で表示言語がすぐに切り替わります。ログイン時の起動、CC の自動更新、ワークショップから入れたスキンの自動更新は個別に設定でき、初期状態ではすべてオフです。自動更新を有効にすると起動時と以降 24 時間ごとに更新を確認します。CC 本体の更新は次回起動時に反映されます。

`[display]` の `fps_limit`、`idle_fps`、`sleep_fps` の初期値はそれぞれ 60、30、15 です。プレビューや操作への反応、後ずさりの間は通常のフレームレートに戻り、完全に非表示の間は 10 fps になります。`dynamic_fps = false` で固定できます。内蔵の猫は対応機種で GPU を使います。描画の問題を調べる際は環境変数 `CAT_CURSOR_FORCE_CPU=1` を指定してください。

`[cat.follow]` の `speed` でスキンの上限より遅くできます。0 はスキンの設定を使います。`track_path = false` なら現在のカーソル位置に向かいます。`fatigue` で疲れやすさ、`keep_distance` でカーソルとの目標距離（論理ピクセル）、`give_way_scale` で後ずさりの距離を調整できます。カーソルが突然重なっても、キャラクターは自分の速さで移動します。

CC は `--config` で指定したファイルを優先し、指定がなければ作業ディレクトリの `config.toml`、次にユーザー設定の順で探します。ユーザー設定は macOS と Linux では `~/.config/cat-cursor/config.toml`、Windows では `%APPDATA%\cat-cursor\config.toml` にあります。

次の例ではシャオイエを 85% の大きさで表示し、言語はシステムの設定に従います。インストールしたスキンの大きさは `[skin_scales]` に ID ごとに指定できます。手動で編集したら「設定 → 設定とスキンを再読み込み」を選んでください。ほかの項目は[設定例](config.example.toml)を参照してください。

```toml
[display]
language = "auto"

[skin]
active = "builtin:maine_coon"

[cat]
scale = 0.85
```

## ソースからのビルドとテスト

[Git](https://git.neko-tail.wang/aria/cat-cursor) または [GitHub](https://github.com/enorsona/cat-cursor) からソースを取得します。Rust 2024 エディション対応の安定版ツールチェーンを用意し、リポジトリのルートで次のコマンドを実行します。Windows では `.\target\release\cat-cursor.exe` で起動します。

```sh
cargo test --workspace --locked
cargo build --release --locked
./target/release/cat-cursor
```

Apple シリコン搭載の Mac で [scripts/macos/package.sh](scripts/macos/package.sh) を実行すると `dist/` に DMG ができます。[署名と更新のテスト](scripts/macos/README.md)もご覧ください。

[cat-core](crates/cat-core) は追跡と行動、[cat-render](crates/cat-render) は描画、[cat-app](crates/cat-app) は OS とワークショップとの連携を担当します。サーバーの構築とテストは[ワークショップのガイド](workshop/README.md)をご覧ください。

## ライセンスと謝辞

[MIT](LICENSE)

創作のきっかけをくださった **bitan_paul** さんに感謝します。[オリジナルの Cat Cursor デモ](https://cat-cursor-xi.vercel.app/)もぜひご覧ください。

[Windows の透明ウィンドウ](https://github.com/enorsona/cat-cursor/pull/3)を調査してくださった **exlinoex** さん、[GPU の実験結果](https://github.com/enorsona/cat-cursor/pull/5)と [macOS アプリ](https://github.com/enorsona/cat-cursor/issues/6)を共有してくださった **saddit** さんに感謝します。
