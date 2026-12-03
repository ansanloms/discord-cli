//! `discord member ...` (ギルドメンバー関連のコマンド)。

use anyhow::Result;
use serde_json::Value;
use twilight_http::Client;
use twilight_model::id::Id;
use twilight_model::id::marker::{GuildMarker, UserMarker};

use super::{body_json, retry_get};

/// `discord member list`: GET /guilds/{guild}/members (ギルドのメンバー一覧)。
pub async fn list(
    client: &Client,
    guild: Id<GuildMarker>,
    limit: Option<u16>,
    after: Option<Id<UserMarker>>,
) -> Result<Value> {
    retry_get(|| async move {
        // 注文書 (builder) に、指定があるものだけ書き足す。
        let mut request = client.guild_members(guild);
        if let Some(limit) = limit {
            request = request.limit(limit);
        }
        if let Some(after) = after {
            request = request.after(after);
        }
        body_json(request.await?).await
    })
    .await
}
