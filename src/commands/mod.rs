//! 各サブコマンドの本体。twilight-http で Discord を呼び、応答 body を JSON の値で返す。
//!
//! 共通処理 (応答の JSON 化・GET の再試行・本文の読み込みと分割・ギルドの照合) はここに置く。

pub mod channel;
pub mod member;
pub mod message;
pub mod thread;
pub mod user;

use std::future::Future;
use std::io::Read;
use std::path::Path;
use std::time::Duration;

use anyhow::Result;
use serde_json::Value;
use twilight_http::Client;
use twilight_http::error::ErrorType;
use twilight_http::response::{DeserializeBodyError, DeserializeBodyErrorType, Response};

use twilight_model::id::Id;
use twilight_model::id::marker::{ChannelMarker, GuildMarker};

use crate::output::{Forbidden, UsageError};

/// Discord が 1 メッセージに許す本文の最大文字数。
pub const MESSAGE_LIMIT: usize = 2000;

/// 応答 body を、twilight の型 (`T`) を通さずに JSON の値へ変換する。
///
/// `.model()` で型に変換すると、twilight-model が知らないフィールドが落ちる恐れがある。
/// 生のバイト列から直接 `serde_json::Value` にすれば、Discord が返したものをそのまま出せる。
pub async fn body_json<T>(response: Response<T>) -> Result<Value> {
    let bytes = response.bytes().await?;
    Ok(serde_json::from_slice(&bytes)?)
}

/// 一時的な不調 (5xx・タイムアウト・接続失敗) かを判定する。
///
/// 4xx は呼び出しの誤りなので再試行しない。429 は twilight の ratelimiter が待つ。
/// JSON でないエラー body (`Parsing`) は、ステータスを問わず再試行しない
/// (4xx の可能性があり、5xx かどうかをここからは判別できないため)。
fn is_transient(kind: &ErrorType) -> bool {
    match kind {
        ErrorType::Response { status, .. } => is_transient_status(status.get()),
        ErrorType::RequestTimedOut | ErrorType::RequestError => true,
        _ => false,
    }
}

/// HTTP ステータスが再試行の対象 (5xx) か。
fn is_transient_status(status: u16) -> bool {
    status >= 500
}

/// 応答 body の読み取り途中の失敗 (接続が切れた等) かを判定する。
fn is_body_read_failure(err: &DeserializeBodyError) -> bool {
    matches!(err.kind(), DeserializeBodyErrorType::Chunking)
}

/// エラーが再試行の対象かを、`anyhow::Error` の中身から判定する。
/// リクエスト自体の一時的な不調 (`is_transient`) と、応答 body の読み取り失敗が当たる。
fn should_retry(err: &anyhow::Error) -> bool {
    err.downcast_ref::<twilight_http::Error>()
        .is_some_and(|e| is_transient(e.kind()))
        || err
            .downcast_ref::<DeserializeBodyError>()
            .is_some_and(is_body_read_failure)
}

/// 再試行の待ち時間 (1 回目の失敗の後 1s、次に 2s、4s)。最大 3 回再試行する。
const RETRY_WAITS: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
];

/// GET を、一時的な不調のときだけ再試行して実行する。
///
/// 書き込みには使わない。再試行すると、届いていた書き込みが重複する恐れがあるため。
pub async fn retry_get<F, Fut>(mut call: F) -> Result<Value>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<Value>>,
{
    for wait in RETRY_WAITS {
        match call().await {
            Err(e) if should_retry(&e) => tokio::time::sleep(wait).await,
            other => return other,
        }
    }
    call().await
}

/// チャンネルの JSON (`GET /channels/{id}` の応答) が、指定のギルドのものか。
///
/// 応答に `guild_id` が無い (DM 等) ときは、ギルドのものと確認できないので偽。
/// Discord は ID を文字列で返すので、文字列で比べる。
fn is_in_guild(channel: &Value, guild: Id<GuildMarker>) -> bool {
    channel
        .get("guild_id")
        .and_then(Value::as_str)
        .is_some_and(|id| id == guild.to_string())
}

/// チャンネルが設定のギルドに属することを確かめ、照合に使った channel の JSON を返す。
///
/// 属さない (別ギルド・DM) なら、本処理に入る前に `Forbidden` で拒否する。
/// 照合の GET が失敗したら、そのエラーをそのまま返す。
pub async fn ensure_in_guild(
    client: &Client,
    channel: Id<ChannelMarker>,
    guild: Id<GuildMarker>,
) -> Result<Value> {
    let value =
        retry_get(|| async move { body_json(client.channel(channel).await?).await }).await?;
    if !is_in_guild(&value, guild) {
        return Err(Forbidden(format!(
            "channel {channel} is not in the configured guild {guild}; refusing to access it"
        ))
        .into());
    }
    Ok(value)
}

/// 本文を読む。`--content` があればそれ、無ければ `--content-file` (`-` は stdin)。
/// 内容は加工しない。どちらも無ければ `None`。
pub fn read_content(content: Option<&str>, content_file: Option<&Path>) -> Result<Option<String>> {
    if let Some(content) = content {
        return Ok(Some(content.to_string()));
    }
    let Some(path) = content_file else {
        return Ok(None);
    };
    let mut text = String::new();
    if path == Path::new("-") {
        std::io::stdin()
            .read_to_string(&mut text)
            .map_err(|e| UsageError(format!("cannot read stdin: {e}")))?;
    } else {
        text = std::fs::read_to_string(path)
            .map_err(|e| UsageError(format!("cannot read {}: {e}", path.display())))?;
    }
    Ok(Some(text))
}

/// 空白だけの本文か。Discord は空白だけの本文を拒否する。
pub fn is_blank(text: &str) -> bool {
    text.trim().is_empty()
}

/// 本文を `limit` 文字 (`chars()`) ごとに分ける。空文字列は空の Vec を返す。
///
/// 空白だけの片は捨てる (ちょうど 2000 文字の後ろに改行が続くと、改行だけの片ができ、
/// Discord に拒否されるため)。
pub fn split_content(text: &str, limit: usize) -> Vec<&str> {
    let mut chunks = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        // `limit` 文字目の直後のバイト位置。足りなければ末尾まで。
        let end = rest
            .char_indices()
            .nth(limit)
            .map_or(rest.len(), |(i, _)| i);
        let (head, tail) = rest.split_at(end);
        if !is_blank(head) {
            chunks.push(head);
        }
        rest = tail;
    }
    chunks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_exactly_at_the_limit() {
        let text = "a".repeat(2000);
        let chunks = split_content(&text, 2000);
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].len(), 2000);
    }

    #[test]
    fn split_one_over_the_limit() {
        let text = "a".repeat(2001);
        let chunks = split_content(&text, 2000);
        assert_eq!(chunks.len(), 2);
        assert_eq!(chunks[0].chars().count(), 2000);
        assert_eq!(chunks[1], "a");
    }

    #[test]
    fn split_counts_chars_not_bytes() {
        let text = "あ".repeat(2001);
        let chunks = split_content(&text, 2000);
        assert_eq!(chunks.len(), 2);
        assert_eq!(chunks[0].chars().count(), 2000);
        assert_eq!(chunks[1], "あ");
        assert_eq!(chunks.concat(), text);
    }

    #[test]
    fn split_empty_yields_nothing() {
        assert!(split_content("", 2000).is_empty());
    }

    #[test]
    fn blank_chunks_are_dropped() {
        // 2000 文字ちょうどの後ろの改行は、片にしない。
        let text = format!("{}\n", "a".repeat(2000));
        let chunks = split_content(&text, 2000);
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].len(), 2000);
        assert!(split_content(" \n\t", 2000).is_empty());
        assert!(is_blank(" \n"));
        assert!(!is_blank(" a "));
    }

    #[test]
    fn server_errors_and_timeouts_are_retried() {
        // `ErrorType::Response` は twilight の外から作れないので、ステータスの判定だけ試す。
        assert!(is_transient_status(500));
        assert!(is_transient_status(503));
        assert!(is_transient(&ErrorType::RequestTimedOut));
        assert!(is_transient(&ErrorType::RequestError));
    }

    #[test]
    fn client_errors_and_validation_are_not_retried() {
        assert!(!is_transient_status(400));
        assert!(!is_transient_status(404));
        assert!(!is_transient_status(429));
        assert!(!is_transient(&ErrorType::Unauthorized));
        assert!(!is_transient(&ErrorType::Validation));
        // JSON でないエラー body は、ステータスを問わず再試行しない。
        assert!(!is_transient(&ErrorType::Parsing { body: Vec::new() }));
    }

    #[test]
    fn guild_check_matches_only_the_configured_guild() {
        let guild = Id::<GuildMarker>::new(123);
        assert!(is_in_guild(&serde_json::json!({"guild_id": "123"}), guild));
        assert!(!is_in_guild(&serde_json::json!({"guild_id": "124"}), guild));
        // guild_id の無い応答 (DM 等) と、文字列でない値は拒否する。
        assert!(!is_in_guild(&serde_json::json!({"type": 1}), guild));
        assert!(!is_in_guild(&serde_json::json!({"guild_id": null}), guild));
        assert!(!is_in_guild(&serde_json::json!({"guild_id": 123}), guild));
    }

    #[tokio::test]
    async fn non_twilight_errors_are_not_retried() {
        let mut calls = 0;
        let result = retry_get(|| {
            calls += 1;
            async { Err(anyhow::anyhow!("boom")) }
        })
        .await;
        assert!(result.is_err());
        assert_eq!(calls, 1);
    }
}
