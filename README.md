# clowdermeet

clowdermeet is a meeting app that you host yourself, made for shows with one or two people and an AI that takes part by voice. It is an early prototype: there is no AI and no TLS yet, so run it only on your own machine. All documents are in Japanese.

自分のマシンで動かす会議アプリです。1人か2人の出演者と、声で参加する AI とで番組を作るために作っています。Web ブラウザか macOS のデスクトップアプリで会議に参加します。どちらでも、同じことができます。

## できること

今できること:

- メールアドレスとパスワードでログインする。アカウントは管理者が作る
- 会議を作り、アカウントのある人を招待し、招待リンクを送る。リンクは会議ごとに1つで、全員が同じものを使う
- アカウントのない人も、リンクからゲストとして参加する。すぐに入れるか、ホストの許可を待つか、入れないかは、会議ごとに選べる
- 会議で話し、カメラの映像と画面を見せる
- 録音する。参加者ごとの音声ファイルと、全員をまとめた音声ファイルが残る
- 録画する。録音に加えて、全員を並べた映像のファイルが残る
- 録音と録画を再生し、保存する。通話中もできる

まだできないこと（予定）:

- AI の参加、文字起こしと要約、https での配置

機能ごとの状態は [docs/design/README.md](docs/design/README.md) の表に、Web クライアントとデスクトップアプリの細かい違いは [docs/design/screens.md](docs/design/screens.md#クライアントごとに違うところ) にあります。

## 使う前に

早い段階の試作です。自分のマシンの中だけで使い、外から届くようにしないでください。

- アプリは https と wss を受けません。パスワード、ログインの情報、招待リンク、録画のファイルは、暗号化されずに流れます。デスクトップアプリと録音の部品は、https と wss に接続することもできません。
- 最初の設定では、どのポートも `127.0.0.1` だけで待ち受けます。この設定は変えないでください。

## 必要なもの

動作を確かめたのは、Apple シリコンの Mac の macOS 27 と Docker Desktop だけです。

- Docker Desktop
- Rust 1.100 以上
- Node.js 26 以上と pnpm 12.18.0
- Xcode の Command Line Tools。Xcode が入っていても要ります。`.cargo/config.toml` が、ビルドに使う `DEVELOPER_DIR` を `/Library/Developer/CommandLineTools` にしているためです。シェルで `DEVELOPER_DIR` を設定すると、そちらを使います

デスクトップアプリは macOS 用です。最初のビルドと起動では、依存するライブラリとコンテナイメージをダウンロードします。ディスクは、ビルドの結果とイメージで約13 GB、下のテストまで動かすと約28 GB 使います。

## 起動する

リポジトリのフォルダで実行します。

```sh
pnpm install
pnpm --filter @clowdermeet/web build
pnpm stack:up
cargo run --locked -p clowdermeet-server
```

`pnpm stack:up` は、設定ファイル `.env` がなければ作り、PostgreSQL、LiveKit、Redis、Egress のコンテナを起動します。サーバーが `listening on http://127.0.0.1:8787` と表示したら、別のターミナルで Web クライアントを起動します。

```sh
pnpm dev:web
```

### 最初のアカウントを作る

会議を作るには、アカウントが要ります。もう1つのターミナルで、自分のメールアドレスを付けて実行します。サーバーは動かしたままにします。

```sh
cargo run --locked -p clowdermeet-server -- admin-link owner@example.com
```

パスワードを設定するページのアドレスが1行出ます。ブラウザで開いて、15文字以上のパスワードを決めると、ログインした状態になります。アドレスは1回だけ使え、期限は3日です。メールは送りません。メールアドレスはログインの名前として使うだけです。

- このコマンドで作ったアカウントは、どれも管理者になります。ほかの人のアカウントは、ログインしてから「アカウント管理」（http://127.0.0.1:5183/accounts）で作ります。デスクトップアプリからも作れます。画面に出るパスワード設定用リンクを、本人に渡します。
- ほかの人がパスワードを忘れたときは、「アカウント管理」で新しいパスワード設定用リンクを発行して渡します。発行すると、前のパスワードと、その人のログインは、すぐに使えなくなります。
- 管理者が自分のパスワードを忘れたときは、このコマンドをもう一度実行します。前のパスワードと、そのアカウントのログインは、すぐに使えなくなります。
- ほかの人のアカウントには、このコマンドを使わないでください。前からあるアカウントのメールアドレスで実行すると、そのアカウントは管理者になり、停止中なら再開します。管理者から普通のアカウントに戻す機能はありません。
- 名前は、初めはメールアドレスの `@` より前の部分です。「設定」で変えられます。

### 使ってみる

http://127.0.0.1:5183 を開いてログインし、「新しいミーティング」から会議を作ると、招待リンクが出ます。リンクも `127.0.0.1` なので、開けるのは同じマシンの中だけです。

1台のマシンでゲストも試すには、別のブラウザか、シークレットウィンドウでリンクを開きます。新しい会議では、ゲストは参加をリクエストして待ちます。ホストは、会議に参加してから許可します。参加している間は、待っている人の数が、ブラウザのタブの名前か、Dock にあるデスクトップアプリのアイコンに出ます。音は鳴りません。

`.env` の `WEB_ORIGIN` を `http://127.0.0.1:8787` に変えてサーバーを起動し直すと、ビルドした Web クライアントをサーバーが配ります。そのときは `pnpm dev:web` は要らず、http://127.0.0.1:8787 を開きます。上のアドレスの `5183` も `8787` に読み替えてください。

### デスクトップアプリ

次のコマンドで起動します。

```sh
cargo run --locked -p clowdermeet-desktop
```

メールアドレスとパスワードを入力すると、ログインします。会議を作る、一覧から参加する、録画を再生して保存する、アカウントを管理する、といった操作は、どれもアプリの中でできます。「ブラウザでログイン」を押すと、代わりにブラウザでログインして、アプリを許可できます。ログインしなくても、「リンクで参加」で招待リンクを貼り付ければ、ゲストとして参加できます。

ログインは macOS のキーチェーンに残ります。アプリを終了しても、次に開いたときはログインしたままです。

#### マイク、カメラ、画面の許可

macOS は、初めてマイクを使うとき（参加する前の画面を開いたとき）と、初めてカメラを入れるときに、使ってよいかを尋ねます。許可しなくても、聞くだけで参加できます。あとで変えるときは、システム設定の「プライバシーとセキュリティ」の「マイク」と「カメラ」を開きます。ターミナルから起動したアプリは、ターミナルの名前で出ることがあります。

画面を共有するときは、macOS の選択画面で、見せるウィンドウか画面を選びます。macOS 14 以上が要ります。

#### 起動するときの設定

`--` のあとに付けます。

```sh
cargo run --locked -p clowdermeet-desktop -- --save-to ~/Downloads
```

| 書き方 | すること |
|---|---|
| 招待リンク | その会議に参加する前の画面から始める |
| `--server アドレス` | 使うサーバー。書かなければ `http://127.0.0.1:8787` |
| `--save-to フォルダ` | 録画のファイルを、場所を尋ねずにこのフォルダに保存する。フォルダは先に作っておく。同じ名前のファイルがあれば、`mixed 2.wav` のように番号を付ける |
| `--devices synthetic` | マイク、カメラ、画面の代わりに、合成した音と映像を使う。macOS は許可を求めず、スピーカーからも音は出ない。1台のマシンで試すときに使う |

ほかの書き方は、`apps/desktop/src/options.rs` の先頭にあります。

## 止める

サーバーと `pnpm dev:web` は Ctrl-C で止めます。コンテナは次のコマンドで止めます。データベースの中身、録画、`.env` は残ります。

```sh
pnpm stack:down
```

## ログインのなかった版から更新する

アカウントとログインが入る前の版を使っていた場合だけ、読んでください。サーバーを更新すると、データベースの表が変わります。**先に写しを取っておかなければ、元に戻せません。** 会議をしている間は更新しないでください。

1. サーバーと `pnpm dev:web` を Ctrl-C で止めます。サーバーが動いていると、表は変わりません。
2. コンテナは動かしたまま、データベースの写しを取ります。止まっているときは、先に `pnpm stack:up` で起動します。写しには会議と参加した人の名前が入っているので、公開しないでください。

   ```sh
   docker compose --env-file .env -f infra/compose.yaml exec -T postgres pg_dump -U clowdermeet clowdermeet > ~/clowdermeet-backup.sql
   ```

3. 新しい版で、ビルドとコンテナの起動をやり直します。`pnpm stack:up` は LiveKit のコンテナを作り直します。作り直さないと、退出させた人がすぐに戻れることがあります。

   ```sh
   pnpm install
   pnpm --filter @clowdermeet/web build
   pnpm stack:up
   ```

4. サーバーは止めたまま、自分のメールアドレスを付けて `admin-link` を実行します（[最初のアカウントを作る](#最初のアカウントを作る)）。表はこのときに変わります。
5. サーバーと `pnpm dev:web` を起動し、4 で出てきたアドレスをブラウザで開いて、パスワードを決めます。`WEB_ORIGIN` を `http://127.0.0.1:8787` にしているときは、`pnpm dev:web` は要りません。
6. デスクトップアプリをビルドし直します。前の版のアプリは使えません。

| 前からあるもの | 更新のあと |
|---|---|
| 録音と録画のファイル | そのまま残る |
| 録画のある会議 | 残る。最初に `admin-link` を実行したアカウントがホストになり、ホームに出る。それまでは、だれのものでもない |
| 録画のない会議 | 消える |
| 招待リンク | どれも使えなくなる。会議ごとに新しいリンクが1つできる |
| 参加中の人 | 通話から出る。新しいリンクからもう一度参加する |

### 前の版に戻す

2 の写しと、前の版のプログラムの両方が要ります。データベースは写しを取ったときの中身に戻り、更新のあとに作ったアカウントと会議は消えます。更新のあとの録画は、ファイルだけが残ります。

1. サーバーと `pnpm dev:web` を Ctrl-C で止めます。
2. コンテナは動かしたまま、今のデータベースを消して、写しを入れます。何も表示されなければ、終わりです。サーバーが動いていると、エラーになり、何も変わりません。

   ```sh
   docker compose --env-file .env -f infra/compose.yaml exec -T postgres sh -c \
     'dropdb --if-exists -U clowdermeet clowdermeet && createdb -U clowdermeet clowdermeet && psql -q -o /dev/null -v ON_ERROR_STOP=1 -U clowdermeet clowdermeet' \
     < ~/clowdermeet-backup.sql
   ```

3. プログラムを前の版に戻し、[起動する](#起動する)の手順をやり直します。

## 録画と設定の場所

| もの | 場所 |
|---|---|
| 録音と録画 | `recordings/`。録画ごとに1つのフォルダ。中のファイルは [docs/design/recording.md](docs/design/recording.md) に |
| 設定、鍵、パスワード | `.env`。項目の説明は `.env.example` に。公開しないこと |
| アカウント、会議、招待リンク、録画の一覧 | PostgreSQL。Docker のボリューム `clowdermeet-dev_postgres` |

アプリには、会議と録画を消す機能がありません。

## テスト

Docker が要ります。先に `pnpm install` と `pnpm stack:up` を一度実行して、コンテナイメージを取っておきます。

```sh
cargo test --locked --workspace
pnpm --filter @clowdermeet/web typecheck
pnpm --filter @clowdermeet/web test
```

全体をつなぐテストは、別の名前とポートでコンテナを起動し、終わると消します。Playwright の Chromium を使います。

```sh
pnpm --filter @clowdermeet/web exec playwright install chromium
scripts/e2e.sh quick
```

| 名前 | 確かめること | 時間 |
|---|---|---|
| `quick` | 最初のアカウントから、次の日に録画を見るまで。だれが何をできるか | 約5分 |
| `parity` | Web クライアントでできることを、どれもデスクトップアプリでできること | 約5分 |
| `failure` | LiveKit、Egress、ネットワーク、サーバーが途中で止まったとき | 約6分 |
| `long` | 30分の会議と録画 | 約33分 |

このテストは、映像と音のずれや途切れをミリ秒の単位で測ります。同じマシンで重い処理が動いていると、不合格になることがあります。

サーバー、録音の部品、Web クライアント、デスクトップアプリをコンテナと一緒に確かめるテストは、`scripts/with-stack.sh` の先頭に書いています。テストに使う声と映像は、どれも合成したものです。

macOS の部品を使う部分には、確かめるためのプログラムもあります。どれもウィンドウを表示せず、音を出さず、macOS の許可も要りません。

```sh
cargo run --locked -p clowdermeet-desktop --example password_native
cargo run --locked -p clowdermeet-desktop --example player_native
cargo run --locked -p clowdermeet-desktop --example ime_native -- target/ime.png
```

| 名前 | 確かめること |
|---|---|
| `password_native` | パスワードの欄。約30秒 |
| `player_native` | 録画の再生。ファイルを付けると、それも再生する。約1分 |
| `ime_native` | 日本語の入力 |

`screen_native` は別です。macOS の選択画面を開き、画面の収録の許可を求めることがあります。Mac の前にいるときだけ起動してください。

## 見本のデータで画面を見る

画面の見た目は、会議に参加しなくても確かめられます。サーバー、コンテナ、カメラ、マイクは要りません。中身は見本で、まだ使えない AI の部分も出ます。

Web クライアントは、`pnpm dev:web` を起動して http://127.0.0.1:5183/gallery を開きます。画面の一覧が出ます。`/gallery/room` のように名前を付けると、その画面が開きます。ログインと一緒に加わった画面も、`/gallery/home` や `/gallery/login` のように開けます。デザインの図にある画面では、図にないボタンなどが隠れています。アドレスの最後に `?additions` を付けると出ます。ビルドした Web クライアントには、この一覧は入りません。

デスクトップアプリは、画面を画像に書き出します。ウィンドウは開きません。

```sh
cargo run --locked -p clowdermeet-desktop --example views -- target/views prejoin room
```

`target/views` に、画面ごとに `prejoin.png` のような画像と、部品の位置を書いた `prejoin.json` ができます。名前は、同じ画面なら Web クライアントの見本と同じです。`room` は会議中、`home` はホーム、`create` は会議の作成、`meeting` は会議の設定です。`desktop` で始まる名前は、AI の部分も入った、デザインの図の画面です。

名前を書かなければ、全部の画面を書き出します。`--part` に `pages`、`account`、`entry`、`records`、`call` のどれかを付けると、その部分だけを書き出します。`--size 1000x700` を加えると、大きさを変えられます。

## フォルダ

| 場所 | 中身 |
|---|---|
| `apps/web` | Web クライアントと、Egress が録画するページ（React、Vite） |
| `apps/desktop` | デスクトップアプリ（Rust、gpui） |
| `crates/server` | サーバー（Rust、axum） |
| `crates/recorder` | 録音の部品。サーバーの中で動く |
| `crates/protocol` | 共有する型と、API の一覧 |
| `tools/echo-check` | エコーの消え方を測る道具 |
| `infra` | LiveKit、Egress、PostgreSQL、Redis のコンテナの設定 |
| `e2e` | 全体をつなぐテスト |
| `scripts` | 起動、停止、テストのスクリプト |
| `docs/design` | 設計の文書と画面の図。[docs/design/README.md](docs/design/README.md) から読む |

## ライセンス

Copyright (C) 2026 hutmew

This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version. It is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See [LICENSE](LICENSE) for the full text.

使っているライブラリとコンテナのライセンスは [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) にあります。
