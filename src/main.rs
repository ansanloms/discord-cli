mod cli;
mod commands;
mod config;
mod output;

use std::process::ExitCode;

use clap::error::ErrorKind;
use clap::{CommandFactory, Parser};
use serde_json::Value;
use twilight_http::Client;
use twilight_model::id::Id;
use twilight_model::id::marker::ChannelMarker;

use crate::cli::{
    ChannelCommand, Cli, Command, MemberCommand, MessageCommand, ThreadCommand, UserCommand,
};
use crate::config::Config;
use crate::output::{Failure, PartialSend};

// twilight-http は async 専用なので、tokio のランタイムの上で main を動かす。
// 1 回の起動で数リクエストしか打たないので、スレッド 1 本 (current_thread) で足りる。
#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    // TLS の暗号処理に ring を使うと宣言する。twilight-http (rustls) が要求する。
    // 2 回目以降の呼び出しは Err になるだけで害が無いので、結果は捨てる。
    let _ = rustls::crypto::ring::default_provider().install_default();

    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(e) => {
            // --help・--version と、サブコマンドが 1 つも無い `discord` (`discord --pretty` を含む) は、
            // 通常どおりテキストで出す。`discord message` のように動詞が欠けた場合も clap は
            // 同じ種類を返すが、それは使い方の誤りなので JSON にする
            // (agent が stderr を JSON として読むため)。
            let args: Vec<String> = std::env::args_os()
                .skip(1)
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            if matches!(e.kind(), ErrorKind::DisplayHelp | ErrorKind::DisplayVersion) {
                e.exit();
            }
            if has_no_subcommand(&args) {
                match e.kind() {
                    ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand => e.exit(),
                    // `discord --pretty` はグローバルオプションがあるぶん、clap は
                    // MissingSubcommand を返す。引数が無い場合と揃えて、ヘルプを stderr に出して 2 で終える。
                    ErrorKind::MissingSubcommand => {
                        eprintln!("{}", Cli::command().render_help());
                        return ExitCode::from(2);
                    }
                    _ => {}
                }
            }
            let failure = Failure::usage(e.render().to_string().trim_end());
            eprintln!("{}", failure.to_json(None));
            return ExitCode::from(failure.exit_code());
        }
    };

    // 設定ファイルからトークンとギルド ID を読む。読めなければ (guild_id の欠落も含む)、
    // ここで JSON のエラーを出して終える。
    let config = match config::load() {
        Ok(config) => config,
        Err(e) => {
            let failure = Failure::from_error(&e.into());
            eprintln!("{}", failure.to_json(None));
            return ExitCode::from(failure.exit_code());
        }
    };

    let token = config.token.as_str();

    match run(&cli, &config).await {
        // 204 など、出す body が無いときは stdout に何も出さない。
        Ok(None) => ExitCode::SUCCESS,
        Ok(Some(value)) => {
            println!("{}", output::render_success(&value, cli.pretty));
            ExitCode::SUCCESS
        }
        Err(err) => {
            // 分割送信の途中で失敗したときは、送信済みのメッセージを先に stdout へ出す。
            if let Some(partial) = err.downcast_ref::<PartialSend>() {
                let sent = Value::Array(partial.sent.clone());
                println!("{}", output::render_success(&sent, cli.pretty));
            }
            let failure = Failure::from_error(&err);
            // エラー文言にトークンが紛れ込んでいたら伏せる。
            eprintln!("{}", failure.to_json(Some(token)));
            ExitCode::from(failure.exit_code())
        }
    }
}

/// プログラム名より後の引数に、サブコマンドの語が 1 つも無いか。
///
/// 全引数が `-` で始まる (オプションだけ、または空) なら、サブコマンドは無い。
fn has_no_subcommand(args: &[String]) -> bool {
    args.iter().all(|a| a.starts_with('-'))
}

/// コマンドが触るチャンネルの ID。ギルドの照合の対象になる。
///
/// ギルドに属するか確かめる必要が無いコマンド (`user me` と、設定のギルドを使う 3 つ) は `None`。
/// ワイルドカードの腕を置かない。コマンドを足したら、ここで分類しないとコンパイルが通らない。
fn target_channel(command: &Command) -> Option<Id<ChannelMarker>> {
    match command {
        Command::User(UserCommand::Me) => None,
        Command::Channel(ChannelCommand::List) => None,
        Command::Channel(ChannelCommand::Get { channel }) => Some(*channel),
        Command::Message(command) => Some(match command {
            MessageCommand::Send { channel, .. }
            | MessageCommand::List { channel, .. }
            | MessageCommand::Get { channel, .. }
            | MessageCommand::Edit { channel, .. }
            | MessageCommand::Delete { channel, .. }
            | MessageCommand::React { channel, .. }
            | MessageCommand::Pin { channel, .. }
            | MessageCommand::Unpin { channel, .. }
            | MessageCommand::Pins { channel, .. } => *channel,
        }),
        Command::Thread(ThreadCommand::Create { channel, .. }) => Some(*channel),
        // スレッドもチャンネルとして引けるので、スレッド自身の ID で照合する。
        Command::Thread(ThreadCommand::Rename { thread, .. }) => Some(*thread),
        Command::Thread(ThreadCommand::Active) => None,
        Command::Thread(ThreadCommand::Archived { channel, .. }) => Some(*channel),
        Command::Member(MemberCommand::List { .. }) => None,
    }
}

/// クライアントを作り、サブコマンドを実行する。`None` は「出す body が無い」(204)。
/// 失敗はすべて `?` で main へ返し、main が JSON 1 行にして出す。
async fn run(cli: &Cli, config: &Config) -> anyhow::Result<Option<Value>> {
    let token = config.token.as_str();
    let guild = config.guild_id;
    let client = Client::new(token.to_string());

    // チャンネルを触るコマンドは、本処理の前に 1 か所でギルドを照合する。
    // 各コマンドの関数には照合を散らさない。
    let checked = match target_channel(&cli.command) {
        Some(channel) => Some(commands::ensure_in_guild(&client, channel, guild).await?),
        None => None,
    };

    match &cli.command {
        Command::User(UserCommand::Me) => commands::user::me(&client).await.map(Some),
        Command::Channel(ChannelCommand::List) => {
            commands::channel::list(&client, guild).await.map(Some)
        }
        // `channel get` は照合で取得した応答をそのまま出す (同じ GET を 2 回送らない)。
        Command::Channel(ChannelCommand::Get { .. }) => Ok(checked.map(commands::channel::get)),
        Command::Message(command) => run_message(&client, token, command).await,
        Command::Thread(ThreadCommand::Create {
            channel,
            name,
            message,
            kind,
            auto_archive,
        }) => commands::thread::create(&client, *channel, name, *message, *kind, *auto_archive)
            .await
            .map(Some),
        Command::Thread(ThreadCommand::Rename { thread, name }) => {
            // Rename は target_channel が必ず Some を返すので、checked は常にある。
            let checked = checked.expect("thread rename is always guild-checked");
            commands::thread::rename(&client, *thread, name, &checked)
                .await
                .map(Some)
        }
        Command::Thread(ThreadCommand::Active) => {
            commands::thread::active(&client, guild).await.map(Some)
        }
        Command::Thread(ThreadCommand::Archived {
            channel,
            private,
            before,
            limit,
        }) => commands::thread::archived(&client, *channel, *private, before.as_deref(), *limit)
            .await
            .map(Some),
        Command::Member(MemberCommand::List { limit, after }) => {
            commands::member::list(&client, guild, *limit, *after)
                .await
                .map(Some)
        }
    }
}

/// `discord message ...` の振り分け。
async fn run_message(
    client: &Client,
    token: &str,
    command: &MessageCommand,
) -> anyhow::Result<Option<Value>> {
    match command {
        MessageCommand::Send {
            channel,
            content,
            content_file,
            reply_to,
            file,
        } => commands::message::send(
            client,
            token,
            *channel,
            content.as_deref(),
            content_file.as_deref(),
            *reply_to,
            file,
        )
        .await
        .map(Some),
        MessageCommand::List {
            channel,
            limit,
            before,
            after,
            around,
        } => commands::message::list(client, *channel, *limit, *before, *after, *around)
            .await
            .map(Some),
        MessageCommand::Get { channel, message } => {
            commands::message::get(client, *channel, *message)
                .await
                .map(Some)
        }
        MessageCommand::Edit {
            channel,
            message,
            content,
            content_file,
        } => commands::message::edit(
            client,
            *channel,
            *message,
            content.as_deref(),
            content_file.as_deref(),
        )
        .await
        .map(Some),
        MessageCommand::Delete { channel, message } => {
            commands::message::delete(client, *channel, *message).await
        }
        MessageCommand::React {
            channel,
            message,
            emoji,
        } => commands::message::react(client, *channel, *message, emoji).await,
        MessageCommand::Pin { channel, message } => {
            commands::message::pin(client, *channel, *message).await
        }
        MessageCommand::Unpin { channel, message } => {
            commands::message::unpin(client, *channel, *message).await
        }
        MessageCommand::Pins {
            channel,
            limit,
            before,
        } => commands::message::pins(client, *channel, *limit, *before)
            .await
            .map(Some),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(args: &[&str]) -> Option<u64> {
        let mut full = vec!["discord"];
        full.extend_from_slice(args);
        let cli = Cli::try_parse_from(full).unwrap();
        target_channel(&cli.command).map(|id| id.get())
    }

    #[test]
    fn channel_scoped_commands_return_their_channel() {
        assert_eq!(target(&["channel", "get", "--channel", "11"]), Some(11));
        for verb in ["get", "delete", "pin", "unpin"] {
            assert_eq!(
                target(&["message", verb, "--channel", "12", "--message", "1"]),
                Some(12),
                "message {verb}"
            );
        }
        assert_eq!(
            target(&["message", "send", "--channel", "13", "--content", "x"]),
            Some(13)
        );
        assert_eq!(target(&["message", "list", "--channel", "14"]), Some(14));
        assert_eq!(target(&["message", "pins", "--channel", "15"]), Some(15));
        assert_eq!(
            target(&[
                "message",
                "edit",
                "--channel",
                "16",
                "--message",
                "1",
                "--content",
                "x"
            ]),
            Some(16)
        );
        assert_eq!(
            target(&[
                "message",
                "react",
                "--channel",
                "17",
                "--message",
                "1",
                "--emoji",
                "👍"
            ]),
            Some(17)
        );
        assert_eq!(
            target(&["thread", "create", "--channel", "18", "--name", "n"]),
            Some(18)
        );
        assert_eq!(target(&["thread", "archived", "--channel", "19"]), Some(19));
    }

    #[test]
    fn missing_subcommand_is_detected_from_args() {
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(has_no_subcommand(&v(&[])));
        assert!(has_no_subcommand(&v(&["--pretty"])));
        assert!(!has_no_subcommand(&v(&["message"])));
        assert!(!has_no_subcommand(&v(&["--pretty", "message"])));
    }

    #[test]
    fn thread_rename_uses_the_thread_id() {
        assert_eq!(
            target(&["thread", "rename", "--thread", "20", "--name", "n"]),
            Some(20)
        );
    }

    #[test]
    fn guild_scoped_commands_and_user_me_are_not_guarded() {
        assert_eq!(target(&["user", "me"]), None);
        assert_eq!(target(&["channel", "list"]), None);
        assert_eq!(target(&["thread", "active"]), None);
        assert_eq!(target(&["member", "list"]), None);
    }
}
