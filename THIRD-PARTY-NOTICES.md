# 他者のソフトウェアについて

clowdermeet のソースコードは AGPL-3.0-or-later です（[LICENSE](LICENSE)）。この文書では、clowdermeet が使う他者のソフトウェアのライセンスと、ビルドしたものを人に渡すときに要ることをまとめます。法的な助言ではありません。

このライセンスは、`LICENSE` を加えたコミットから後のものに付いています。それより前のコミットには `LICENSE` がなく、録画の仕上げに FDK AAC を使っていました。

## このリポジトリに入っているもの

- 他者のソースコード、フォント、音声ファイルは入っていません。`docs/design` の図、Web クライアント（`apps/web/src/ui/parts/Icon.tsx`）、デスクトップアプリ（`apps/desktop/src/ui/icon.rs`）のアイコンのうち、マイクなどいくつかは Lucide や Feather のものと同じ形です。ライセンス文は「Lucide のアイコン」の節にあります。ライブラリは `cargo` と `pnpm` が、コンテナイメージは Docker が、それぞれの配布元から取ってきます。使う版は `Cargo.lock`、`pnpm-lock.yaml`、`infra/compose.yaml` にあります。
- `crates/recorder/tests/data` の動画は、合成した参加者を Egress で録ったものです。音声は入っていません。

ソースコードをそのまま渡すときは、`LICENSE` とこの文書を一緒に渡してください。

## ビルドしたものを渡すとき

サーバーやデスクトップアプリのバイナリ、またはビルドした Web クライアント（`apps/web/dist`）を渡す人は、次のことが要ります。Web クライアントを自分のサーバーから人のブラウザに配ることも、渡すことに当たると考えてください。

1. AGPL の条件を守る。バイナリには、対応するソースコードを第6条のどれかの方法で付けます。改変したものをネットワーク越しに使わせるときは、第13条により、使う人がソースコードを受け取れるようにします。
2. 入っているライブラリの著作権表示とライセンス文を付ける。一覧の出し方は次の節にあります。
3. libwebrtc の `LICENSE.md` を付ける。中の FFmpeg は LGPL-2.1-or-later なので、そのソースコードも受け取れるようにします。
4. Rust の標準ライブラリの表示を付ける。`$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html` にあります。
5. MPL-2.0 のライブラリのソースコードがどこにあるかを知らせる。

Web クライアントの 2 の表示は、ビルドが `apps/web/dist/third-party-licenses.txt` に書き出します（`apps/web/licenses.ts`）。`livekit-client` が中に含むライブラリと、アイコンの分も入っています。`dist` のほかのファイルと一緒に渡してください。サーバーはこのファイルも配り、`index.html` は `rel="license"` でその場所を示します。画面の中にリンクはありません。

## 一覧の出し方

バイナリに入る Rust のライブラリ（Apple シリコンの macOS の場合）:

```sh
cargo tree --locked -e normal --target aarch64-apple-darwin -p clowdermeet-server -p clowdermeet-desktop --prefix none --format '{p} | {l}' | sed 's/ (\*)$//' | sort -u
```

ビルドした Web クライアントに入るライブラリ:

```sh
pnpm --filter @clowdermeet/web licenses list --prod
```

`--prod` を外すと、ビルドとテストにだけ使うものも出ます。Rust のライブラリのライセンス文は、`cargo` が取ってきたソース（`~/.cargo/registry/src`）にあります。ファイルがないものは、`Cargo.toml` の `repository` の先にあります。

## ライセンスごとのまとめ

2026年12月の `Cargo.lock` では、サーバーとデスクトップアプリが使う他者の Rust のライブラリは558個です。

| ライセンス | 数 | 例 |
|---|---|---|
| MIT。または、MIT を選べるもの | 464 | tokio、axum、serde、sqlx、argon2、lettre、rustls、chelys-aac |
| Apache-2.0。または、Apache-2.0 を選べるもの | 42 | livekit、gpui、gpui-kit、prost、anthropic |
| Unicode-3.0 | 22 | ICU4X（icu_*、zerovec など） |
| MPL-2.0 | 8 | symphonia、progenitor-client、option-ext |
| BSD-3-Clause、BSD-2-Clause | 6 | subtle、exr、lebe、tiny-skia、arrayref |
| 2つを合わせたもの（MIT か Apache-2.0 と、Unicode-3.0 か BSD-3-Clause） | 4 | unicode-ident、unicode-normalization、encoding_rs、matchit |
| いくつかを合わせたもの（ISC、Apache-2.0、MIT、BSD-3-Clause） | 2 | aws-lc-rs、aws-lc-sys（[AWS-LC](#aws-lc)） |
| Zlib、0BSD、ISC、BSL-1.0、CC0-1.0 | 10 | foldhash、slotmap、enum-iterator、quoted_printable、libloading、rustls-webpki、xxhash-rust、notify |

ビルドした Web クライアントに入るものは、MIT（react、react-dom など）、Apache-2.0（livekit-client、@livekit/protocol、@livekit/mutex、rxjs）、BSD-3-Clause（webrtc-adapter）、Apache-2.0 と BSD-3-Clause の両方（@bufbuild/protobuf）、0BSD（tslib）です。

MIT、Apache-2.0、BSD は、著作権表示とライセンス文を残すことを求めます。Apache-2.0 のライブラリに `NOTICE` があれば、それも残します。`livekit-protocol` と `webrtc-sys` にあります。

## 個別に書いておくもの

### libwebrtc

`livekit` のクレートは、ビルドのときに、コンパイル済みの libwebrtc を [livekit/rust-sdks のリリース](https://github.com/livekit/rust-sdks/releases/tag/webrtc-a6e4448)から取ってきます。サーバーとデスクトップアプリの両方に入ります。

libwebrtc は BSD-3-Clause です。中に BoringSSL、dav1d、FFmpeg、libaom、libjpeg-turbo、libsrtp、libvpx、libyuv、OpenH264、Opus、Protocol Buffers、RNNoise などを含みます。全部のライセンス文は、一緒に取ってくる `LICENSE.md` にあります。ビルドしたあとに、次のコマンドで見つかります。

```sh
find target -path '*livekit_webrtc*' -name LICENSE.md
```

- FFmpeg は LGPL-2.1-or-later です。`LICENSE.md` には FFmpeg のソースに付いている GPL の文も並んでいますが、入っているライブラリは自分のライセンスを「LGPL version 2.1 or later」としています。
- OpenH264 は BSD-2-Clause です（Copyright (c) 2013, Cisco Systems）。

ソースコードは [webrtc-sdk/webrtc](https://github.com/webrtc-sdk/webrtc) の `m150_release` で、ビルドのスクリプトと変更点は `webrtc-sys` クレートの `libwebrtc` フォルダにあります。

### rust_h264

録画した映像を読むために使います。クレートの表示は MIT OR Apache-2.0 です。ただし、作者の説明では、インターレースの映像の一部を処理するコード（`src/deblock.rs` の `filter_mb_mbaff`）は FFmpeg の `ff_h264_filter_mb` から移したものです。FFmpeg のその部分は LGPL-2.1-or-later なので、ここでは rust_h264 にも LGPL-2.1-or-later の条件が及ぶものとして扱います。AGPL-3.0-or-later と一緒に使うことはできます。

### メールを送るためのライブラリ

サーバーは、メールサーバーに SMTP と TLS でつなぎます。そのために、次のライブラリがサーバーに入ります。デスクトップアプリには入りません。

| ライブラリ | ライセンス |
|---|---|
| lettre | MIT |
| email-encoding、email_address | MIT OR Apache-2.0 |
| nom | MIT |
| quoted_printable | 0BSD |
| rustls、rustls-native-certs | Apache-2.0 OR ISC OR MIT |
| tokio-rustls、rustls-pki-types | MIT OR Apache-2.0 |
| rustls-webpki、untrusted | ISC |
| security-framework、security-framework-sys | MIT OR Apache-2.0 |
| aws-lc-rs、aws-lc-sys | 次の [AWS-LC](#aws-lc) に |

次のものは、渡すバイナリには入りません。

| 使うとき | ライブラリ | ライセンス |
|---|---|---|
| ビルド | cmake | MIT OR Apache-2.0 |
| テスト。自分で起動するメールサーバーの証明書を作る | rcgen、yasna | MIT OR Apache-2.0 |
| 同じ | pem | MIT |
| 使わない。上のライブラリが選べる機能のために、`Cargo.lock` に名前だけがある | asn1-rs、asn1-rs-derive、asn1-rs-impl、bit-vec、der-parser、minimal-lexical、oid-registry、rusticata-macros、time-macros、x509-parser | MIT OR Apache-2.0。minimal-lexical には、Go から来た BSD-3-Clause の部分もある |
| 同じ | nom 7、synstructure 0.13 | MIT |
| 同じ | untrusted 0.7 | ISC |

### 発言録と要約のためのライブラリ

サーバーは、発言録と要約のために設定されたサービスに HTTPS でつなぎます。そのために、次のライブラリがサーバーに入ります。デスクトップアプリには入りません。

| ライブラリ | ライセンス |
|---|---|
| anthropic、anthropic-wire-derive | Apache-2.0。Copyright 2026 Anthropic PBC |
| hyper-rustls | Apache-2.0 OR ISC OR MIT |
| rustls-platform-verifier、system-configuration、system-configuration-sys | MIT OR Apache-2.0 |

次のものは、渡すバイナリには入りません。ブラウザ、Android、Windows のためのもので、`Cargo.lock` に名前だけがあります。

| ライブラリ | ライセンス |
|---|---|
| gloo-timers、send_wrapper、jni、jni-macros、rustls-platform-verifier-android、simd_cesu8、windows-link 0.100 | MIT OR Apache-2.0 |
| webpki-root-certs | CDLA-Permissive-2.0 |

### AWS-LC

rustls が使う暗号の部品です。サーバーは、画面で保存された API キーの暗号化にも使います。`aws-lc-sys` のクレートがソースコードを含み、サーバーのビルドのときに組み込みます。BoringSSL と OpenSSL から分かれたもので、部分ごとに ISC、Apache-2.0、MIT、BSD-3-Clause が付いています。

- 全部の著作権表示とライセンス文は、クレートの `LICENSE` にあります。サーバーのバイナリを渡すときは、このファイルを付けてください。
- 中の Jitter Entropy は、BSD-3-Clause と GPL-2.0 から選べます。AWS-LC は BSD-3-Clause を選んで配っています。

次のコマンドで見つかります。

```sh
find ~/.cargo/registry/src -maxdepth 3 -path '*aws-lc-sys-*' -name LICENSE
```

### MPL-2.0 のライブラリ

変更せずに使っています。ソースコードは次の場所にあります。

- symphonia と symphonia-*: https://github.com/pdeljanov/Symphonia
- progenitor-client: https://github.com/oxidecomputer/progenitor
- option-ext: https://github.com/soc/option-ext

ライセンス文は https://www.mozilla.org/MPL/2.0/ にあります。どれも「Incompatible With Secondary Licenses」の指定はなく、AGPL-3.0-or-later と一緒に使えます。

### chelys-aac、chelys-core

録画した映像に付ける音声を AAC にします。

```text
The MIT License (MIT)

Copyright (c) 2026 StayBlue

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

### Lucide のアイコン

デスクトップアプリに入る `gpui-kit-assets` は、Lucide のアイコンを含みます。ISC で、一部は Feather から来ていて MIT です。Feather から来ているアイコンの一覧は、クレートの `LICENSE-LUCIDE` にあります。

Web クライアントとデスクトップアプリが自分で描くアイコンにも、同じ形のものがあります。どちらをビルドして渡すときも、次の文を付けてください。Web クライアントでは `third-party-licenses.txt` に入っています。

```text
ISC License

Copyright (c) 2026 Lucide Icons and Contributors

Permission to use, copy, modify, and/or distribute this software for any
purpose with or without fee is hereby granted, provided that the above
copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN
ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.

---

The MIT License (MIT)

Copyright (c) 2013-present Cole Bemis

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## コンテナイメージ

`infra/compose.yaml` は、次のイメージの名前だけを書いています。clowdermeet は、別のプログラムとしてネットワーク越しに使います。イメージを人に渡す人は、それぞれの条件に従ってください。

| イメージ | ライセンス |
|---|---|
| `livekit/livekit-server` | Apache-2.0 |
| `livekit/egress` | Egress は Apache-2.0。イメージには、Google の利用規約に従う Google Chrome、GPL の x264、x265、FFmpeg、LGPL の GStreamer、独自のライセンスの FDK AAC なども入っている |
| `redis` 8 | RSALv2、SSPLv1、AGPLv3 のどれかを選ぶ |
| `postgres` | PostgreSQL License |

どのイメージも、元にした Alpine Linux や Ubuntu などのソフトウェアを含みます。

## 特許

H.264 と AAC は国によって特許の対象になることがあり、このリポジトリのどのライセンスも、他者の特許の利用を許可するものではありません。
