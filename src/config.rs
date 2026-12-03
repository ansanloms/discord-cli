//! 設定ファイルからの bot トークンとギルド ID の読み込み。
//!
//! 場所は `$XDG_CONFIG_HOME/discord-cli/config.toml`。`XDG_CONFIG_HOME` が未設定・空・相対パスなら
//! `$HOME/.config/discord-cli/config.toml` を使う (XDG Base Directory の規定どおり)。
//! 中身は `token = "..."` と `guild_id = "..."` の 2 行。
//! `guild_id` は必須で、この CLI の全操作はそのギルドの中に閉じる。
//!
//! トークンを環境変数で渡さないのは、`env` の出力や子プロセスへの引き継ぎで
//! 思わぬところに漏れるのを避けるため。このファイルを読むのはこの CLI だけにする。

use std::ffi::OsString;
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use twilight_model::id::Id;
use twilight_model::id::marker::GuildMarker;

use crate::output::ConfigError;

const APP_DIR: &str = "discord-cli";
const FILE_NAME: &str = "config.toml";

/// 検証済みの設定。
///
/// トークンを持つので、わざと `Debug` を derive しない (`{:?}` で漏れないように)。
pub struct Config {
    pub token: String,
    pub guild_id: Id<GuildMarker>,
}

/// 設定ファイルの中身そのまま (未検証)。
///
/// `deny_unknown_fields` で、`tokne` のような綴り間違いを黙って無視せずエラーにする。
/// `guild_id` は欠落を自前の文言で報告するため、`Option` で受ける。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    token: String,
    guild_id: Option<String>,
}

/// 設定ファイルを探して読み、トークンとギルド ID を返す。
pub fn load() -> Result<Config, ConfigError> {
    let path = config_path(
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
    )
    .ok_or_else(|| {
        ConfigError(
            "cannot locate the config directory: neither XDG_CONFIG_HOME nor HOME is set"
                .to_string(),
        )
    })?;
    let text = read_config(&path)?;
    parse_config(&text, &path)
}

/// 設定ファイルのパスを決める。環境変数の値を引数で受け取るので、テストで差し替えられる。
pub fn config_path(xdg_config_home: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    let base = match xdg_config_home.map(PathBuf::from) {
        // 規定では、XDG_CONFIG_HOME が相対パスなら無視する。空文字も相対パス扱いになる。
        Some(dir) if dir.is_absolute() => dir,
        _ => PathBuf::from(home.filter(|h| !h.is_empty())?).join(".config"),
    };
    Some(base.join(APP_DIR).join(FILE_NAME))
}

/// ファイルを開き、権限を確かめてから中身を読む。
///
/// 権限は、開いたファイルそのもの (`file.metadata()`) から読む。パスで調べてから
/// 開き直すと、その間にファイルが差し替えられる余地が残るため。
fn read_config(path: &Path) -> Result<String, ConfigError> {
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => {
            return Err(ConfigError(format!(
                "config file not found: {} (create it with: token = \"<bot token>\" and guild_id = \"<guild id>\")",
                path.display()
            )));
        }
        Err(e) => {
            return Err(ConfigError(format!(
                "cannot open config file {}: {e}",
                path.display()
            )));
        }
    };

    let metadata = file.metadata().map_err(|e| {
        ConfigError(format!(
            "cannot inspect config file {}: {e}",
            path.display()
        ))
    })?;

    // 通常ファイル以外 (ディレクトリやデバイス等) は受け付けない。
    // なお FIFO はここまで来られない。`File::open` が書き手を待って先に止まるため、
    // この検査では弾けない (設定ファイルを FIFO にする使い方は想定しない)。
    if !metadata.is_file() {
        return Err(ConfigError(format!(
            "config file {} is not a regular file",
            path.display()
        )));
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        check_mode(metadata.permissions().mode(), path)?;
    }

    let mut text = String::new();
    file.read_to_string(&mut text)
        .map_err(|e| ConfigError(format!("cannot read config file {}: {e}", path.display())))?;
    Ok(text)
}

/// group と other に一切の権限を与えていないことを確かめる (ssh の秘密鍵と同じ扱い)。
pub fn check_mode(mode: u32, path: &Path) -> Result<(), ConfigError> {
    if mode & 0o077 != 0 {
        return Err(ConfigError(format!(
            "config file {} must not be accessible by group or others (run: chmod 600 {})",
            path.display(),
            path.display()
        )));
    }
    Ok(())
}

/// TOML を解釈して、トークンとギルド ID を取り出す。
///
/// toml のエラー文言は、誤りのある行をそのまま引用する。`token = abc` (引用符抜け) のような
/// 誤りだとトークンが stderr に出てしまうので、文言は使わず、行番号だけを出す。
pub fn parse_config(text: &str, path: &Path) -> Result<Config, ConfigError> {
    let raw: RawConfig = toml::from_str(text).map_err(|e| {
        let line = e
            .span()
            .and_then(|span| text.get(..span.start))
            .map(|before| before.matches('\n').count() + 1);
        match line {
            Some(n) => ConfigError(format!(
                "failed to parse config file {} at line {n}",
                path.display()
            )),
            None => ConfigError(format!("failed to parse config file {}", path.display())),
        }
    })?;

    if raw.token.is_empty() {
        return Err(ConfigError(format!("token in {} is empty", path.display())));
    }

    // 必須。無いまま進めるとギルドの制限が効かないので、全コマンドをここで止める (fail-closed)。
    let guild_id = raw.guild_id.ok_or_else(|| {
        ConfigError(format!(
            "guild_id in {} is missing (add: guild_id = \"<guild id>\")",
            path.display()
        ))
    })?;
    let guild_id = guild_id
        .parse::<Id<GuildMarker>>()
        .map_err(|_| ConfigError(format!("guild_id in {} is not a valid ID", path.display())))?;

    Ok(Config {
        token: raw.token,
        guild_id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p() -> &'static Path {
        Path::new("/cfg/config.toml")
    }

    #[test]
    fn xdg_config_home_is_used_when_absolute() {
        let path = config_path(Some("/xdg".into()), Some("/home/u".into()));
        assert_eq!(path, Some(PathBuf::from("/xdg/discord-cli/config.toml")));
    }

    #[test]
    fn empty_or_relative_xdg_falls_back_to_home() {
        for xdg in [None, Some(""), Some("relative/dir")] {
            let path = config_path(xdg.map(OsString::from), Some("/home/u".into()));
            assert_eq!(
                path,
                Some(PathBuf::from("/home/u/.config/discord-cli/config.toml")),
                "{xdg:?}"
            );
        }
    }

    #[test]
    fn no_xdg_and_no_home_gives_none() {
        assert_eq!(config_path(None, None), None);
        assert_eq!(config_path(None, Some("".into())), None);
    }

    const GUILD: &str = "guild_id = \"552111564228919310\"\n";

    fn err_of(text: &str) -> String {
        match parse_config(text, p()) {
            Ok(_) => panic!("expected an error for {text:?}"),
            Err(e) => e.0,
        }
    }

    #[test]
    fn token_and_guild_id_are_parsed() {
        let config = parse_config(&format!("token = \"abc\"\n{GUILD}"), p()).unwrap();
        assert_eq!(config.token, "abc");
        assert_eq!(config.guild_id.get(), 552111564228919310);
    }

    #[test]
    fn empty_token_is_rejected() {
        let err = err_of(&format!("token = \"\"\n{GUILD}"));
        assert!(err.contains("is empty"), "{err}");
    }

    #[test]
    fn unknown_keys_are_rejected() {
        assert!(parse_config(&format!("token = \"abc\"\n{GUILD}tokne = \"x\"\n"), p()).is_err());
    }

    #[test]
    fn missing_token_is_rejected() {
        assert!(parse_config(GUILD, p()).is_err());
    }

    #[test]
    fn missing_guild_id_is_rejected() {
        let err = err_of("token = \"abc\"\n");
        assert!(err.contains("guild_id"), "{err}");
        assert!(err.contains("is missing"), "{err}");
    }

    #[test]
    fn empty_or_invalid_guild_id_is_rejected() {
        for bad in ["", "abc", "0", "-1", "12 3"] {
            let err = err_of(&format!("token = \"abc\"\nguild_id = \"{bad}\"\n"));
            assert!(err.contains("is not a valid ID"), "{bad:?}: {err}");
        }
        // 文字列でなく数値で書いた場合も、設定の誤りとして止まる。
        assert!(parse_config("token = \"abc\"\nguild_id = 123\n", p()).is_err());
    }

    #[test]
    fn syntax_errors_report_the_line_but_not_the_content() {
        let err = err_of("# comment\ntoken = s3cr3t-unquoted\n");
        assert!(!err.contains("s3cr3t"), "{err}");
        assert!(err.contains("at line 2"), "{err}");
    }

    #[test]
    fn owner_only_modes_pass() {
        for mode in [0o100600, 0o100400] {
            assert!(check_mode(mode, p()).is_ok(), "{mode:o}");
        }
    }

    #[test]
    fn group_or_other_access_is_rejected() {
        for mode in [0o100644, 0o100640, 0o100604, 0o100660] {
            assert!(check_mode(mode, p()).is_err(), "{mode:o}");
        }
    }
}
