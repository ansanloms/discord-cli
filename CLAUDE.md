# CLAUDE.md

このリポジトリは、Rust の学習を兼ねて Discord の REST API を操作する CLI を作る。CLI は agent が skill (`ansanloms/skills` の `discord`) から呼び出して使う。

## 学習モード

`.claude/settings.json` で output style を `Learning` にしている。Claude は定型の実装を自分で書き、設計判断が要る箇所は `TODO(human)` を置いてユーザに書かせる。

## 開発フローの例外

- ファイル変更を伴う実装は implementer subagent へ委譲せず、メインループが直接行う。これはグローバルの dev-workflow ルール (`~/.claude/rules/dev-workflow.md`) の実装委譲の義務に対する、このリポジトリ限定の例外である。
  - 理由: output style はメインの会話と fork にだけ効き、それ以外の subagent には効かない (<https://code.claude.com/docs/en/output-styles.md>)。実装を委譲すると `TODO(human)` が出ず、学習にならない。
  - 代償: メインループのコンテキストが膨らむ。学習の費用として受け入れる。
- worktree を切らず、メイン checkout でブランチを切り替えて作業する。これはグローバルの worktree ルール (`~/.claude/rules/worktree.md`) の「メイン checkout のブランチを切り替えない」に対する、このリポジトリ限定の例外である。
  - 理由: このリポジトリでは作業を並行させない。ユーザはメイン checkout を開いた nvim で `TODO(human)` を書くので、worktree の奥にコードがあると編集の妨げになる。
  - ブランチを切ること、PR を作ること、レビューを行うことは dev-workflow ルールのとおりに行う。main へ直接コミットしない。
- 調査の委譲 (research-worker) と `/code-review` の委譲 (code-review-runner) は、dev-workflow ルールのとおりに行う。
- 上記以外の工程 (計画・承認・レビュー・コミット / PR) は dev-workflow ルールに従う。

## コーディング規約

- コードのコメント (`//`・`//!`・`///`) は日本語で書く。理由: ユーザが Rust を学習しながら読むため。
- ただし clap の derive が `--help` の文面に使う doc コメント (`src/cli.rs` の構造体・enum・フィールドに付けた `///`) は英語で書く。CLI の出力 (`--help`・エラー文言) は英語にすると決めているため。日本語の説明は、その上に `//` で添える。
