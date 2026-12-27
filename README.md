# clis2api

[![CI](https://github.com/agramar/clis2api/actions/workflows/ci.yml/badge.svg)](https://github.com/agramar/clis2api/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

**English** | [한국어](README.ko.md) | [简体中文](README.zh-CN.md) | [日本語](README.ja.md)

[Documentation site](https://agramar.github.io/clis2api/)

Expose locally installed LLM agent CLIs through a web API on Windows, macOS and Linux. The server runs under the current user account and uses the CLI's existing authentication.

Supported agents:

| Agent | ID | CLI |
| --- | --- | --- |
| OpenAI Codex | `codex` | `codex` |
| Claude Code | `claude` | `claude` |
| OpenCode | `opencode` | `opencode` (V2.2.3 or newer) |
| Google Antigravity | `agy` | `agy` |
| GitHub Copilot | `copilot` | `copilot` |
| Google Gemini CLI | `gemini` | `gemini` |
| Qwen Code | `qwen` | `qwen` |
| xAI Grok Build | `grok` | `grok` |

> [!WARNING]
> Anyone who can call this API can run agents as your user account. Set `CLIS2API_TOKEN`, keep the server on loopback unless you need remote access, and read the [security policy](SECURITY.md) first.

## Quick start

Install a stable Rust toolchain and the platform's native linker. Install at least one supported agent CLI separately and sign in to it, then run:

```sh
git clone https://github.com/agramar/clis2api.git
cd clis2api
export CLIS2API_TOKEN="choose-a-long-random-value"
cargo run --release
```

In PowerShell, set the token with `$env:CLIS2API_TOKEN = "choose-a-long-random-value"`.

The API listens on `http://127.0.0.1:8765` by default. From another terminal with the same variable set, check which agents were found, then send a message:

```sh
curl http://127.0.0.1:8765/v1/agents \
  -H "Authorization: Bearer $CLIS2API_TOKEN"

curl http://127.0.0.1:8765/v1/chat/completions \
  -H "Authorization: Bearer $CLIS2API_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"model": "claude", "messages": [{"role": "user", "content": "Hello"}]}'
```

`model` is an agent ID from the table above.

## Configuration

| Environment variable | Default |
| --- | --- |
| `CLIS2API_BIND` | `127.0.0.1:8765` |
| `CLIS2API_TOKEN` | Unset; required for non-loopback binding, recommended always |
| `CLIS2API_WORKSPACE` | Server's current working directory |
| `CLIS2API_<ID>_BIN` | Path to an agent CLI, such as `CLIS2API_CODEX_BIN`. By default the CLI is found on PATH |
| `CLIS2API_ALLOW_TRUSTED_TOOLS` | Unset; `true` enables unrestricted command execution profiles |
| `CLIS2API_CODEX_CONFIGURED_MCP` | Unset; `true` permits opt-in use of the local Codex configuration |
| `CLIS2API_CLAUDE_MCP_CONFIG` | Optional administrator-selected MCP JSON configuration file |
| `CLIS2API_CLAUDE_MCP_ALLOWED_TOOLS` | Optional comma-separated approved MCP tool or server names |
| `CLIS2API_OPENCODE_MCP_SERVERS` | Optional comma-separated approved OpenCode MCP server names |
| `CLIS2API_OPENCODE_MCP_ALLOWED_TOOLS` | Optional comma-separated approved OpenCode MCP tool names |

Use a trusted workspace and user configuration. Read-only and workspace-write are CLI-specific permission profiles, and the workspace is the process's initial directory. Strong filesystem isolation requires an operating-system sandbox. For access from another machine, use an authenticated TLS reverse proxy. Without a token, the server accepts only requests whose `Host` is `localhost` or a loopback address, and answers others with `403 host_not_allowed`. For Docker Desktop clients, configure a reachable bind address and firewall rules, then use `http://host.docker.internal:8765/v1`.

## API

| Method | Path | Description |
| --- | --- | --- |
| GET | `/health` | Server health |
| GET | `/v1/agents` | CLI discovery and supported capabilities |
| GET | `/v1/agents/{id}` | Capabilities of an individual agent |
| GET | `/v1/agents/{id}/models` | Native model catalog or documented model aliases |
| POST | `/v1/runs` | Start a run |
| GET | `/v1/runs/{id}` | Run status, result and usage |
| GET | `/v1/runs/{id}/events` | Replay and follow SSE events |
| POST | `/v1/runs/{id}/cancel` | Cancel a run and wait for its terminal state |
| GET | `/v1/sessions` | List API-managed sessions |
| DELETE | `/v1/sessions/{id}` | Release an idle API-managed session |
| GET | `/v1/models` | Available CLI aliases |
| POST | `/v1/chat/completions` | Text-only OpenAI-compatible chat |

Example run request:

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

The equivalent options work across agents when the advertised capabilities support them. `options.model` selects a native model or alias, and `options.reasoning_effort` requests a model-dependent effort level. Codex, OpenCode, Antigravity, Gemini and Grok return their CLI model catalogs. Claude and Copilot return documented model aliases, whose availability depends on the logged-in account. Qwen returns an empty list, but accepts a model name. OpenCode uses `provider/model#variant` model selection and can translate `reasoning_effort` into that variant when a model is specified. The API validates requested capabilities before scheduling a run.

For structured output, set `options.output_schema` to a JSON Schema object. The CLI receives the schema through its native structured output interface, and completed runs expose `structured_output` along with the text result.

### Sessions

API runs are ephemeral by default. Set `persist_session` to `true` when starting a new session. Use its returned `session_id` after the run completes, on a subsequent run with the same agent, permission and MCP setting. Model and effort selections are inherited when omitted, and can be overridden for the next turn. API session identifiers are valid for the server's lifetime. Native CLI transcripts remain on disk when enabled. OpenCode archives its native sessions even for ephemeral API runs, and Antigravity, Copilot, Gemini and Grok also keep theirs. Deleting a session releases its API mapping and does not delete the provider's transcript.

### Permissions and native features

| Agent | `read-only` | `workspace-write` | `trusted-tools` |
| --- | --- | --- | --- |
| Codex | Read-only sandbox, including read-only commands | Workspace-write sandbox and commands | Full-access sandbox mode |
| Claude Code | Restricted Read, Glob and Grep tools | Adds Edit and Write | Adds Bash and PowerShell |
| OpenCode | Read, glob and grep permissions | Adds edit | Adds shell and external directories |
| Antigravity | File reads; writes, commands, URLs and MCP denied | Adds file writes | All permissions except MCP |
| Copilot | `view`, `glob` and `grep` tools | Adds file editing tools | Adds shell tools, with all paths and URLs allowed |
| Gemini | File read and search tools | Adds `write_file` and `replace` | Adds `run_shell_command` |
| Qwen | File read and search tools | Adds `write_file` and `edit` | All tools except MCP |
| Grok | File read and search tools | Adds file editing tools | All tools except MCP |

| Agent | Reasoning effort | Structured output | Text streaming | Configured MCP |
| --- | --- | --- | --- | --- |
| Codex | Yes | Yes | Complete messages | Yes |
| Claude Code | Yes | Yes | Text deltas | Yes |
| OpenCode | Model variants | No | Complete text parts | Yes |
| Antigravity | Yes | Yes | Text deltas | No |
| Copilot | Yes | No | Text deltas | No |
| Gemini | No | No | Text deltas | No |
| Qwen | No | Yes | Text deltas | No |
| Grok | Yes | Yes | Text deltas | No |

All agents support model selection, session resume, cancellation and usage reporting. Copilot reports output tokens only, so its chat responses have no `usage`. On Windows, the Codex `read-only` and `workspace-write` profiles need the Codex sandbox to be set up, with `sandbox` under `[windows]` in its `config.toml`. The server passes on that setting only; without it, Codex rejects every tool call. On Windows, structured output with Claude Code and Grok needs their native executable instead of the `.cmd` wrapper that npm installs.

`trusted-tools` is disabled unless enabled by the server administrator. The Claude file tools use restricted mode. OpenCode runs a private server with a generated agent permission profile and tool policies, without changing global or project configuration files. Its profile disables plugins and skills, and enables MCP only with the server and tool allowlists. Commands and configured MCP tools can have access outside the configured workspace, depending on their native execution permissions. To enable configured MCP for a run, use `options.configured_mcp: true` with `workspace-write` or `trusted-tools` and the corresponding administrator configuration. Codex then uses its local configuration; Claude loads the configured MCP file and permission allowlist; OpenCode enables the specified preconfigured MCP servers and tools. Agents without configured MCP support reject the option, and their MCP tools are blocked in every profile. Grok still starts the MCP servers in its own configuration, but calls to their tools are denied. The Gemini adapter trusts the workspace, so project settings in `.gemini` take effect. A capability available in the CLI may still depend on provider account or organization settings.

Tool SSE events include `tool_id`, `tool` and `status` when available. Run objects include selected options and the resolved model when the CLI reports it. Provider-specific usage details remain available through the run object.

Example chat request:

```json
{
  "model": "claude",
  "messages": [{"role": "user", "content": "Hello"}],
  "stream": true
}
```

When configured, send the server token as `Authorization: Bearer <token>`. Chat accepts string messages and supports normal responses or SSE. CLI-side tools may operate with the read-only profile. Native model, session, MCP and schema options are available through the run API. OpenAI-style client function calling and multimodal input are pending.

### Errors

A failed run has `status: "failed"` or `"timed_out"` and one of these codes in `error`. Chat returns the matching HTTP status. A streaming chat has already started with `200`, so it sends `{"error": {"code", "message"}}` in the stream before `[DONE]`, with the run code.

| Run `error` | Chat status and code | Meaning |
| --- | --- | --- |
| `usage_limit_reached` | `429 usage_limit_reached` | The account's usage allowance is used up. Wait for it to reset |
| `rate_limited` | `429 rate_limited` | Too many requests in a short time. Retry later |
| `authentication_required` | `502 agent_authentication_required` | The CLI is not logged in |
| `timeout` | `504 timeout` | `timeout_seconds` was exceeded |
| other | `502 agent_failed` | Any other failure |

For `usage_limit_reached` and `rate_limited`, the CLI's own message, which often says when the limit resets, is in `error_message` on the run and in `message` in chat errors. It is `null` on the run if the CLI printed it only to stderr. Messages for other errors are not returned, because they can contain paths or account details. Codes are derived from the CLI's wording, so an unfamiliar message can be reported as another code.

## Architecture

- `adapter.rs`: `AgentAdapter` defines discovery, capabilities, process command creation and normalized event parsing. Register new implementations in `main.rs` to add providers without changing the API or scheduler.
- `process.rs`: asynchronous stdin/stdout/stderr handling and process-tree lifetime management. Uses Windows Job Objects and Unix process groups.
- `runs.rs`: common run state, bounded queue/history, cancellation, timeout and event replay.
- `main.rs`: Axum routes, authentication and OpenAI-compatible text response projection.

The server keeps up to 128 runs and 128 managed sessions in memory and executes one run at a time. `timeout_seconds` counts from when a run starts, not while it is queued. Closing a chat request cancels its run, while runs started with `/v1/runs` continue. A session can have one queued or running turn. Run usage includes normalized prompt/completion token counts and the provider-specific detail object. Rate-limit details depend on the CLI output. CLI presence represents executable discovery; authentication is independently verified by running a request.

## Development

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

Windows smoke tests have exercised Codex CLI 0.180.0 and Claude Code 2.1.358 with the run API, SSE replay, native session resume, model selection, and structured output. Claude file edits, shell execution and an explicitly allowed local MCP test tool have also succeeded. OpenCode V2.6.7 smoke tests exercised model listing, session resume, file read/write, read-only denial, shell, local MCP tool calls, per-step usage and cancellation. Codex's local MCP configuration profile requires a separate integration test with an appropriate configuration. Linux and macOS are included in the CI test matrix. Antigravity 1.6.4 and Copilot CLI 1.0.129 were tested on Windows with their real services. Gemini CLI 0.74.1, Qwen Code 0.32.0 and Grok 1.0.116 were tested with the real CLIs against a scripted local model server, not their hosted services. These tests covered all three permission profiles, session resume, cancellation and, where supported, structured output. The next integration step is named workspace profiles. Each adapter should implement the common trait and include event parser tests.

See [CONTRIBUTING.md](CONTRIBUTING.md) for how to contribute and [CHANGELOG.md](CHANGELOG.md) for changes.

## License

[MIT](LICENSE)

This is an independent project, not affiliated with or endorsed by OpenAI, Anthropic, Google, GitHub, Alibaba, xAI or OpenCode. Agent CLIs are installed separately under their own licenses. You are responsible for following each provider's terms when using your account through this API.
