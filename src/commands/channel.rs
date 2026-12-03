//! `discord channel ...` (チャンネル関連のコマンド)。

use anyhow::Result;
use serde_json::Value;
use twilight_http::Client;
use twilight_model::id::Id;
use twilight_model::id::marker::GuildMarker;

use super::{body_json, retry_get};

/// `discord channel list`: GET /guilds/{guild}/channels (ギルドのチャンネル一覧)。
pub async fn list(client: &Client, guild: Id<GuildMarker>) -> Result<Value> {
    retry_get(|| async move { body_json(client.guild_channels(guild).await?).await }).await
}

/// `discord channel get`: GET /channels/{channel} (チャンネル 1 件の取得)。
///
/// ギルドの照合 (`ensure_in_guild`) が同じ GET をすでに行っているので、
/// 2 回送らず、その応答 (`checked`) をそのまま出力にする。
pub fn get(checked: Value) -> Value {
    checked
}
