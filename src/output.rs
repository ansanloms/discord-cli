//! stdout (成功) と stderr (エラー) に出す 1 行の組み立て。

use std::fmt;

use serde_json::{Value, json};
use twilight_http::api_error::ApiError;
use twilight_http::error::ErrorType;

/// 設定の誤り (設定ファイルが無い、権限が広すぎる、書式が誤っている、トークンが空)。
///
/// 自前の型にしておくと、`anyhow::Error` から `downcast_ref` で見分けられる。
#[derive(Debug)]
pub struct ConfigError(pub String);

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConfigError {}

/// 実行時に分かった引数の誤り (本文が空、本文ファイルが読めない等)。clap では弾けないもの。
#[derive(Debug)]
pub struct UsageError(pub String);

impl fmt::Display for UsageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for UsageError {}

/// 他人の投稿への edit / delete を、送信前に拒否したことを表す。
#[derive(Debug)]
pub struct Forbidden(pub String);

impl fmt::Display for Forbidden {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Forbidden {}

/// 分割送信の途中で失敗したことを表す。送信済みのメッセージ (`sent`) は stdout に出す。
#[derive(Debug)]
pub struct PartialSend {
    pub sent: Vec<Value>,
    pub error: anyhow::Error,
}

impl fmt::Display for PartialSend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:#}", self.error)
    }
}

impl std::error::Error for PartialSend {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.error.as_ref())
    }
}

/// Discord の 400 応答 (code 50035 "Invalid Form Body") は、どのフィールドが悪いかを
/// body の `errors` に入れて返す。それを message の後ろに JSON のまま付け足す。
/// `errors` が無い・body が JSON でないときは、message をそのまま返す。
fn with_field_errors(message: String, body: &[u8]) -> String {
    let errors = serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|v| v.get("errors").cloned());
    match errors {
        Some(errors) => format!("{message}: {errors}"),
        None => message,
    }
}

/// 成功時の出力。`pretty` でなければ 1 行に詰める。
pub fn render_success(value: &Value, pretty: bool) -> String {
    if pretty {
        serde_json::to_string_pretty(value).expect("a Value always serializes")
    } else {
        value.to_string()
    }
}

/// エラー 1 件を、stderr に出す形へ整理したもの。
#[derive(Debug, PartialEq)]
pub struct Failure {
    pub kind: &'static str,
    pub message: String,
    pub status: Option<u16>,
    pub code: Option<u64>,
}

impl Failure {
    fn new(kind: &'static str, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            status: None,
            code: None,
        }
    }

    /// 使い方の誤り (clap の引数エラーなど)。
    pub fn usage(message: impl Into<String>) -> Self {
        Self::new("usage", message)
    }

    /// `anyhow::Error` の中身の型を見て、`kind` を決める。
    pub fn from_error(err: &anyhow::Error) -> Self {
        if let Some(e) = err.downcast_ref::<ConfigError>() {
            return Self::new("config", e.to_string());
        }
        if let Some(e) = err.downcast_ref::<UsageError>() {
            return Self::usage(e.to_string());
        }
        if let Some(e) = err.downcast_ref::<Forbidden>() {
            return Self::new("forbidden", e.to_string());
        }
        // 部分失敗は、中身のエラーで分類する。
        if let Some(e) = err.downcast_ref::<PartialSend>() {
            return Self::from_error(&e.error);
        }
        if let Some(e) = err.downcast_ref::<twilight_http::Error>() {
            return match e.kind() {
                ErrorType::Response {
                    status,
                    error,
                    body,
                } => {
                    let (code, message) = match error {
                        ApiError::General(general) => (Some(general.code), general.message.clone()),
                        other => (None, other.to_string()),
                    };
                    let message = with_field_errors(message, body);
                    Self {
                        kind: "http",
                        message,
                        status: Some(status.get()),
                        code,
                    }
                }
                ErrorType::Unauthorized => Self {
                    status: Some(401),
                    ..Self::new("http", e.to_string())
                },
                // `{err:#}` は原因の連鎖 (source) まで 1 行で出す。twilight の総称文
                // ("request fields have invalid values" 等) だけでは原因が分からないため。
                ErrorType::Validation => Self::usage(format!("{err:#}")),
                ErrorType::RequestTimedOut
                | ErrorType::RequestError
                | ErrorType::RequestCanceled => Self::new("transport", format!("{err:#}")),
                // エラー応答の body が JSON でない (502 の HTML ページ等)。サーバ側の
                // 一時的な不調なので transport とし、数 KB になりうる body は出さない。
                ErrorType::Parsing { .. } => Self::new(
                    "transport",
                    "Discord returned an error response that is not JSON",
                ),
                _ => Self::new("internal", e.to_string()),
            };
        }
        // 応答 body の読み取り失敗 (接続が途中で切れた等) は、通信の不調なので transport。
        if let Some(e) = err.downcast_ref::<twilight_http::response::DeserializeBodyError>()
            && matches!(
                e.kind(),
                twilight_http::response::DeserializeBodyErrorType::Chunking
            )
        {
            return Self::new("transport", format!("{err:#}"));
        }
        // `{:#}` は、anyhow が積んだ原因の連鎖 (context) も 1 行にまとめて出す。
        Self::new("internal", format!("{err:#}"))
    }

    /// プロセスの exit code。使い方の誤りは 2 (clap と同じ)、それ以外は 1。
    pub fn exit_code(&self) -> u8 {
        if self.kind == "usage" { 2 } else { 1 }
    }

    /// stderr に出す JSON 1 行。message 中の `token` は `***` に置き換える。
    pub fn to_json(&self, token: Option<&str>) -> String {
        let mut body = json!({
            "kind": self.kind,
            "message": redact(&self.message, token),
        });
        if let Some(status) = self.status {
            body["status"] = json!(status);
        }
        if let Some(code) = self.code {
            body["code"] = json!(code);
        }
        json!({ "error": body }).to_string()
    }
}

fn redact(text: &str, token: Option<&str>) -> String {
    match token {
        Some(t) if !t.is_empty() => text.replace(t, "***"),
        _ => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn success_is_compact_by_default() {
        let v = json!({"id": "1", "name": "general"});
        assert_eq!(render_success(&v, false), r#"{"id":"1","name":"general"}"#);
    }

    #[test]
    fn success_can_be_pretty() {
        assert_eq!(
            render_success(&json!({"id": "1"}), true),
            "{\n  \"id\": \"1\"\n}"
        );
    }

    #[test]
    fn config_error_is_classified_as_config() {
        let err = anyhow::Error::from(ConfigError("config file not found".into()));
        let failure = Failure::from_error(&err);
        assert_eq!(failure.kind, "config");
        assert_eq!(failure.exit_code(), 1);
    }

    #[test]
    fn unknown_errors_are_internal() {
        let failure = Failure::from_error(&anyhow::anyhow!("boom"));
        assert_eq!(failure.kind, "internal");
        assert_eq!(failure.exit_code(), 1);
    }

    #[test]
    fn runtime_usage_and_forbidden_errors_are_classified() {
        let usage = anyhow::Error::from(UsageError("empty".into()));
        assert_eq!(Failure::from_error(&usage).exit_code(), 2);
        let forbidden = anyhow::Error::from(Forbidden("not yours".into()));
        let failure = Failure::from_error(&forbidden);
        assert_eq!(failure.kind, "forbidden");
        assert_eq!(failure.exit_code(), 1);
    }

    #[test]
    fn partial_send_is_classified_by_its_inner_error() {
        let err = anyhow::Error::from(PartialSend {
            sent: vec![],
            error: anyhow::Error::from(UsageError("x".into())),
        });
        assert_eq!(Failure::from_error(&err).kind, "usage");
    }

    #[test]
    fn usage_exits_with_2() {
        assert_eq!(Failure::usage("bad").exit_code(), 2);
    }

    #[test]
    fn json_carries_status_and_code_when_present() {
        let failure = Failure {
            kind: "http",
            message: "Unknown Channel".into(),
            status: Some(404),
            code: Some(10003),
        };
        let line: Value = serde_json::from_str(&failure.to_json(None)).unwrap();
        assert_eq!(
            line,
            json!({"error": {"kind": "http", "message": "Unknown Channel", "status": 404, "code": 10003}})
        );
    }

    #[test]
    fn token_is_redacted() {
        let failure = Failure::new("internal", "header Bot s3cr3t was rejected");
        let line = failure.to_json(Some("s3cr3t"));
        assert!(!line.contains("s3cr3t"));
        assert!(line.contains("Bot ***"));
    }

    #[test]
    fn field_errors_are_appended_to_the_message() {
        let body = br#"{"code":50035,"message":"Invalid Form Body","errors":{"content":{"_errors":[{"code":"BASE_TYPE_REQUIRED"}]}}}"#;
        let message = with_field_errors("Invalid Form Body".into(), body);
        assert_eq!(
            message,
            r#"Invalid Form Body: {"content":{"_errors":[{"code":"BASE_TYPE_REQUIRED"}]}}"#
        );
    }

    #[test]
    fn message_is_unchanged_without_field_errors() {
        let message = with_field_errors(
            "Unknown Channel".into(),
            br#"{"code":10003,"message":"Unknown Channel"}"#,
        );
        assert_eq!(message, "Unknown Channel");
        assert_eq!(with_field_errors("x".into(), b"<html>"), "x");
    }
}
