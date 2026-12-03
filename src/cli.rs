//! コマンドラインの定義 (clap の derive)。
//!
//! 注意: 構造体・enum・フィールドに付けた `///` は clap が `--help` の文面に使うので、
//! 英語で書く。日本語の説明は、その上に `//` で添える (`//` は `--help` に出ない)。

use std::path::PathBuf;

use clap::builder::{PossibleValuesParser, TypedValueParser};
use clap::{Parser, Subcommand, ValueEnum};
use twilight_model::id::Id;
use twilight_model::id::marker::{ChannelMarker, EmojiMarker, MessageMarker, UserMarker};
use twilight_model::util::Timestamp;

// CLI 全体。`--help` の冒頭に出る説明文を持つ。
/// A small CLI for the Discord REST API, designed to be driven by AI agents.
///
/// Reads the bot token and guild_id from $XDG_CONFIG_HOME/discord-cli/config.toml
/// (default: ~/.config/discord-cli/config.toml), for example:
/// token = "<bot token>" and guild_id = "<guild id>". Both are required.
/// On Unix the file must be chmod 600.
/// Every operation is confined to that guild: channel-scoped commands first fetch
/// the channel (one extra GET) and refuse any channel outside it, and commands that
/// take a guild always use the configured one.
/// Prints the response body as one JSON line on stdout; errors are one JSON
/// line on stderr. Exit code: 0 success, 1 runtime error, 2 usage error.
#[derive(Debug, Parser)]
#[command(name = "discord", version)]
pub struct Cli {
    // JSON を整形して出す。全サブコマンドで使える (global)。
    /// Pretty-print JSON output.
    #[arg(long, global = true)]
    pub pretty: bool,

    #[command(subcommand)]
    pub command: Command,
}

// 第 1 階層 (名詞)。
#[derive(Debug, Subcommand)]
pub enum Command {
    // ユーザ関連。
    /// Users.
    #[command(subcommand)]
    User(UserCommand),
    // チャンネル関連。
    /// Channels.
    #[command(subcommand)]
    Channel(ChannelCommand),
    // メッセージ関連。
    /// Messages.
    #[command(subcommand)]
    Message(MessageCommand),
    // スレッド関連。
    /// Threads.
    #[command(subcommand)]
    Thread(ThreadCommand),
    // ギルドメンバー関連。
    /// Guild members.
    #[command(subcommand)]
    Member(MemberCommand),
}

// `discord user ...` の第 2 階層 (動詞)。
#[derive(Debug, Subcommand)]
pub enum UserCommand {
    // bot 自身のユーザ情報を取得する。トークンが有効かの確認にも使う。
    /// Show the bot user itself (GET /users/@me).
    Me,
}

// `discord channel ...` の第 2 階層 (動詞)。
#[derive(Debug, Subcommand)]
pub enum ChannelCommand {
    // 設定ファイルの guild_id のギルドのチャンネル一覧。
    /// List the channels of the configured guild (GET /guilds/{guild}/channels).
    List,
    // チャンネル 1 件の取得。
    /// Show a channel (GET /channels/{channel}).
    Get {
        // チャンネルの ID。
        /// Channel ID.
        #[arg(long)]
        channel: Id<ChannelMarker>,
    },
}

// `discord message ...` の第 2 階層 (動詞)。
#[derive(Debug, Subcommand)]
pub enum MessageCommand {
    // チャンネルにメッセージを投稿する。
    /// Post a message to a channel (POST /channels/{channel}/messages).
    ///
    /// Text over 2000 characters is split into several messages sent in order.
    /// Output is always a JSON array of the created messages.
    Send {
        // 投稿先チャンネルの ID。型が Id<ChannelMarker> なので、clap はその FromStr で
        // 文字列を変換する。数字以外や 0 は、ここで usage エラーになる。
        /// Channel ID.
        #[arg(long)]
        channel: Id<ChannelMarker>,

        // 本文。`-` で始まる本文 (箇条書きなど) もオプションと誤認しないようにする。
        // 本文・本文ファイル・添付のどれか 1 つは必須。
        /// Message text. Conflicts with --content-file.
        #[arg(
            long,
            allow_hyphen_values = true,
            conflicts_with = "content_file",
            required_unless_present_any = ["content_file", "file"]
        )]
        content: Option<String>,

        // 本文を読むファイル。絶対パスか `-` (stdin)。
        /// Read the text from this absolute path, or `-` for stdin.
        #[arg(long, value_parser = parse_content_file)]
        content_file: Option<PathBuf>,

        // 返信先メッセージの ID。指定すると、そのメッセージへの返信として投稿する。
        // 省略できるので Option で受ける (指定が無ければ None)。
        /// Reply to this message ID (applied to the first message only).
        #[arg(long)]
        reply_to: Option<Id<MessageMarker>>,

        // 添付ファイル。複数回指定できる。
        /// Attach a file by absolute path (repeatable; first message only).
        #[arg(long, value_parser = parse_absolute_path)]
        file: Vec<PathBuf>,
    },
    // メッセージの一覧。
    /// List messages (GET /channels/{channel}/messages).
    List {
        // チャンネルの ID。
        /// Channel ID.
        #[arg(long)]
        channel: Id<ChannelMarker>,

        // 取得する件数 (1-100)。
        /// Number of messages (1-100).
        #[arg(long, value_parser = clap::value_parser!(u16).range(1..=100))]
        limit: Option<u16>,

        // このメッセージ ID より前だけ。after・around とは併用できない。
        /// Only messages before this message ID.
        #[arg(long, conflicts_with_all = ["after", "around"])]
        before: Option<Id<MessageMarker>>,

        // このメッセージ ID より後だけ。before・around とは併用できない。
        /// Only messages after this message ID.
        #[arg(long, conflicts_with_all = ["before", "around"])]
        after: Option<Id<MessageMarker>>,

        // このメッセージ ID の前後。before・after とは併用できない。
        /// Messages around this message ID.
        #[arg(long, conflicts_with_all = ["before", "after"])]
        around: Option<Id<MessageMarker>>,
    },
    // メッセージ 1 件の取得。
    /// Show a message (GET /channels/{channel}/messages/{message}).
    Get {
        // チャンネルの ID。
        /// Channel ID.
        #[arg(long)]
        channel: Id<ChannelMarker>,
        // メッセージの ID。
        /// Message ID.
        #[arg(long)]
        message: Id<MessageMarker>,
    },
    // bot 自身の投稿の編集。
    /// Edit a message posted by the bot itself (PATCH).
    Edit {
        // チャンネルの ID。
        /// Channel ID.
        #[arg(long)]
        channel: Id<ChannelMarker>,
        // メッセージの ID。
        /// Message ID.
        #[arg(long)]
        message: Id<MessageMarker>,
        // 新しい本文 (1-2000 文字)。--content-file とは併用できない。
        /// New text (1-2000 characters). Conflicts with --content-file.
        #[arg(
            long,
            allow_hyphen_values = true,
            conflicts_with = "content_file",
            required_unless_present = "content_file"
        )]
        content: Option<String>,
        // 新しい本文を読むファイル。絶対パスか `-` (stdin)。
        /// Read the new text from this absolute path, or `-` for stdin.
        #[arg(long, value_parser = parse_content_file)]
        content_file: Option<PathBuf>,
    },
    // bot 自身の投稿の削除。
    /// Delete a message posted by the bot itself (DELETE).
    Delete {
        // チャンネルの ID。
        /// Channel ID.
        #[arg(long)]
        channel: Id<ChannelMarker>,
        // メッセージの ID。
        /// Message ID.
        #[arg(long)]
        message: Id<MessageMarker>,
    },
    // リアクションを付ける。
    /// Add a reaction (PUT .../reactions/{emoji}/@me).
    React {
        // チャンネルの ID。
        /// Channel ID.
        #[arg(long)]
        channel: Id<ChannelMarker>,
        // メッセージの ID。
        /// Message ID.
        #[arg(long)]
        message: Id<MessageMarker>,
        // 絵文字。Unicode か、カスタム絵文字の name:id。
        /// A Unicode emoji, or a custom emoji as name:id.
        #[arg(long, allow_hyphen_values = true, value_parser = parse_emoji)]
        emoji: Emoji,
    },
    // ピン留め。
    /// Pin a message (PUT /channels/{channel}/messages/pins/{message}).
    Pin {
        // チャンネルの ID。
        /// Channel ID.
        #[arg(long)]
        channel: Id<ChannelMarker>,
        // メッセージの ID。
        /// Message ID.
        #[arg(long)]
        message: Id<MessageMarker>,
    },
    // ピン留め解除。
    /// Unpin a message (DELETE /channels/{channel}/messages/pins/{message}).
    Unpin {
        // チャンネルの ID。
        /// Channel ID.
        #[arg(long)]
        channel: Id<ChannelMarker>,
        // メッセージの ID。
        /// Message ID.
        #[arg(long)]
        message: Id<MessageMarker>,
    },
    // ピン留めの一覧。
    /// List pinned messages (GET /channels/{channel}/messages/pins).
    Pins {
        // チャンネルの ID。
        /// Channel ID.
        #[arg(long)]
        channel: Id<ChannelMarker>,
        // 取得する件数 (1-50)。
        /// Number of pins (1-50).
        #[arg(long, value_parser = clap::value_parser!(u16).range(1..=50))]
        limit: Option<u16>,
        // この ISO 8601 の日時より前のピンだけ。
        /// Only pins before this ISO 8601 timestamp.
        #[arg(long, value_parser = parse_timestamp)]
        before: Option<Timestamp>,
    },
}

// `discord thread ...` の第 2 階層 (動詞)。
#[derive(Debug, Subcommand)]
pub enum ThreadCommand {
    // スレッドの作成。--message があればそのメッセージから作る。
    /// Create a thread, from a message if --message is given.
    Create {
        // 親チャンネルの ID。
        /// Parent channel ID.
        #[arg(long)]
        channel: Id<ChannelMarker>,
        // スレッド名。
        /// Thread name.
        #[arg(long, allow_hyphen_values = true)]
        name: String,
        // このメッセージからスレッドを作る。
        /// Start the thread from this message ID.
        #[arg(long)]
        message: Option<Id<MessageMarker>>,
        // スレッドの種類 (省略時は公開)。--message とは併用できない。
        /// Thread type (default: public). Conflicts with --message.
        #[arg(long = "type", value_enum, conflicts_with = "message")]
        kind: Option<ThreadKind>,
        // 自動アーカイブまでの分数。
        /// Auto-archive duration in minutes.
        #[arg(
            long,
            value_parser = PossibleValuesParser::new(["60", "1440", "4320", "10080"])
                .map(|s| s.parse::<u16>().expect("possible values are numeric"))
        )]
        auto_archive: Option<u16>,
    },
    // スレッド名の変更。
    /// Rename a thread (PATCH /channels/{thread}).
    Rename {
        // スレッドの ID。
        /// Thread ID.
        #[arg(long)]
        thread: Id<ChannelMarker>,
        // 新しい名前。
        /// New name.
        #[arg(long, allow_hyphen_values = true)]
        name: String,
    },
    // 設定ファイルの guild_id のギルドのアクティブなスレッド一覧。
    /// List the active threads of the configured guild.
    Active,
    // アーカイブ済みスレッド一覧。
    /// List archived threads of a channel.
    Archived {
        // チャンネルの ID。
        /// Channel ID.
        #[arg(long)]
        channel: Id<ChannelMarker>,
        // 公開ではなく非公開のアーカイブ済みスレッドを引く。
        /// List private archived threads instead of public ones.
        #[arg(long)]
        private: bool,
        // この ISO 8601 の日時より前にアーカイブされたものだけ。
        /// Only threads archived before this ISO 8601 timestamp.
        #[arg(long, value_parser = parse_iso8601)]
        before: Option<String>,
        // 取得する件数 (2-100)。
        // 下限が 2 なのは、Discord が limit=1 に 400 を返すため (2026-12-03 に実測)。
        /// Number of threads (2-100).
        #[arg(long, value_parser = clap::value_parser!(u64).range(2..=100))]
        limit: Option<u64>,
    },
}

// スレッドの種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ThreadKind {
    // 公開スレッド。
    /// Public thread.
    Public,
    // 非公開スレッド。
    /// Private thread.
    Private,
}

// `discord member ...` の第 2 階層 (動詞)。
#[derive(Debug, Subcommand)]
pub enum MemberCommand {
    // メンバー一覧。
    /// List members of the configured guild (GET /guilds/{guild}/members).
    List {
        // 取得する件数 (1-1000)。
        /// Number of members (1-1000).
        #[arg(long, value_parser = clap::value_parser!(u16).range(1..=1000))]
        limit: Option<u16>,
        // このユーザ ID より後のメンバーだけ。
        /// Only members after this user ID.
        #[arg(long)]
        after: Option<Id<UserMarker>>,
    },
}

// リアクションの絵文字。Unicode か、カスタム絵文字 (name:id)。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Emoji {
    Unicode(String),
    Custom { name: String, id: Id<EmojiMarker> },
}

// 本文ファイルのパス。`-` (stdin) か絶対パスだけを受け付ける。
fn parse_content_file(raw: &str) -> Result<PathBuf, String> {
    if raw == "-" {
        return Ok(PathBuf::from("-"));
    }
    parse_absolute_path(raw)
}

// 絶対パスだけを受け付ける (cwd に依存した解釈を避ける)。
fn parse_absolute_path(raw: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(raw);
    if path.is_absolute() {
        Ok(path)
    } else {
        Err(format!("{raw:?} is not an absolute path"))
    }
}

// ISO 8601 の検証だけを行い、元の文字列を返す。
fn parse_iso8601(raw: &str) -> Result<String, String> {
    parse_timestamp(raw).map(|_| raw.to_string())
}

fn parse_timestamp(raw: &str) -> Result<Timestamp, String> {
    Timestamp::parse(raw).map_err(|e| format!("{raw:?} is not an ISO 8601 timestamp: {e}"))
}

// 絵文字の検証。Unicode の名前は twilight-http が URL エンコードするので、
// 空白と長さだけを見る。カスタム絵文字は `name:id` の形式を検証する。
fn parse_emoji(raw: &str) -> Result<Emoji, String> {
    if let Some((name, id)) = raw.split_once(':') {
        let name_ok = (2..=32).contains(&name.chars().count())
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        let id_ok = (1..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit());
        if name_ok && id_ok {
            let id = id
                .parse::<Id<EmojiMarker>>()
                .map_err(|e| format!("invalid emoji ID in {raw:?}: {e}"))?;
            return Ok(Emoji::Custom {
                name: name.to_string(),
                id,
            });
        }
        return Err(format!(
            "{raw:?} is not a valid custom emoji (expected name:id)"
        ));
    }
    let bad = raw.is_empty() || raw.chars().count() > 32 || raw.chars().any(|c| c.is_whitespace());
    if bad {
        return Err(format!("{raw:?} is not a valid Unicode emoji"));
    }
    Ok(Emoji::Unicode(raw.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn message_send_parses_channel_and_content() {
        let cli = Cli::try_parse_from([
            "discord",
            "message",
            "send",
            "--channel",
            "42",
            "--content",
            "- item",
        ])
        .unwrap();
        let Command::Message(MessageCommand::Send {
            channel,
            content,
            content_file,
            reply_to,
            file,
        }) = cli.command
        else {
            panic!("expected message send");
        };
        assert_eq!(channel.get(), 42);
        assert_eq!(content.as_deref(), Some("- item"));
        assert_eq!(content_file, None);
        assert_eq!(reply_to, None);
        assert!(file.is_empty());
    }

    #[test]
    fn message_send_accepts_reply_to() {
        let cli = Cli::try_parse_from([
            "discord",
            "message",
            "send",
            "--channel",
            "42",
            "--content",
            "x",
            "--reply-to",
            "7",
        ])
        .unwrap();
        let Command::Message(MessageCommand::Send { reply_to, .. }) = cli.command else {
            panic!("expected message send");
        };
        assert_eq!(reply_to.map(|id| id.get()), Some(7));
    }

    #[test]
    fn invalid_channel_ids_are_rejected() {
        for bad in ["abc", "0", "-1", "../users"] {
            let result = Cli::try_parse_from([
                "discord",
                "message",
                "send",
                "--channel",
                bad,
                "--content",
                "x",
            ]);
            assert!(result.is_err(), "{bad:?} should be rejected");
        }
    }

    #[test]
    fn unknown_options_are_rejected() {
        assert!(Cli::try_parse_from(["discord", "user", "me", "--bogus"]).is_err());
    }

    fn parses(args: &[&str]) -> bool {
        let mut full = vec!["discord"];
        full.extend_from_slice(args);
        Cli::try_parse_from(full).is_ok()
    }

    #[test]
    fn content_and_content_file_are_exclusive() {
        assert!(!parses(&[
            "message",
            "send",
            "--channel",
            "1",
            "--content",
            "x",
            "--content-file",
            "-"
        ]));
        assert!(parses(&[
            "message",
            "send",
            "--channel",
            "1",
            "--content-file",
            "-"
        ]));
        assert!(parses(&[
            "message",
            "send",
            "--channel",
            "1",
            "--file",
            "/tmp/a.txt"
        ]));
        assert!(!parses(&["message", "send", "--channel", "1"]));
    }

    #[test]
    fn content_file_requires_absolute_path_or_stdin() {
        assert!(parse_content_file("-").is_ok());
        assert!(parse_content_file("/tmp/body.md").is_ok());
        assert!(parse_content_file("body.md").is_err());
        assert!(parse_content_file("./body.md").is_err());
        assert!(parse_absolute_path("rel/a.png").is_err());
    }

    #[test]
    fn list_anchors_are_exclusive() {
        assert!(parses(&[
            "message",
            "list",
            "--channel",
            "1",
            "--before",
            "2"
        ]));
        assert!(!parses(&[
            "message",
            "list",
            "--channel",
            "1",
            "--before",
            "2",
            "--after",
            "3"
        ]));
        assert!(!parses(&[
            "message",
            "list",
            "--channel",
            "1",
            "--around",
            "2",
            "--after",
            "3"
        ]));
    }

    #[test]
    fn limits_are_range_checked() {
        assert!(parses(&[
            "message",
            "list",
            "--channel",
            "1",
            "--limit",
            "100"
        ]));
        assert!(!parses(&[
            "message",
            "list",
            "--channel",
            "1",
            "--limit",
            "0"
        ]));
        assert!(!parses(&[
            "message",
            "list",
            "--channel",
            "1",
            "--limit",
            "101"
        ]));
        assert!(!parses(&[
            "message",
            "pins",
            "--channel",
            "1",
            "--limit",
            "51"
        ]));
        assert!(!parses(&[
            "thread",
            "archived",
            "--channel",
            "1",
            "--limit",
            "1"
        ]));
        assert!(parses(&[
            "thread",
            "archived",
            "--channel",
            "1",
            "--limit",
            "2"
        ]));
        assert!(!parses(&["member", "list", "--limit", "1001"]));
        assert!(parses(&["member", "list", "--limit", "1000"]));
    }

    #[test]
    fn thread_type_and_message_are_exclusive() {
        assert!(parses(&[
            "thread",
            "create",
            "--channel",
            "1",
            "--name",
            "n",
            "--type",
            "private"
        ]));
        assert!(!parses(&[
            "thread",
            "create",
            "--channel",
            "1",
            "--name",
            "n",
            "--message",
            "2",
            "--type",
            "private"
        ]));
        assert!(!parses(&[
            "thread",
            "create",
            "--channel",
            "1",
            "--name",
            "n",
            "--auto-archive",
            "30"
        ]));
        assert!(parses(&[
            "thread",
            "create",
            "--channel",
            "1",
            "--name",
            "n",
            "--auto-archive",
            "1440"
        ]));
    }

    #[test]
    fn timestamps_are_validated() {
        assert!(parses(&[
            "message",
            "pins",
            "--channel",
            "1",
            "--before",
            "2024-01-02T03:04:05.000000+00:00"
        ]));
        assert!(!parses(&[
            "message",
            "pins",
            "--channel",
            "1",
            "--before",
            "yesterday"
        ]));
        assert!(!parses(&[
            "thread",
            "archived",
            "--channel",
            "1",
            "--before",
            "yesterday"
        ]));
    }

    #[test]
    fn guild_commands_take_no_guild_option() {
        assert!(parses(&["channel", "list"]));
        assert!(parses(&["thread", "active"]));
        assert!(parses(&["member", "list"]));
        // `--guild` は廃止した。渡すと未知の引数として usage になる。
        assert!(!parses(&["channel", "list", "--guild", "1"]));
        assert!(!parses(&["thread", "active", "--guild", "1"]));
        assert!(!parses(&["member", "list", "--guild", "1"]));
        assert!(!parses(&[
            "member", "search", "--guild", "1", "--query", "a"
        ]));
    }

    #[test]
    fn emoji_accepts_unicode_and_custom() {
        assert_eq!(parse_emoji("👍"), Ok(Emoji::Unicode("👍".into())));
        // twilight が URL エンコードするので、`#` を含む絵文字も通す。
        assert_eq!(parse_emoji("#️⃣"), Ok(Emoji::Unicode("#️⃣".into())));
        assert_eq!(
            parse_emoji("party_parrot:123456789"),
            Ok(Emoji::Custom {
                name: "party_parrot".into(),
                id: Id::new(123456789)
            })
        );
    }

    #[test]
    fn emoji_rejects_malformed_values() {
        for bad in [
            "",
            "a b",
            "x:123",
            "name:",
            "name:abc",
            "na me:1",
            "name:0",
            "name:123456789012345678901",
        ] {
            assert!(parse_emoji(bad).is_err(), "{bad:?} should be rejected");
        }
        assert!(parse_emoji(&"a".repeat(33)).is_err());
    }
}
