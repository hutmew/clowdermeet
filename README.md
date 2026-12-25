# clowdermeet

clowdermeet is a meeting app that you host yourself, made for shows with one or two people and an AI that takes part by voice. It is an early prototype: there is no AI, no login and no TLS yet, so run it only on your own machine. All documents are in Japanese.

自分のマシンで動かす会議アプリです。1人か2人の出演者と、声で参加する AI とで番組を作るために作っています。Web ブラウザか macOS のデスクトップアプリで会議に参加します。

## できること

今できること:

- 会議を作り、招待リンクで参加して話す。Web クライアントでは、カメラの映像と画面も見せられる
- 録音する。参加者ごとの音声ファイルと、全員をまとめた音声ファイルが残る
- 録画する。録音に加えて、全員を並べた映像のファイルが残る
- 録音と録画を Web クライアントで再生し、保存する

まだできないこと（予定）:

- AI の参加、文字起こしと要約、アカウントとログイン、https での配置

機能ごとの状態は [docs/design/README.md](docs/design/README.md) の表に、Web クライアントとデスクトップアプリの違いは [docs/design/architecture.md](docs/design/architecture.md) にあります。

## 使う前に

早い段階の試作です。自分のマシンの中だけで使い、外から届くようにしないでください。

- ログインがありません。サーバーに届く人は、だれでも会議を作れます。
- アプリは https と wss を受けません。招待リンク、参加中の人を見分ける情報、録画のファイルは、暗号化されずに流れます。デスクトップアプリと録音の部品は、https と wss に接続することもできません。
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

http://127.0.0.1:5183 を開いて会議を作ると、招待リンクが出ます。リンクも `127.0.0.1` なので、開けるのは同じマシンの中だけです。

`.env` の `WEB_ORIGIN` を `http://127.0.0.1:8787` に変えてサーバーを起動し直すと、ビルドした Web クライアントをサーバーが配ります。そのときは `pnpm dev:web` は要らず、http://127.0.0.1:8787 を開きます。

デスクトップアプリは次のコマンドで起動し、招待リンクを貼り付けて参加します。会議を作ることはできません。

```sh
cargo run --locked -p clowdermeet-desktop
```

## 止める

サーバーと `pnpm dev:web` は Ctrl-C で止めます。コンテナは次のコマンドで止めます。データベースの中身、録画、`.env` は残ります。

```sh
pnpm stack:down
```

## 録画と設定の場所

| もの | 場所 |
|---|---|
| 録音と録画 | `recordings/`。録画ごとに1つのフォルダ。中のファイルは [docs/design/recording.md](docs/design/recording.md) に |
| 設定、鍵、パスワード | `.env`。項目の説明は `.env.example` に。公開しないこと |
| 会議、招待リンク、録画の一覧 | PostgreSQL。Docker のボリューム `clowdermeet-dev_postgres` |

アプリには録画を消す機能がありません。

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

このテストは、映像と音のずれや途切れをミリ秒の単位で測ります。同じマシンで重い処理が動いていると、不合格になることがあります。

ほかのテストは `scripts/e2e.sh` と `scripts/with-stack.sh` の先頭に書いています。テストに使う声と映像は、どれも合成したものです。

## 見本のデータで画面を見る

画面の見た目は、会議に参加しなくても確かめられます。サーバー、コンテナ、カメラ、マイクは要りません。中身は見本で、まだ使えない AI の部分も出ます。

Web クライアントは、`pnpm dev:web` を起動して http://127.0.0.1:5183/gallery を開きます。画面の一覧が出ます。`/gallery/room` のように名前を付けると、その画面が開きます。デザインの図にないボタンなどは隠れています。アドレスの最後に `?additions` を付けると出ます。ビルドした Web クライアントには、この一覧は入りません。

デスクトップアプリは、画面を画像に書き出します。ウィンドウは開きません。

```sh
cargo run --locked -p clowdermeet-desktop --example views -- target/views lobby real
```

`target/views` に、画面ごとに `lobby.png` のような画像と、部品の位置を書いた `lobby.json` ができます。名前を書かなければ、全部の画面を書き出します。`real` で始まる名前は、会議中の画面から AI の部分を除いたもので、今の画面と同じです。`--size 1000x700` を加えると、大きさを変えられます。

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
