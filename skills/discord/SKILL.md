---
name: discord
description: >-
  `discord` コマンド (discord-cli) で Discord の REST API を叩き、設定したサーバ (ギルド) を操作する手順。メッセージの送信 (添付ファイル付き・2000 文字超の分割送信を含む)・取得・履歴からの検索、添付ファイルの読み取り、自分の投稿の編集・削除、ピン止め・解除、リアクション付与、スレッドの作成・名前変更・一覧、チャンネルやメンバーの一覧が対象。「Discord にメッセージを送る」「チャンネルの発言を読む」「スレッドを立てる」「スレッド名を変える」「さっきの投稿を直して」「自分の投稿を消して」「この投稿をピン止めして」「画像を付けて送って」などで使う。
  bot トークンと操作対象のギルド ID は CLI が設定ファイルから読み、コマンドラインにも出力にも出ない。全操作がそのギルドに閉じる。`Bash(discord *)` で事前許可できる。メッセージ検索の API は bot に無いため、履歴を取得して jq でフィルタする。
  レート制限 (429) の待機は CLI が自動で行い、5xx・タイムアウトの再試行は読み取り (GET) に限る。ユーザ DM や OAuth が要る操作、Gateway (リアルタイム受信)、interaction の発行 (slash command の実行、ボタンや select の操作、modal の送信) は扱わない。
---

# Discord REST API 操作

`discord` コマンドで Discord の REST API (`https://discord.com/api/v10`) を叩き、サーバ (ギルド) のチャンネル・メッセージ・スレッド・メンバーを操作する手順。bot トークンで通常の Bot ができる範囲を対象とする。

CLI は Discord の応答 body を JSON で標準出力へ出す。トークンは CLI が設定ファイルから読むので、コマンドラインにも出力にも現れない。

## 情報源

- CLI: <https://github.com/ansanloms/discord-cli>。オプションは `discord <名詞> <動詞> --help` で確かめる。この文書と食い違うときは `--help` に従う。
- API リファレンス: <https://discord.com/developers/docs/reference>
- チャンネル: <https://discord.com/developers/docs/resources/channel>
- メッセージ: <https://discord.com/developers/docs/resources/message>
- ギルド (メンバー含む): <https://discord.com/developers/docs/resources/guild>
- レート制限: <https://discord.com/developers/docs/topics/rate-limits>
- interaction: <https://discord.com/developers/docs/interactions/receiving-and-responding>

## 前提条件

- `discord` が PATH にある。`discord --version` で確かめる。
- 設定ファイル `$XDG_CONFIG_HOME/discord-cli/config.toml` (既定 `~/.config/discord-cli/config.toml`) に、`token` と `guild_id` が書かれている。`token` は bot トークン、`guild_id` は操作対象のギルド ID。
  - 設定ファイルの作成・編集はユーザが行う。agent は設定ファイルを読まない・表示しない。トークンをユーザに尋ねない・チャットに貼らせない。
  - Unix では group や other に権限のあるファイルを CLI が拒否する (`chmod 600` が要る)。
  - 設定の不備は `kind: "config"` のエラーになる (「異常系」を参照)。直すのはユーザなので、エラーの `message` をそのまま伝えて止まる。
- 全操作が `guild_id` のギルドに閉じる。
  - チャンネル ID を取るコマンドは、本処理の前に `GET /channels/{id}` でチャンネルを引く。ギルドが違う (DM を含む) と `kind: "forbidden"` で拒否する。`message get`・`message list` などの読み取りも同じで、ギルド外のメッセージは読めない。
  - ギルドを対象にするコマンド (`channel list`・`thread active`・`member list`) は、設定のギルドを使う。`--guild` オプションは無い。
- `channel_id`・`message_id` は呼び出し側のコンテキスト (ユーザが示した URL 等) から得る。Discord の URL `https://discord.com/channels/{guild_id}/{channel_id}/{message_id}` の各セグメントがそれにあたる。

## 出力の基本形

- 成功: Discord の応答 body を JSON 1 行で標準出力へ出し、exit 0。`--pretty` (どこに置いてもよい) で整形する。絞り込みは呼び出し側の `jq` で行う。
- `204 No Content` (削除・リアクション付与・ピン止め・解除) は何も出力せず exit 0。
- 失敗: 標準エラー出力に JSON 1 行 `{"error":{"kind":…,"message":…,"status":…,"code":…}}` を出す。`status` は HTTP ステータス、`code` は Discord のエラーコードで、どちらも Discord が返したときだけ付く。
- exit code: `0` 成功、`1` 実行時エラー、`2` 使い方の誤り (`kind: "usage"`)。
- snowflake ID (チャンネル・メッセージ・ユーザ等の ID) は応答では文字列で返る。`jq` でも文字列のまま扱う (`-r` で取り出す)。理由: 数値化すると桁落ちする。

| `kind`      | 意味                                                                                  | 対応                                                     |
| ----------- | ------------------------------------------------------------------------------------- | -------------------------------------------------------- |
| `usage`     | 引数の誤り (未定義のオプション、範囲外の値、必須の欠落等)。API は呼んでいない         | `--help` で正しい形を確かめて直す                        |
| `config`    | 設定ファイルが無い・読めない・権限が広い・`token` や `guild_id` が無い                | `message` をユーザに伝えて止まる。設定ファイルは読まない |
| `forbidden` | CLI が拒否した (ギルド外のチャンネル、bot 以外の投稿の編集・削除)。API は呼んでいない | 理由をユーザに伝える。別の手段で回り込まない             |
| `http`      | Discord が 4xx・5xx を返した                                                          | `status`・`code` で判断する (「異常系」を参照)           |
| `transport` | 通信の失敗 (接続・タイムアウト)                                                       | 書き込みなら、再実行の前に状態を確かめる                 |
| `internal`  | 応答の解釈の失敗等、CLI 内部の誤り                                                    | `message` をユーザに伝える                               |

## コマンド一覧

| コマンド          | 主なオプション                                                                                              | API                                                                  |
| ----------------- | ----------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------- |
| `user me`         | なし                                                                                                        | GET /users/@me                                                       |
| `channel list`    | なし                                                                                                        | GET /guilds/{g}/channels                                             |
| `channel get`     | `--channel`                                                                                                 | GET /channels/{c}                                                    |
| `message send`    | `--channel`、`--content` または `--content-file`、`--reply-to`、`--file` (複数可)                           | POST /channels/{c}/messages                                          |
| `message list`    | `--channel`、`--limit` (1-100)、`--before` / `--after` / `--around` (メッセージ ID)                         | GET /channels/{c}/messages                                           |
| `message get`     | `--channel`、`--message`                                                                                    | GET /channels/{c}/messages/{m}                                       |
| `message edit`    | `--channel`、`--message`、`--content` または `--content-file`                                               | PATCH /channels/{c}/messages/{m}                                     |
| `message delete`  | `--channel`、`--message`                                                                                    | DELETE /channels/{c}/messages/{m}                                    |
| `message react`   | `--channel`、`--message`、`--emoji`                                                                         | PUT /channels/{c}/messages/{m}/reactions/{emoji}/@me                 |
| `message pin`     | `--channel`、`--message`                                                                                    | PUT /channels/{c}/messages/pins/{m}                                  |
| `message unpin`   | `--channel`、`--message`                                                                                    | DELETE /channels/{c}/messages/pins/{m}                               |
| `message pins`    | `--channel`、`--limit` (1-50)、`--before` (ISO 8601)                                                        | GET /channels/{c}/messages/pins                                      |
| `thread create`   | `--channel`、`--name`、`--message` または `--type public\|private`、`--auto-archive` (60/1440/4320/10080)   | POST /channels/{c}/threads または /channels/{c}/messages/{m}/threads |
| `thread rename`   | `--thread`、`--name`                                                                                        | PATCH /channels/{thread}                                             |
| `thread active`   | なし                                                                                                        | GET /guilds/{g}/threads/active                                       |
| `thread archived` | `--channel`、`--private`、`--before` (ISO 8601)、`--limit` (2-100。CLI は 1 も通すが Discord が 400 を返す) | GET /channels/{c}/threads/archived/(public または private)           |
| `member list`     | `--limit` (1-1000)、`--after` (ユーザ ID)                                                                   | GET /guilds/{g}/members                                              |

- ID はすべて `--オプション 値` で渡す。位置引数は無い。
- 数値・列挙・日時のオプションは CLI が検証してから送る。範囲外や形式違い (`--before` は `2026-12-03T00:00:00Z` のような ISO 8601) は、API を呼ばずに `kind: "usage"` で exit 2。
- `--content-file` と `--file` は絶対パスで渡す (`--content-file -` は標準入力)。相対パスは `kind: "usage"` で拒否する。

## 実レスポンスの出所

次のサンプルはテスト用チャンネルで `discord` 0.0.1 を実行して取った。ID は `<CHANNEL_ID>` 等のプレースホルダに置き換えた。長い応答は直上に書いた jq の式で要点だけに絞った。

## bot 自身の確認

```sh
discord user me
```

実レスポンス例 (取得日: 2026-12-03)。取得コマンド: `discord user me | jq '{id, username, global_name, bot}'`

```json
{
  "id": "<BOT_USER_ID>",
  "username": "todaimori",
  "global_name": null,
  "bot": true
}
```

## チャンネル

```sh
# ギルドのチャンネル一覧 (カテゴリ・テキスト・ボイス等を含む配列)
discord channel list | jq -r '.[] | {id, name, type, parent_id}'

# 単一チャンネル
discord channel get --channel <CHANNEL_ID>
```

`type` は `0` がテキスト、`2` がボイス、`4` がカテゴリ、`5` がアナウンス、`15` がフォーラム。`parent_id` は所属するカテゴリの `id`。

実レスポンス例 (取得日: 2026-12-03)。取得コマンド: `discord channel get --channel <CHANNEL_ID> | jq '{id, type, guild_id, name, parent_id, topic, nsfw}'`

```json
{
  "id": "<CHANNEL_ID>",
  "type": 0,
  "guild_id": "<GUILD_ID>",
  "name": "dev",
  "parent_id": "<CATEGORY_ID>",
  "topic": null,
  "nsfw": false
}
```

## メッセージ送信

```sh
discord message send --channel <CHANNEL_ID> --content 'こんにちは'

# 長文・改行を含む本文はファイルか標準入力から渡す
discord message send --channel <CHANNEL_ID> --content-file /abs/path/body.md
printf '%s\n' '1 行目' '2 行目' | discord message send --channel <CHANNEL_ID> --content-file -

# 部分失敗から回復するときに使うので、標準出力をファイルに保存して送る
discord message send --channel <CHANNEL_ID> --content-file /abs/path/body.md > /abs/path/sent.json

# 返信
discord message send --channel <CHANNEL_ID> --content '了解' --reply-to <MESSAGE_ID>

# 添付 (絶対パス、複数可)
discord message send --channel <CHANNEL_ID> --content '結果' --file /abs/path/a.png --file /abs/path/b.pdf
```

- 出力は作ったメッセージの配列 (分割しなくても長さ 1 の配列)。送ったメッセージの ID は `jq -r '.[0].id'` で取る。
- 本文は 2000 文字 (Unicode のコードポイント数) ごとに分けて、順に送る。空白だけの片は送らない。
- `--reply-to` と `--file` は最初のメッセージにだけ付く。
- 途中の片で失敗したら、それまでに送ったメッセージの配列を標準出力に出し、エラーを標準エラー出力に出して exit 1。同じコマンドを再実行しない。理由: 送信済みの片が重複する。続きは次の手順で送る。
  1. 標準エラー出力の `kind`・`status` で続けるかを決める。`http` の 4xx (401・403・400 等) は続きを送らず、送信済みの件数とエラーをユーザに報告して止まる。`transport` と 5xx は、`message list` で送信済みのメッセージがチャンネルにあるかを確かめてから 2 へ進む。
  2. 保存した標準出力の配列の件数 `n` を `jq length /abs/path/sent.json` で取る。`n` が 0 なら何も送れていないので、原因を直して同じコマンドを送り直してよい。
  3. 本文の先頭から `2000 × n` 文字 (コードポイント) を除いた残りを、一時ファイルに書き出す: `python3 -c 'import sys; t = open(sys.argv[1], encoding="utf-8").read(); sys.stdout.write(t[2000 * int(sys.argv[2]):])' /abs/path/body.md "$n" > /abs/path/rest.md`
  4. 書き出した先頭が、送信済みの最後のメッセージ (`.[-1].content`) の続きになっているかを確かめる。空白だけの片は送らずに飛ばすので、本文によっては位置がずれる。続きになっていなければ、送らずにユーザに確認する。
  5. `--content-file /abs/path/rest.md` で送る。`--reply-to` と `--file` は最初の片に付いているので、付けない。
- 本文が空、または空白だけなら `kind: "usage"` で拒否する。
- 添付のファイル名は ASCII の英数字と `.`・`-`・`_` 以外の文字を `_` に置き換えて送る (例: `my report (1).txt` は `my_report__1_.txt`)。
- メンションはユーザ (`<@USER_ID>`) と返信先にだけ通知が飛ぶ。`@everyone`・`@here`・ロールへのメンションは本文に残るが通知しない。
- 添付付きの送信はタイムアウトを 120 秒にする。

実レスポンス例 (取得日: 2026-12-03)。取得コマンド: `discord message send --channel <CHANNEL_ID> --content 'discord skill のサンプル取得 (すぐ消す)' | jq '[.[] | {id, type, channel_id, content, timestamp, edited_timestamp, mention_everyone, author: {id: .author.id, username: .author.username, bot: .author.bot}}]'`

```json
[
  {
    "id": "<MESSAGE_ID>",
    "type": 0,
    "channel_id": "<CHANNEL_ID>",
    "content": "discord skill のサンプル取得 (すぐ消す)",
    "timestamp": "2026-12-03T14:14:11.161000+00:00",
    "edited_timestamp": null,
    "mention_everyone": false,
    "author": {
      "id": "<BOT_USER_ID>",
      "username": "todaimori",
      "bot": true
    }
  }
]
```

各要素は他に `attachments`・`embeds`・`mentions`・`mention_roles`・`pinned`・`components`・`flags`・`tts` を持つ。

## メッセージ取得 (履歴)

```sh
discord message list --channel <CHANNEL_ID> --limit 50 | jq -r '.[] | {id, author: .author.username, content, timestamp}'

# さらに古い分を遡る (直前に取得した中で最も古い ID を --before に渡す)
discord message list --channel <CHANNEL_ID> --limit 100 --before <MESSAGE_ID>
```

- 新しい順の配列で返る。1 回で取れるのは 100 件まで。
- `--before`・`--after`・`--around` はどれか 1 つだけ指定できる。

実レスポンス例 (取得日: 2026-12-03)。取得コマンド: `discord message list --channel <CHANNEL_ID> --limit 2 | jq '[.[] | {id, channel_id, content, timestamp, author: {id: .author.id, bot: .author.bot}}]'`

```json
[
  {
    "id": "<MESSAGE_ID>",
    "channel_id": "<CHANNEL_ID>",
    "content": "discord skill のサンプル取得 (すぐ消す)",
    "timestamp": "2026-12-03T14:14:11.161000+00:00",
    "author": {
      "id": "<BOT_USER_ID>",
      "bot": true
    }
  },
  {
    "id": "<MESSAGE_ID_2>",
    "channel_id": "<CHANNEL_ID>",
    "content": "",
    "timestamp": "2026-12-03T13:12:46.617000+00:00",
    "author": {
      "id": "<BOT_USER_ID>",
      "bot": true
    }
  }
]
```

2 件目の `content` が空なのは、本文の無い投稿 (添付だけ・スレッド作成の通知等) のため。

## メッセージ検索 (履歴の取得 + フィルタ)

bot トークンで叩けるメッセージ検索 API は無い (検索はユーザトークンと GUI 限定)。履歴を取得して jq でフィルタする。

```sh
# 本文に特定語を含むメッセージ
discord message list --channel <CHANNEL_ID> --limit 100 \
| jq -r --arg q '検索語' '.[] | select(.content | ascii_downcase | contains($q | ascii_downcase)) | {id, author: .author.username, content}'

# 特定ユーザの発言
discord message list --channel <CHANNEL_ID> --limit 100 \
| jq -r --arg uid '<USER_ID>' '.[] | select(.author.id == $uid) | {id, content}'
```

- 1 回で取れるのは直近 100 件まで。見つからなくても、それより古いメッセージにある可能性がある。`--before` で遡る。

100 件を超えて期間で遡るときは、ページごとにファイルへ保存し、最後にまとめて絞る。次の例は、直近 7 日間で「リリース」を含むメッセージを探す。

```sh
dir=/abs/path/pages; mkdir -p "$dir"
cut=$(date -u -d '7 days ago' +%Y-%m-%dT%H:%M:%S)
before=; i=0
while :; do
  i=$((i + 1))
  discord message list --channel <CHANNEL_ID> --limit 100 ${before:+--before "$before"} > "$dir/$i.json" || break
  jq -e 'length == 0' "$dir/$i.json" > /dev/null && break
  jq -e --arg cut "$cut" '.[-1].timestamp[:19] < $cut' "$dir/$i.json" > /dev/null && break
  before=$(jq -r '.[-1].id' "$dir/$i.json")
done
jq -s --arg cut "$cut" --arg q 'リリース' '[.[][] | select(.timestamp[:19] >= $cut) | select(.content | contains($q)) | {id, timestamp, content, attachments: [.attachments[] | {filename, url}]}]' "$dir"/*.json
```

- 終了条件は 3 つ。取得の失敗 (エラーをユーザに伝える)、空の配列 (それより古いメッセージが無い)、ページの最も古いメッセージが基準の日時より前。
- `timestamp` は `2026-12-03T14:14:11.161000+00:00` の形の UTC で返る。先頭 19 文字 (`[:19]`) を切り出せば、`date -u` で作った基準の日時と文字列のまま比べられる。
- 呼び出しは直列にする。429 は CLI が待つので、`sleep` や再試行を足さない。
- `contains` は部分一致。語単位で絞るなら `select(.content | test("\\bbot\\b"; "i"))` のように正規表現の語境界を使う (jq の文字列内なので `\\b` とエスケープする)。
- 大量に遡るとレート制限に当たる。必要な範囲に絞る。

## 単一メッセージ取得

```sh
discord message get --channel <CHANNEL_ID> --message <MESSAGE_ID> \
| jq '{id, author: .author.username, content, timestamp, edited_timestamp, attachments, reactions}'
```

### 添付の読み方

- `attachments` は配列で、要素は `filename`・`content_type`・`size`・`url`・`width`/`height` を持つ。`size` はバイト数で、`width`/`height` は画像以外では `null`。
- 一覧だけを見る: `.attachments[] | {filename, content_type, size, url}`。
- `url` は署名付きのクエリを含み、認証ヘッダなしで取れる。CLI を介さず `curl -sS -o <保存先の絶対パス> "<url>"` で取る。署名の有効期限の長さは確認していない。

### ボタン等の読み方

ボタン付きの投稿の `components` は読める。ラベルと `custom_id` は `.components[].components[] | {type, label, custom_id}` で取り出す。押すことはできない (「注意」を参照)。

## 自分の投稿の編集・削除

```sh
discord message edit --channel <CHANNEL_ID> --message <MESSAGE_ID> --content '直した本文'
discord message edit --channel <CHANNEL_ID> --message <MESSAGE_ID> --content-file /abs/path/body.md
discord message delete --channel <CHANNEL_ID> --message <MESSAGE_ID>
```

- 本文の一部を直すときは、先に `message get` で現在の `content` を取り、それを書き換えた全文を渡す。`--content` と `--content-file` は本文全体を置き換える。
- 対象は bot 自身の投稿だけ。CLI は対象を取得して `author.id` を bot 自身の ID と比べ、違えば何もせず `kind: "forbidden"` で exit 1。呼び出し側での事前の判定は要らない (してもよい)。
- Manage Messages 権限を持っていても、他者の投稿の編集・削除へ回り込まない。止まったら、対象が bot 自身の投稿ではない旨をユーザに伝える。
- 編集の本文は 1〜2000 文字。分割はしない。
- 編集は更新後のメッセージを出力する。削除は何も出力しない (exit 0)。

実レスポンス例 (取得日: 2026-12-03)。他のユーザの投稿を編集しようとしたときの標準エラー出力 (exit 1)。取得コマンド: `discord message edit --channel <CHANNEL_ID> --message <MESSAGE_ID> --content x`

```json
{"error":{"kind":"forbidden","message":"message <MESSAGE_ID> was not posted by this bot; refusing to modify it"}}
```

## リアクション付与

```sh
discord message react --channel <CHANNEL_ID> --message <MESSAGE_ID> --emoji '👍'
discord message react --channel <CHANNEL_ID> --message <MESSAGE_ID> --emoji 'name:123456789012345678'
```

- `--emoji` は Unicode の絵文字そのもの、またはカスタム絵文字の `名前:ID`。
- 成功しても何も出力しない (exit 0)。

## ピン止め・解除・一覧

```sh
discord message pin   --channel <CHANNEL_ID> --message <MESSAGE_ID>
discord message unpin --channel <CHANNEL_ID> --message <MESSAGE_ID>
discord message pins  --channel <CHANNEL_ID> --limit 50 | jq -r '.items[] | {pinned_at, id: .message.id, content: .message.content}'
```

- `pin`・`unpin` は何も出力しない (exit 0)。
- 分割して送ったメッセージをピン止めするときは、指示が無ければ 1 片目 (`.[0].id`) だけにする。どの片をピン止めしたかをユーザに伝える。
- `pins` は `{"items": [{"pinned_at": …, "message": {…}}], "has_more": …}` の形で返る。`has_more` が `true` なら、最後の `pinned_at` を `--before` に渡して続きを取る。

## スレッド

```sh
# チャンネル直下に作る (既定は public。private は --type private)
discord thread create --channel <CHANNEL_ID> --name 'スレッド名'

# メッセージから派生させる (--type とは併用できない)
discord thread create --channel <CHANNEL_ID> --message <MESSAGE_ID> --name 'スレッド名' --auto-archive 1440

# 名前を変える
discord thread rename --thread <THREAD_ID> --name '新しい名前'
```

- 作成の応答はスレッド (チャンネル) のオブジェクトで、`id` がスレッド ID。スレッドへの投稿は `message send --channel <THREAD_ID>` で行う。
- スレッド名など必須の値がユーザの依頼から決まらないときは、推測で作らずユーザに確認する。最終的な名前だけが分かっているなら、その名前で作れば後の改名は要らない。
- アーカイブ済みのスレッドに投稿すると、アーカイブが自動で解除される。モデレータがロックしたスレッドは解除されず、`MANAGE_THREADS` 権限が無い bot は投稿できない。出典: <https://docs.discord.com/developers/topics/threads> の「Sending a message will automatically unarchive the thread, unless the thread has been locked by a moderator.」。投稿で解除したときは、その旨をユーザへの報告に書く。ロック中の投稿が失敗したときのエラーコードは、ドキュメントに無い。
- `thread rename` は対象がスレッド (`type` が 10・11・12) でなければ `kind: "usage"` で拒否する。

### 既存スレッドの ID を名前から引く

次の順に探し、見つかった時点で止める。

1. アクティブなスレッド (ギルド全体) から探す。

   ```sh
   discord thread active | jq -r --arg n 'スレッド名' '.threads[] | select(.name == $n) | {id, name, parent_id}'
   ```

2. 親チャンネルの ID が分からなければ、`channel list` を名前で絞って引く。スレッドを持てるのは `type` が `0` (テキスト)・`5` (アナウンス)・`15` (フォーラム) のチャンネル。

   ```sh
   discord channel list | jq -r --arg n 'dev' '.[] | select(.name == $n) | {id, name, type, parent_id}'
   ```

3. 親チャンネルのアーカイブ済み (public) から探す。

   ```sh
   discord thread archived --channel <CHANNEL_ID> --limit 100 > /abs/path/archived.json
   jq -r --arg n 'スレッド名' '.threads[] | select(.name == $n) | {id, name, parent_id, archive_timestamp: .thread_metadata.archive_timestamp}' /abs/path/archived.json
   jq -r 'if .has_more then (.threads | last | .thread_metadata.archive_timestamp) else empty end' /abs/path/archived.json
   ```

   応答の `threads` はアーカイブの新しい順に並ぶ。見つからず、3 行目が日時を出したら (`has_more` が `true`)、その日時を `--before` に渡して続きを取る。3 行目が何も出さなくなったら終わり。

4. それでも無ければ、`--private` を付けて 3 を繰り返す。403 が返ったら、private スレッドを見る権限が無い旨を伝えて止まる。

見つかった件数で分ける。

- 1 件: その `id` を使う。
- 0 件: スレッドを作らず、見つからなかった旨をユーザに伝え、新しく作るか・別の名前かを確認する。
- 複数件: `id`・`parent_id`・`archive_timestamp` を示し、どれかをユーザに選んでもらう。

`thread active` と `thread archived` は、どちらも `{"threads": [...], "members": [...], "has_more": …}` を返す。

## メンバー一覧

```sh
discord member list --limit 1000 | jq -r '.[] | {id: .user.id, username: .user.username, nick, roles}'
```

- 1 回で 1000 件まで。続きは最後の `user.id` を `--after` に渡す。
- bot に Server Members Intent が無いと 403 (`kind: "http"`) になる。Developer Portal での設定が要るので、ユーザに伝えて止まる。
- 名前での検索 API は CLI に無い。一覧を取って jq で絞る。

## レート制限

CLI が自動で待つ。`429` を受けたら指定の時間だけ待って再送する。呼び出し側で `sleep` や再試行を組まない。

- `5xx`・タイムアウト・接続エラーの再試行 (1 秒・2 秒・4 秒と待って最大 3 回) は GET だけに効く。
- 書き込み (POST・PATCH・PUT・DELETE) は再試行せず、失敗をそのまま返す (exit 1)。理由: 再送するとメッセージが重複しうる。書き込みが失敗したら、再実行の前に `message list` などで状態を確かめる。
- ギルド制限のため、チャンネル ID を取るコマンドは 1 回余分に GET する。多数のリクエストを連続で投げない。

## 異常系

| 状況                                  | 出力 (`kind` / `status` / `code`)                           | 対応                                                        |
| ------------------------------------- | ----------------------------------------------------------- | ----------------------------------------------------------- |
| トークンが無効                        | `http` / 401                                                | ユーザに伝えて止まる (設定ファイルは読まない)               |
| 権限が無い (チャンネルの閲覧・送信等) | `http` / 403 / 50001・50013 等                              | bot の権限の不足をユーザに伝える                            |
| メッセージ・チャンネルが無い          | `http` / 404 / 10008 (メッセージ)・10003 (チャンネル)       | ID を確かめる。削除済みの可能性を伝える                     |
| 設定したギルドの外のチャンネル        | `forbidden` (`message` が `is not in the configured guild`) | 設定のギルドの外は扱えない旨を伝える。読み取りも拒否される  |
| bot 以外の投稿の編集・削除            | `forbidden` (`message` が `was not posted by this bot`)     | 投稿者に頼むか、返信で訂正するかをユーザに確認する          |
| 引数の誤り                            | `usage` (exit 2)                                            | `--help` で確かめて直す                                     |
| Discord 側の障害 (5xx)                | `http` / 5xx                                                | GET は CLI が再試行済み。書き込みは状態を確かめてから再実行 |

Discord が 400 で返した `errors` (フィールドごとの検証エラー) は、`message` の末尾に付けて出す。

実レスポンス例 (取得日: 2026-12-03)。削除済みのメッセージを取得したときの標準エラー出力 (exit 1)。取得コマンド: `discord message get --channel <CHANNEL_ID> --message <MESSAGE_ID>`

```json
{"error":{"code":10008,"kind":"http","message":"Unknown Message","status":404}}
```

ギルド外のチャンネルを指定したときの標準エラー出力 (exit 1)。文言は CLI のソース (`src/commands/mod.rs` の `ensure_in_guild`) から写した。bot が入っているギルドが 1 つだけなので、実機では取っていない。

```json
{"error":{"kind":"forbidden","message":"channel <CHANNEL_ID> is not in the configured guild <GUILD_ID>; refusing to access it"}}
```

実レスポンス例 (取得日: 2026-12-03)。未定義のオプションを渡したときの標準エラー出力 (exit 2)。取得コマンド: `discord message list --channel <CHANNEL_ID> --foo 1`

```json
{"error":{"kind":"usage","message":"error: unexpected argument '--foo' found\n\nUsage: discord message list --channel <CHANNEL>\n\nFor more information, try '--help'."}}
```

## 注意

- 取得・操作した内容をユーザに示すときは、対象のチャンネル・メッセージを明示する。値を捏造しない。
- slash command の実行、ボタンや select の操作、modal の送信 (interaction) は行えない。依頼されたら、できない旨と理由を伝える。
  - interaction は、利用者が Discord 上で操作したときに Discord がアプリへ送るものである。出典: <https://discord.com/developers/docs/interactions/receiving-and-responding> の「An Interaction is the message that your application receives when a user uses an application command or a message component.」。
  - REST API のエンドポイントは受け取った interaction への応答・編集用だけで、interaction を作るものは無い。
