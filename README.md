# discord-cli

A small CLI for the Discord REST API, designed to be driven by AI agents.
It is built on [twilight-http](https://crates.io/crates/twilight-http).

- Success: the response body is printed to stdout as one JSON line (`--pretty` to indent).
- Failure: one JSON line on stderr, `{"error":{"kind":"...","message":"...","status":N,"code":N}}`.
- Exit code: `0` success, `1` runtime error, `2` usage error.

## Install

```sh
cargo install --path .
```

The Rust toolchain is pinned by `rust-toolchain.toml`.

## Configuration

The bot token and the guild ID are read from `$XDG_CONFIG_HOME/discord-cli/config.toml`
(`~/.config/discord-cli/config.toml` when `XDG_CONFIG_HOME` is unset, empty, or a relative path).
They are not read from environment variables. Both keys are required (values are TOML strings).

```sh
mkdir -p ~/.config/discord-cli
touch ~/.config/discord-cli/config.toml
chmod 600 ~/.config/discord-cli/config.toml
# then edit the file with your editor:
#   token = "<bot token>"
#   guild_id = "<guild id>"
```

Every operation is confined to the guild in `guild_id`:

- A missing, empty, or invalid `guild_id` is a `kind: "config"` error (exit code `1`) for every
  command, including `user me`.
- Commands that take a channel (`channel get`, all `message` commands, `thread create`,
  `thread archived`, and `thread rename` with the thread ID) first fetch the channel
  (`GET /channels/{id}`, one extra request) and refuse it unless it belongs to the configured
  guild. A channel of another guild, or one without a guild (a DM), is refused with
  `kind: "forbidden"` and exit code `1`, for reads as well as writes.
- `channel list`, `thread active` and `member list` always use the configured guild; there is no
  `--guild` option.

On Unix, the CLI refuses to run if the file is accessible by group or others.
Parse errors report only the line number, so the token is never echoed.

## Commands

```sh
discord user me
discord channel list
discord channel get --channel <ID>
discord message send --channel <ID> [--content <TEXT> | --content-file <ABS_PATH|->] [--reply-to <ID>] [--file <ABS_PATH>]...
discord message list --channel <ID> [--limit 1-100] [--before <ID> | --after <ID> | --around <ID>]
discord message get --channel <ID> --message <ID>
discord message edit --channel <ID> --message <ID> [--content <TEXT> | --content-file <ABS_PATH|->]
discord message delete --channel <ID> --message <ID>
discord message react --channel <ID> --message <ID> --emoji <UNICODE | name:id>
discord message pin --channel <ID> --message <ID>
discord message unpin --channel <ID> --message <ID>
discord message pins --channel <ID> [--limit 1-50] [--before <ISO 8601>]
discord thread create --channel <ID> --name <NAME> [--message <ID> | --type public|private] [--auto-archive 60|1440|4320|10080]
discord thread rename --thread <ID> --name <NAME>
discord thread active
discord thread archived --channel <ID> [--private] [--before <ISO 8601>] [--limit 1-100]
discord member list [--limit 1-1000] [--after <USER_ID>]
```

Run `discord --help` or `discord <command> --help` for details.

### Behavior notes

- `message send` splits text longer than 2000 characters into several messages and sends them
  in order. `--reply-to` and `--file` apply to the first message only. The output is always a
  JSON array of the created messages, even for a single message.
- If a split send fails midway, the array of messages already sent is printed to stdout, the
  error goes to stderr, and the exit code is `1`.
- `--file` names are sanitized: characters other than ASCII letters, digits, `.`, `-` and `_`
  (spaces, Japanese, parentheses, ...) become `_`, and a name that ends up empty or only dots
  becomes `file`. For example `my report (1).png` is attached as `my_report__1_.png`.
- `message send` and `message edit` only notify user mentions (`<@id>`) and the author of the
  replied-to message. `@everyone`, `@here` and role mentions stay in the text but do not ping.
  There is no option to override this.
- Whitespace-only chunks are never sent, and a whitespace-only body is a usage error.
- `--content-file` and `--file` take absolute paths; `--content-file -` reads stdin.
  Relative paths are a usage error.
- `message edit` and `message delete` only work on messages posted by the bot itself. Other
  messages are refused before any write request is made, with `kind: "forbidden"` and exit code `1`.
- `message delete`, `react`, `pin` and `unpin` return no body (HTTP 204): nothing is printed
  and the exit code is `0`.
- Read requests (GET) are retried up to 3 times on 5xx responses and timeouts (waits of 1s, 2s,
  4s). Writes are never retried. Rate limits (429) are handled by twilight.
- Requests with `--file` use a 120 second timeout; all others use twilight's default of 10 seconds.
