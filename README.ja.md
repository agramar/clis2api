# clis2api

[![CI](https://github.com/agramar/clis2api/actions/workflows/ci.yml/badge.svg)](https://github.com/agramar/clis2api/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

[English](README.md) | [한국어](README.ko.md) | [简体中文](README.zh-CN.md) | **日本語**

[ドキュメントサイト](https://agramar.github.io/clis2api/ja/)

ローカルにインストールされた LLM エージェント CLI を Web API として公開します。Windows、macOS、Linux で動作します。サーバーは現在のユーザーアカウントで実行され、CLI の既存の認証をそのまま使用します。

対応エージェント：

| エージェント | ID | CLI |
| --- | --- | --- |
| OpenAI Codex | `codex` | `codex` |
| Claude Code | `claude` | `claude` |
| OpenCode | `opencode` | `opencode`（V2.2.3 以降） |
| Google Antigravity | `agy` | `agy` |
| GitHub Copilot | `copilot` | `copilot` |
| Google Gemini CLI | `gemini` | `gemini` |
| Qwen Code | `qwen` | `qwen` |
| xAI Grok Build | `grok` | `grok` |

> [!WARNING]
> この API を呼び出せる人は誰でも、あなたのユーザーアカウントでエージェントを実行できます。`CLIS2API_TOKEN` を設定し、リモートアクセスが不要であればループバックアドレスのみで待ち受けてください。使用する前に[セキュリティポリシー](SECURITY.md)をお読みください。

## クイックスタート

安定版の Rust ツールチェーンと、プラットフォームのネイティブリンカーをインストールします。対応するエージェント CLI を 1 つ以上別途インストールしてログインし、次のコマンドを実行します。

```sh
git clone https://github.com/agramar/clis2api.git
cd clis2api
export CLIS2API_TOKEN="choose-a-long-random-value"
cargo run --release
```

PowerShell では `$env:CLIS2API_TOKEN = "choose-a-long-random-value"` でトークンを設定します。

API は既定で `http://127.0.0.1:8765` で待ち受けます。同じ環境変数を設定した別のターミナルから、検出されたエージェントを確認し、メッセージを送信します。

```sh
curl http://127.0.0.1:8765/v1/agents \
  -H "Authorization: Bearer $CLIS2API_TOKEN"

curl http://127.0.0.1:8765/v1/chat/completions \
  -H "Authorization: Bearer $CLIS2API_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"model": "claude", "messages": [{"role": "user", "content": "Hello"}]}'
```

`model` には上の表のエージェント ID を指定します。

## 設定

| 環境変数 | 既定値 |
| --- | --- |
| `CLIS2API_BIND` | `127.0.0.1:8765` |
| `CLIS2API_TOKEN` | 未設定。ループバック以外にバインドする場合は必須。常に設定することを推奨 |
| `CLIS2API_WORKSPACE` | サーバーの現在の作業ディレクトリ |
| `CLIS2API_<ID>_BIN` | エージェント CLI のパス（例：`CLIS2API_CODEX_BIN`）。既定では PATH から CLI を検索 |
| `CLIS2API_ALLOW_TRUSTED_TOOLS` | 未設定。`true` で無制限のコマンド実行プロファイルを有効化 |
| `CLIS2API_CODEX_CONFIGURED_MCP` | 未設定。`true` でリクエストごとのローカル Codex 設定の使用を許可 |
| `CLIS2API_CLAUDE_MCP_CONFIG` | 任意。管理者が指定する MCP の JSON 設定ファイル |
| `CLIS2API_CLAUDE_MCP_ALLOWED_TOOLS` | 任意。許可する MCP ツール名またはサーバー名（カンマ区切り） |
| `CLIS2API_OPENCODE_MCP_SERVERS` | 任意。許可する OpenCode MCP サーバー名（カンマ区切り） |
| `CLIS2API_OPENCODE_MCP_ALLOWED_TOOLS` | 任意。許可する OpenCode MCP ツール名（カンマ区切り） |

信頼できるワークスペースとユーザー設定を使用してください。read-only と workspace-write は CLI ごとに実装が異なる権限プロファイルであり、ワークスペースはプロセスの初期ディレクトリにすぎません。ファイルシステムを厳密に分離するには、OS レベルのサンドボックスが必要です。別のマシンからアクセスする場合は、認証付きの TLS リバースプロキシを使用してください。トークンがない場合、サーバーは `Host` が `localhost` またはループバックアドレスのリクエストのみを受け付け、それ以外には `403 host_not_allowed` を返します。Docker Desktop のクライアントから接続する場合は、到達可能なバインドアドレスとファイアウォールのルールを設定し、`http://host.docker.internal:8765/v1` を使用します。

## API

| メソッド | パス | 説明 |
| --- | --- | --- |
| GET | `/health` | サーバーの稼働状態 |
| GET | `/v1/agents` | 検出された CLI と対応機能 |
| GET | `/v1/agents/{id}` | 個別のエージェントの対応機能 |
| GET | `/v1/agents/{id}/models` | CLI のモデル一覧、またはドキュメントに記載されたモデルエイリアス |
| POST | `/v1/runs` | 実行を開始 |
| GET | `/v1/runs/{id}` | 実行の状態、結果、使用量 |
| GET | `/v1/runs/{id}/events` | SSE イベントの再生と継続受信 |
| POST | `/v1/runs/{id}/cancel` | 実行をキャンセルし、終了状態になるまで待機 |
| GET | `/v1/sessions` | API が管理するセッションの一覧 |
| DELETE | `/v1/sessions/{id}` | API が管理するアイドル状態のセッションを解放 |
| GET | `/v1/models` | 利用可能な CLI エイリアス |
| POST | `/v1/chat/completions` | テキスト専用の OpenAI 互換チャット |

実行リクエストの例：

```json
{
  "agent": "codex",
  "workspace": "default",
  "prompt": "Summarize this project's structure.",
  "permission": "read-only",
  "timeout_seconds": 300,
  "persist_session": true,
  "options": {
    "reasoning_effort": "low"
  }
}
```

エージェントが対応機能として示していれば、同じオプションを複数のエージェントで使用できます。`options.model` はモデルまたはエイリアスを選択し、`options.reasoning_effort` は推論の強度を指定します。使用できる強度はモデルによって異なります。Codex、OpenCode、Antigravity、Gemini、Grok は CLI のモデル一覧を返します。Claude と Copilot はドキュメントに記載されたモデルエイリアスを返し、実際に利用できるかどうかはログイン中のアカウントによって異なります。Qwen は空の一覧を返しますが、モデル名は指定できます。OpenCode では `provider/model#variant` の形式でモデルを選択し、モデルを指定した場合は `reasoning_effort` を variant に変換できます。API は、実行をスケジュールする前に、要求された機能に対応しているかを検証します。

構造化出力が必要な場合は、`options.output_schema` に JSON Schema オブジェクトを指定します。スキーマは CLI ネイティブの構造化出力インターフェイスに渡され、完了した実行にはテキストの結果とともに `structured_output` が含まれます。

### セッション

API の実行は、既定ではセッションを保持しません。新しいセッションを開始するには `persist_session` を `true` に設定します。実行の完了後、返された `session_id` を以降の実行で使用できます。その際、エージェント、権限、MCP の設定は同じである必要があります。モデルと推論の強度は、省略すると前回の選択を引き継ぎ、次のターンで上書きすることもできます。API のセッション識別子は、サーバーの稼働中のみ有効です。セッションの保持を有効にすると、CLI の会話記録がディスクに残ります。OpenCode は、セッションを保持しない API 実行でも、ネイティブセッションをアーカイブとして残します。Antigravity、Copilot、Gemini、Grok も各自のセッションを残します。セッションを削除すると API の対応付けは解放されますが、プロバイダーの会話記録は削除されません。

### 権限とネイティブ機能

| エージェント | `read-only` | `workspace-write` | `trusted-tools` |
| --- | --- | --- | --- |
| Codex | 読み取り専用サンドボックス（読み取り専用コマンドを含む） | ワークスペースに書き込み可能なサンドボックスとコマンド | フルアクセスのサンドボックスモード |
| Claude Code | 制限付きの Read、Glob、Grep ツール | Edit、Write を追加 | Bash、PowerShell を追加 |
| OpenCode | read、glob、grep の権限 | 編集を追加 | シェルと外部ディレクトリを追加 |
| Antigravity | ファイルの読み取り。書き込み、コマンド、URL、MCP は拒否 | ファイルの書き込みを追加 | MCP を除くすべての権限 |
| Copilot | `view`、`glob`、`grep` ツール | ファイル編集ツールを追加 | シェルツールを追加し、すべてのパスと URL を許可 |
| Gemini | ファイルの読み取りと検索ツール | `write_file`、`replace` を追加 | `run_shell_command` を追加 |
| Qwen | ファイルの読み取りと検索ツール | `write_file`、`edit` を追加 | MCP を除くすべてのツール |
| Grok | ファイルの読み取りと検索ツール | ファイル編集ツールを追加 | MCP を除くすべてのツール |

| エージェント | 推論の強度 | 構造化出力 | テキストのストリーミング | 設定済み MCP の使用 |
| --- | --- | --- | --- | --- |
| Codex | 対応 | 対応 | 完成したメッセージ単位 | 対応 |
| Claude Code | 対応 | 対応 | テキストの差分 | 対応 |
| OpenCode | モデルの variant | 非対応 | 完成したテキストパート単位 | 対応 |
| Antigravity | 対応 | 対応 | テキストの差分 | 非対応 |
| Copilot | 対応 | 非対応 | テキストの差分 | 非対応 |
| Gemini | 非対応 | 非対応 | テキストの差分 | 非対応 |
| Qwen | 非対応 | 対応 | テキストの差分 | 非対応 |
| Grok | 対応 | 対応 | テキストの差分 | 非対応 |

すべてのエージェントが、モデルの選択、セッションの再開、キャンセル、使用量の報告に対応しています。Copilot は出力トークンのみを報告するため、チャットのレスポンスに `usage` は含まれません。Windows で Codex の `read-only` と `workspace-write` プロファイルを使うには、Codex のサンドボックスをセットアップし、Codex の `config.toml` の `[windows]` に `sandbox` を設定しておく必要があります。サーバーはこの設定だけを引き継ぎます。値がない場合、Codex はすべてのツール呼び出しを拒否します。Windows で Claude Code と Grok の構造化出力を使うには、npm がインストールする `.cmd` ラッパーではなく、ネイティブの実行ファイルが必要です。

`trusted-tools` は、サーバー管理者が有効にしない限り使用できません。Claude のファイルツールは制限モードで動作します。OpenCode は、生成されたエージェント権限プロファイルとツールポリシーを使って専用サーバーを実行し、グローバルやプロジェクトの設定ファイルは変更しません。このプロファイルはプラグインとスキルを無効にし、サーバーとツールの許可リストがある場合にのみ MCP を有効にします。コマンドや設定済みの MCP ツールは、それぞれの実行権限によっては、ワークスペースの外にもアクセスできます。

実行で MCP を有効にするには、対応する管理者設定を行ったうえで、`workspace-write` または `trusted-tools` とともに `options.configured_mcp: true` を指定します。このとき、Codex はローカル設定を使用し、Claude は指定された MCP ファイルと権限の許可リストを読み込み、OpenCode は設定済みの MCP サーバーとツールのうち指定されたものを有効にします。設定済み MCP の使用に対応していないエージェントはこのオプションを拒否し、MCP ツールはすべてのプロファイルでブロックされます。Grok は自身の設定にある MCP サーバーを起動しますが、ツールの呼び出しは拒否されます。Gemini アダプターはワークスペースを信頼するため、`.gemini` のプロジェクト設定が有効になります。 CLI にある機能でも、プロバイダーのアカウントや組織の設定によっては利用できない場合があります。

ツールの SSE イベントには、取得できる場合に `tool_id`、`tool`、`status` が含まれます。実行オブジェクトには選択したオプションが含まれ、CLI が報告する場合は実際に使用されたモデルも含まれます。プロバイダー固有の使用量の詳細も、実行オブジェクトから確認できます。

チャットリクエストの例：

```json
{
  "model": "claude",
  "messages": [{"role": "user", "content": "Hello"}],
  "stream": true
}
```

サーバートークンを設定した場合は、`Authorization: Bearer <token>` として送信します。チャットは文字列のメッセージを受け付け、通常のレスポンスと SSE に対応します。CLI 側のツールは read-only プロファイルで動作することがあります。モデル、セッション、MCP、スキーマのオプションは実行 API で使用できます。OpenAI 形式のクライアント関数呼び出しとマルチモーダル入力には、まだ対応していません。

### エラー

失敗した実行は `status` が `"failed"` または `"timed_out"` になり、`error` に次のいずれかのコードが入ります。チャットは対応する HTTP ステータスを返します。ストリーミングのチャットはすでに `200` で始まっているため、`[DONE]` の前に、実行のコードを含む `{"error": {"code", "message"}}` をストリームで送ります。

| 実行の `error` | チャットのステータスとコード | 意味 |
| --- | --- | --- |
| `usage_limit_reached` | `429 usage_limit_reached` | アカウントの使用量の上限に達した。リセットされるまで待つ必要がある |
| `rate_limited` | `429 rate_limited` | 短時間のリクエストが多すぎる。しばらくしてから再試行する |
| `authentication_required` | `502 agent_authentication_required` | CLI にログインしていない |
| `timeout` | `504 timeout` | `timeout_seconds` を超えた |
| その他 | `502 agent_failed` | その他の失敗 |

`usage_limit_reached` と `rate_limited` では、CLI の元のメッセージが実行の `error_message` とチャットエラーの `message` に入ります。上限がリセットされる時刻が含まれていることもよくあります。CLI がメッセージを stderr にのみ出力した場合、実行の `error_message` は `null` です。その他のエラーの元のメッセージには、パスやアカウント情報が含まれる可能性があるため返しません。コードは CLI の文言から判定するため、未知のメッセージは別のコードになることがあります。

## アーキテクチャ

- `adapter.rs`：`AgentAdapter` が、CLI の検出、対応機能、プロセスのコマンド生成、正規化されたイベントの解析を定義します。新しい実装を `main.rs` に登録すれば、API やスケジューラーを変更せずにプロバイダーを追加できます。
- `process.rs`：stdin/stdout/stderr の非同期処理と、プロセスツリーのライフタイム管理を行います。Windows の Job Object と Unix のプロセスグループを使用します。
- `runs.rs`：共通の実行状態、上限付きのキューと履歴、キャンセル、タイムアウト、イベントの再生を扱います。
- `main.rs`：Axum のルート、認証、OpenAI 互換テキストレスポンスへの変換を扱います。

サーバーは、実行と管理セッションをそれぞれ最大 128 件メモリに保持し、一度に 1 件の実行のみを処理します。`timeout_seconds` は待機時間を含まず、実行の開始時点から計測します。チャットリクエストの接続を切ると該当する実行はキャンセルされますが、`/v1/runs` で開始した実行は継続します。1 つのセッションで待機中または実行中にできるターンは 1 つだけです。実行の使用量には、正規化されたプロンプト/補完のトークン数と、プロバイダー固有の詳細オブジェクトが含まれます。レート制限の詳細は CLI の出力によって異なります。CLI がインストール済みと表示されるのは、実行ファイルが見つかったことを意味します。認証が有効かどうかは、実際にリクエストを実行して確認します。

## 開発

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

Windows でのスモークテストでは、Codex CLI 0.180.0 と Claude Code 2.1.358 を使い、実行 API、SSE の再生、ネイティブセッションの再開、モデルの選択、構造化出力を確認しました。Claude のファイル編集、シェルの実行、明示的に許可したローカル MCP テストツールも成功しています。OpenCode V2.6.7 では、モデルの一覧、セッションの再開、ファイルの読み書き、read-only での拒否、シェル、ローカル MCP ツールの呼び出し、ステップごとの使用量、キャンセルを確認しました。Codex のローカル MCP 設定プロファイルについては、適切な設定を用意した別途の統合テストが必要です。Linux と macOS は CI のテストマトリックスに含まれています。Antigravity 1.6.4 と Copilot CLI 1.0.129 は、Windows で実際のサービスを使ってテストしました。Gemini CLI 0.74.1、Qwen Code 0.32.0、Grok 1.0.116 は、実際の CLI をホスト型サービスではなくローカルの模擬モデルサーバーに接続してテストしました。これらのテストでは、3 つの権限プロファイル、セッションの再開、キャンセル、および対応している場合は構造化出力を確認しました。次の統合作業は、名前付きワークスペースプロファイルです。各アダプターは共通のトレイトを実装し、イベントパーサーのテストを含める必要があります。

コントリビューションの方法は [CONTRIBUTING.md](CONTRIBUTING.md)、変更履歴は [CHANGELOG.md](CHANGELOG.md) をご覧ください。

## ライセンス

[MIT](LICENSE)

本プロジェクトは独立したプロジェクトであり、OpenAI、Anthropic、Google、GitHub、Alibaba、xAI、OpenCode とは提携しておらず、これらの承認も受けていません。エージェント CLI は、それぞれのライセンスに従って別途インストールしてください。この API を通じて自分のアカウントを使用する際は、各プロバイダーの規約を守る責任が利用者にあります。
