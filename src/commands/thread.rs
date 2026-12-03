//! `discord thread ...` (スレッド関連のコマンド)。

use anyhow::Result;
use serde_json::Value;
use twilight_http::Client;
use twilight_model::channel::ChannelType;
use twilight_model::channel::thread::AutoArchiveDuration;
use twilight_model::id::Id;
use twilight_model::id::marker::{ChannelMarker, GuildMarker, MessageMarker};

use super::{body_json, retry_get};
use crate::cli::ThreadKind;
use crate::output::UsageError;

/// `discord thread create` (スレッドの作成)。
///
/// `message` があればそのメッセージから (POST .../messages/{message}/threads)、
/// 無ければ単独のスレッドとして (POST .../threads) 作る。
/// 書き込みなので再試行しない。
pub async fn create(
    client: &Client,
    channel: Id<ChannelMarker>,
    name: &str,
    message: Option<Id<MessageMarker>>,
    kind: Option<ThreadKind>,
    auto_archive: Option<u16>,
) -> Result<Value> {
    // 60 / 1440 / 4320 / 10080 は clap が絞り込み済み。
    let duration = auto_archive.map(AutoArchiveDuration::from);

    if let Some(message) = message {
        let mut request = client.create_thread_from_message(channel, message, name);
        if let Some(duration) = duration {
            request = request.auto_archive_duration(duration);
        }
        return body_json(request.await?).await;
    }

    let channel_type = match kind {
        Some(ThreadKind::Private) => ChannelType::PrivateThread,
        Some(ThreadKind::Public) | None => ChannelType::PublicThread,
    };
    let mut request = client.create_thread(channel, name, channel_type);
    if let Some(duration) = duration {
        request = request.auto_archive_duration(duration);
    }
    body_json(request.await?).await
}

/// チャンネルの `type` がスレッド (10: お知らせ、11: 公開、12: 非公開) かを返す。
fn is_thread_type(channel: &Value) -> bool {
    matches!(channel.get("type").and_then(Value::as_u64), Some(10..=12))
}

/// 照合で取得したチャンネルがスレッドでなければ、usage エラーにする。
fn ensure_thread(thread: Id<ChannelMarker>, checked: &Value) -> Result<()> {
    if is_thread_type(checked) {
        Ok(())
    } else {
        Err(UsageError(format!("channel {thread} is not a thread")).into())
    }
}

/// `discord thread rename`: PATCH /channels/{thread} (スレッド名の変更)。
///
/// `checked` はギルドの照合で取得したチャンネルの JSON。スレッドでなければ PATCH を送らない。
pub async fn rename(
    client: &Client,
    thread: Id<ChannelMarker>,
    name: &str,
    checked: &Value,
) -> Result<Value> {
    ensure_thread(thread, checked)?;
    body_json(client.update_thread(thread).name(name).await?).await
}

/// `discord thread active`: GET /guilds/{guild}/threads/active (ギルドのアクティブなスレッド一覧)。
pub async fn active(client: &Client, guild: Id<GuildMarker>) -> Result<Value> {
    retry_get(|| async move { body_json(client.active_threads(guild).await?).await }).await
}

/// `discord thread archived`: GET /channels/{channel}/threads/archived/{public,private}
/// (アーカイブ済みスレッド一覧)。
///
/// `before` は検証済みの ISO 8601 文字列で、そのまま渡す。
pub async fn archived(
    client: &Client,
    channel: Id<ChannelMarker>,
    private: bool,
    before: Option<&str>,
    limit: Option<u64>,
) -> Result<Value> {
    retry_get(|| async move {
        if private {
            let mut request = client.private_archived_threads(channel);
            if let Some(before) = before {
                request = request.before(before);
            }
            if let Some(limit) = limit {
                request = request.limit(limit);
            }
            body_json(request.await?).await
        } else {
            let mut request = client.public_archived_threads(channel);
            if let Some(before) = before {
                request = request.before(before);
            }
            if let Some(limit) = limit {
                request = request.limit(limit);
            }
            body_json(request.await?).await
        }
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn thread_types_are_accepted() {
        for kind in [10, 11, 12] {
            assert!(is_thread_type(&json!({ "type": kind })), "type {kind}");
        }
    }

    #[test]
    fn non_thread_types_are_rejected() {
        assert!(!is_thread_type(&json!({ "type": 0 })));
        assert!(!is_thread_type(&json!({ "type": 5 })));
        assert!(!is_thread_type(&json!({ "id": "1" })));
        let err = ensure_thread(Id::new(1), &json!({ "type": 0 })).unwrap_err();
        assert!(err.downcast_ref::<UsageError>().is_some());
    }
}
