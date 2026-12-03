//! `discord user ...` (ユーザ関連のコマンド)。

use anyhow::Result;
use serde_json::Value;
use twilight_http::Client;

use super::{body_json, retry_get};

/// `discord user me`: GET /users/@me (bot 自身のユーザ情報の取得)。
pub async fn me(client: &Client) -> Result<Value> {
    retry_get(|| async move { body_json(client.current_user().await?).await }).await
}
