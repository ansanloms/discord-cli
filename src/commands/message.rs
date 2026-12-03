//! `discord message ...` (メッセージ関連のコマンド)。

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Result;
use serde_json::Value;
use twilight_http::Client;
use twilight_http::request::channel::reaction::RequestReactionType;
use twilight_model::channel::message::{AllowedMentions, MentionType};
use twilight_model::http::attachment::Attachment;
use twilight_model::id::Id;
use twilight_model::id::marker::{ChannelMarker, MessageMarker};
use twilight_model::util::Timestamp;

use super::{MESSAGE_LIMIT, body_json, is_blank, read_content, retry_get, split_content};
use crate::cli::Emoji;
use crate::output::{Forbidden, PartialSend, UsageError};

/// 添付付きの送信に使うタイムアウト。既定の 10 秒ではアップロードが終わらないことがある。
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(120);

/// 通知してよいメンションだけを許す設定。
///
/// ユーザへのメンション (`<@id>`) と、返信先の作者への通知だけを許す。`@everyone`・`@here`・
/// ロールのメンションは、本文に残るが通知しない (agent が引用した文面で全員に通知が飛ぶのを防ぐ)。
fn allowed_mentions() -> AllowedMentions {
    AllowedMentions {
        parse: vec![MentionType::Users],
        replied_user: true,
        ..AllowedMentions::default()
    }
}

/// 添付のファイル名を、twilight-validate が許す文字 (ASCII 英数字・`.`・`-`・`_`) だけにする。
///
/// 許されない文字 (空白・日本語・括弧など) は `_` に置き換える。
/// 結果が空、または `.` だけなら `file` にする。
fn sanitize_filename(raw: &str) -> String {
    let name: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if name.chars().all(|c| c == '.') {
        "file".to_string()
    } else {
        name
    }
}

/// `discord message send`: POST /channels/{channel}/messages (メッセージの投稿)。
///
/// 本文は 2000 文字ごとに分け、直列に送る。`reply_to` と添付は先頭にだけ付ける。
/// 常に、作成したメッセージの配列を返す。途中で失敗したら `PartialSend` を返し、
/// 送信済みの分は呼び出し側が stdout に出す。書き込みなので再試行しない。
pub async fn send(
    client: &Client,
    token: &str,
    channel: Id<ChannelMarker>,
    content: Option<&str>,
    content_file: Option<&Path>,
    reply_to: Option<Id<MessageMarker>>,
    files: &[PathBuf],
) -> Result<Value> {
    let text = read_content(content, content_file)?.unwrap_or_default();
    if !text.is_empty() && is_blank(&text) {
        return Err(UsageError("content must not be only whitespace".into()).into());
    }
    let chunks = split_content(&text, MESSAGE_LIMIT);
    if chunks.is_empty() && files.is_empty() {
        return Err(UsageError("message has no content and no attachments".into()).into());
    }

    // 送る前に、添付をすべて読む。読めないファイルがあれば、何も送らずに終える。
    let mut attachments = Vec::with_capacity(files.len());
    for (i, path) in files.iter().enumerate() {
        let bytes = std::fs::read(path)
            .map_err(|e| UsageError(format!("cannot read {}: {e}", path.display())))?;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .ok_or_else(|| UsageError(format!("{} has no file name", path.display())))?;
        attachments.push(Attachment::from_bytes(
            sanitize_filename(&name),
            bytes,
            i as u64,
        ));
    }

    // twilight のタイムアウトは Client 単位なので、添付があるときだけ長い Client を別に作る。
    let upload_client;
    let client = if attachments.is_empty() {
        client
    } else {
        upload_client = Client::builder()
            .token(token.to_string())
            .timeout(UPLOAD_TIMEOUT)
            .build();
        &upload_client
    };

    // 本文が無く添付だけのときは、本文なしの 1 通を送る。
    let bodies: Vec<Option<&str>> = if chunks.is_empty() {
        vec![None]
    } else {
        chunks.into_iter().map(Some).collect()
    };

    let mentions = allowed_mentions();
    let mut sent: Vec<Value> = Vec::with_capacity(bodies.len());
    for (i, body) in bodies.into_iter().enumerate() {
        let result = async {
            let mut request = client
                .create_message(channel)
                .allowed_mentions(Some(&mentions));
            if let Some(body) = body {
                request = request.content(body);
            }
            if i == 0 {
                if let Some(reply_to) = reply_to {
                    request = request.reply(reply_to);
                }
                if !attachments.is_empty() {
                    request = request.attachments(&attachments);
                }
            }
            body_json(request.await?).await
        }
        .await;

        match result {
            Ok(message) => sent.push(message),
            // 1 通も送れていなければ、通常のエラーとして返す。
            Err(error) if sent.is_empty() => return Err(error),
            Err(error) => return Err(PartialSend { sent, error }.into()),
        }
    }
    Ok(Value::Array(sent))
}

/// `discord message list`: GET /channels/{channel}/messages (メッセージの一覧)。
pub async fn list(
    client: &Client,
    channel: Id<ChannelMarker>,
    limit: Option<u16>,
    before: Option<Id<MessageMarker>>,
    after: Option<Id<MessageMarker>>,
    around: Option<Id<MessageMarker>>,
) -> Result<Value> {
    retry_get(|| async move {
        let request = client.channel_messages(channel);
        // before / after / around は、どれか 1 つを選ぶと limit だけ持つ型に変わる。
        let anchored = match (before, after, around) {
            (Some(id), _, _) => Some(request.before(id)),
            (None, Some(id), _) => Some(request.after(id)),
            (None, None, Some(id)) => Some(request.around(id)),
            (None, None, None) => None,
        };
        match anchored {
            Some(request) => {
                let request = match limit {
                    Some(limit) => request.limit(limit),
                    None => request,
                };
                body_json(request.await?).await
            }
            None => {
                let request = client.channel_messages(channel);
                let request = match limit {
                    Some(limit) => request.limit(limit),
                    None => request,
                };
                body_json(request.await?).await
            }
        }
    })
    .await
}

/// `discord message get`: GET /channels/{channel}/messages/{message} (メッセージ 1 件の取得)。
pub async fn get(
    client: &Client,
    channel: Id<ChannelMarker>,
    message: Id<MessageMarker>,
) -> Result<Value> {
    retry_get(|| async move { body_json(client.message(channel, message).await?).await }).await
}

/// bot 自身の投稿でなければ `Forbidden` を返す。edit / delete の前に呼ぶ。
async fn ensure_own_message(
    client: &Client,
    channel: Id<ChannelMarker>,
    message: Id<MessageMarker>,
) -> Result<()> {
    let me = retry_get(|| async move { body_json(client.current_user().await?).await }).await?;
    let target = get(client, channel, message).await?;
    match (me.get("id"), target.pointer("/author/id")) {
        (Some(me_id), Some(author_id)) if me_id == author_id => Ok(()),
        _ => Err(Forbidden(format!(
            "message {message} was not posted by this bot; refusing to modify it"
        ))
        .into()),
    }
}

/// `discord message edit`: PATCH /channels/{channel}/messages/{message} (投稿の編集)。
///
/// bot 自身の投稿に限る。本文は分割せず、空と 2000 文字超は送信前に弾く。
pub async fn edit(
    client: &Client,
    channel: Id<ChannelMarker>,
    message: Id<MessageMarker>,
    content: Option<&str>,
    content_file: Option<&Path>,
) -> Result<Value> {
    let text = read_content(content, content_file)?.unwrap_or_default();
    if is_blank(&text) {
        return Err(UsageError("content must not be empty or only whitespace".into()).into());
    }
    if text.chars().count() > MESSAGE_LIMIT {
        return Err(UsageError(format!(
            "content is over {MESSAGE_LIMIT} characters (edit does not split)"
        ))
        .into());
    }
    ensure_own_message(client, channel, message).await?;
    let mentions = allowed_mentions();
    body_json(
        client
            .update_message(channel, message)
            .content(Some(&text))
            .allowed_mentions(Some(&mentions))
            .await?,
    )
    .await
}

/// `discord message delete`: DELETE /channels/{channel}/messages/{message} (204、投稿の削除)。
///
/// bot 自身の投稿に限る。
pub async fn delete(
    client: &Client,
    channel: Id<ChannelMarker>,
    message: Id<MessageMarker>,
) -> Result<Option<Value>> {
    ensure_own_message(client, channel, message).await?;
    client.delete_message(channel, message).await?;
    Ok(None)
}

/// `discord message react`: PUT .../reactions/{emoji}/@me (204、リアクションを付ける)。
///
/// Unicode の名前は twilight が URL エンコードする (`RequestReactionType` の Display を確認済み)。
pub async fn react(
    client: &Client,
    channel: Id<ChannelMarker>,
    message: Id<MessageMarker>,
    emoji: &Emoji,
) -> Result<Option<Value>> {
    let reaction = match emoji {
        Emoji::Unicode(name) => RequestReactionType::Unicode { name },
        Emoji::Custom { name, id } => RequestReactionType::Custom {
            id: *id,
            name: Some(name),
        },
    };
    client.create_reaction(channel, message, &reaction).await?;
    Ok(None)
}

/// `discord message pin`: PUT /channels/{channel}/messages/pins/{message} (204、ピン留め)。
pub async fn pin(
    client: &Client,
    channel: Id<ChannelMarker>,
    message: Id<MessageMarker>,
) -> Result<Option<Value>> {
    client.create_pin(channel, message).await?;
    Ok(None)
}

/// `discord message unpin`: DELETE /channels/{channel}/messages/pins/{message} (204、ピン留め解除)。
pub async fn unpin(
    client: &Client,
    channel: Id<ChannelMarker>,
    message: Id<MessageMarker>,
) -> Result<Option<Value>> {
    client.delete_pin(channel, message).await?;
    Ok(None)
}

/// `discord message pins`: GET /channels/{channel}/messages/pins (ピン留めの一覧)。
pub async fn pins(
    client: &Client,
    channel: Id<ChannelMarker>,
    limit: Option<u16>,
    before: Option<Timestamp>,
) -> Result<Value> {
    retry_get(|| async move {
        let mut request = client.pins(channel);
        if let Some(before) = before {
            request = request.before(before);
        }
        if let Some(limit) = limit {
            request = request.limit(limit);
        }
        body_json(request.await?).await
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filenames_are_sanitized() {
        assert_eq!(sanitize_filename("my report (1).png"), "my_report__1_.png");
        assert_eq!(sanitize_filename("a-b_c.tar.gz"), "a-b_c.tar.gz");
        // 日本語は 1 文字ずつ `_` になる。拡張子は残る。
        assert_eq!(sanitize_filename("日本語.png"), "___.png");
        assert_eq!(sanitize_filename("日本語"), "___");
    }

    #[test]
    fn empty_or_dot_only_filenames_become_file() {
        assert_eq!(sanitize_filename(""), "file");
        assert_eq!(sanitize_filename("."), "file");
        assert_eq!(sanitize_filename("..."), "file");
    }

    #[test]
    fn sanitized_filenames_use_only_allowed_characters() {
        for raw in ["my report (1).png", "日本語.png", "", "..", "a b"] {
            let name = sanitize_filename(raw);
            assert!(!name.is_empty(), "{raw:?}");
            assert!(
                name.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')),
                "{raw:?} -> {name:?}"
            );
        }
    }

    #[tokio::test]
    async fn whitespace_only_bodies_are_usage_errors() {
        // 検証は送信前に終わるので、実際には通信しない。
        let client = Client::new("dummy".to_string());
        let channel = Id::new(1);
        let err = send(&client, "dummy", channel, Some(" \n"), None, None, &[])
            .await
            .unwrap_err();
        assert!(err.downcast_ref::<UsageError>().is_some());
        let err = edit(&client, channel, Id::new(2), Some("\n\t"), None)
            .await
            .unwrap_err();
        assert!(err.downcast_ref::<UsageError>().is_some());
    }

    #[test]
    fn only_user_mentions_and_replied_user_are_allowed() {
        let mentions = allowed_mentions();
        assert_eq!(mentions.parse, vec![MentionType::Users]);
        assert!(mentions.replied_user);
        assert!(mentions.roles.is_empty());
    }
}
