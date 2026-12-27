# clis2api

[![CI](https://github.com/agramar/clis2api/actions/workflows/ci.yml/badge.svg)](https://github.com/agramar/clis2api/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

[English](README.md) | [한국어](README.ko.md) | **简体中文** | [日本語](README.ja.md)

[文档网站](https://agramar.github.io/clis2api/zh-cn/)

将本地安装的 LLM 智能体 CLI 以 Web API 的形式提供，支持 Windows、macOS 和 Linux。服务器以当前用户账户运行，并使用 CLI 已有的登录认证。

支持的智能体：

| 智能体 | ID | CLI |
| --- | --- | --- |
| OpenAI Codex | `codex` | `codex` |
| Claude Code | `claude` | `claude` |
| OpenCode | `opencode` | `opencode`（V2.2.3 或更高版本） |
| Google Antigravity | `agy` | `agy` |
| GitHub Copilot | `copilot` | `copilot` |
| Google Gemini CLI | `gemini` | `gemini` |
| Qwen Code | `qwen` | `qwen` |
| xAI Grok Build | `grok` | `grok` |

> [!WARNING]
> 任何能够调用此 API 的人都可以用您的用户账户运行智能体。请设置 `CLIS2API_TOKEN`；除非需要远程访问，否则请只监听回环地址。使用前请先阅读[安全策略](SECURITY.md)。

## 快速开始

安装稳定版 Rust 工具链和所在平台的原生链接器。另行安装至少一个受支持的智能体 CLI 并登录，然后运行：

```sh
git clone https://github.com/agramar/clis2api.git
cd clis2api
export CLIS2API_TOKEN="choose-a-long-random-value"
cargo run --release
```

在 PowerShell 中，使用 `$env:CLIS2API_TOKEN = "choose-a-long-random-value"` 设置令牌。

API 默认监听 `http://127.0.0.1:8765`。在另一个设置了相同环境变量的终端中，查看检测到的智能体，然后发送一条消息：

```sh
curl http://127.0.0.1:8765/v1/agents \
  -H "Authorization: Bearer $CLIS2API_TOKEN"

curl http://127.0.0.1:8765/v1/chat/completions \
  -H "Authorization: Bearer $CLIS2API_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"model": "claude", "messages": [{"role": "user", "content": "Hello"}]}'
```

`model` 填写上表中的智能体 ID。

## 配置

| 环境变量 | 默认值 |
| --- | --- |
| `CLIS2API_BIND` | `127.0.0.1:8765` |
| `CLIS2API_TOKEN` | 未设置；绑定非回环地址时必填，建议始终设置 |
| `CLIS2API_WORKSPACE` | 服务器的当前工作目录 |
| `CLIS2API_<ID>_BIN` | 智能体 CLI 的路径，例如 `CLIS2API_CODEX_BIN`。默认在 PATH 中查找 CLI |
| `CLIS2API_ALLOW_TRUSTED_TOOLS` | 未设置；设为 `true` 时启用不受限制的命令执行配置 |
| `CLIS2API_CODEX_CONFIGURED_MCP` | 未设置；设为 `true` 时允许请求选择使用本地 Codex 配置 |
| `CLIS2API_CLAUDE_MCP_CONFIG` | 可选；管理员指定的 MCP JSON 配置文件 |
| `CLIS2API_CLAUDE_MCP_ALLOWED_TOOLS` | 可选；允许的 MCP 工具或服务器名称，以逗号分隔 |
| `CLIS2API_OPENCODE_MCP_SERVERS` | 可选；允许的 OpenCode MCP 服务器名称，以逗号分隔 |
| `CLIS2API_OPENCODE_MCP_ALLOWED_TOOLS` | 可选；允许的 OpenCode MCP 工具名称，以逗号分隔 |

请使用可信的工作区和用户配置。read-only 和 workspace-write 是由各 CLI 自行实现的权限配置，工作区只是进程的初始目录。要实现严格的文件系统隔离，需要使用操作系统级沙箱。从其他机器访问时，请使用带认证的 TLS 反向代理。未设置令牌时，服务器只接受 `Host` 为 `localhost` 或回环地址的请求，其他请求返回 `403 host_not_allowed`。对于 Docker Desktop 客户端，请先配置可访问的绑定地址和防火墙规则，然后使用 `http://host.docker.internal:8765/v1`。

## API

| 方法 | 路径 | 说明 |
| --- | --- | --- |
| GET | `/health` | 服务器健康状态 |
| GET | `/v1/agents` | 检测到的 CLI 及其支持的功能 |
| GET | `/v1/agents/{id}` | 单个智能体支持的功能 |
| GET | `/v1/agents/{id}/models` | CLI 的模型目录或文档中列出的模型别名 |
| POST | `/v1/runs` | 启动一次运行 |
| GET | `/v1/runs/{id}` | 运行状态、结果和用量 |
| GET | `/v1/runs/{id}/events` | 重放并持续接收 SSE 事件 |
| POST | `/v1/runs/{id}/cancel` | 取消运行并等待其进入终止状态 |
| GET | `/v1/sessions` | 列出由 API 管理的会话 |
| DELETE | `/v1/sessions/{id}` | 释放由 API 管理的空闲会话 |
| GET | `/v1/models` | 可用的 CLI 别名 |
| POST | `/v1/chat/completions` | 仅支持文本的 OpenAI 兼容聊天接口 |

运行请求示例：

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

只要智能体声明支持相应功能，就可以对不同智能体使用相同的选项。`options.model` 用于选择模型或别名，`options.reasoning_effort` 用于请求推理强度，可用级别取决于模型。Codex、OpenCode、Antigravity、Gemini 和 Grok 返回其 CLI 的模型目录。Claude 和 Copilot 返回文档中列出的模型别名，实际能否使用取决于登录的账户。Qwen 返回空列表，但可以指定模型名称。OpenCode 使用 `provider/model#variant` 格式选择模型；指定模型后，可以将 `reasoning_effort` 转换为对应的 variant。API 会在安排运行之前验证所请求的功能。

如需结构化输出，请将 `options.output_schema` 设为 JSON Schema 对象。该模式会通过 CLI 原生的结构化输出接口传入，运行完成后除文本结果外还会提供 `structured_output`。

### 会话

API 运行默认不保留会话。要启动新会话，请将 `persist_session` 设为 `true`。运行完成后，可在后续运行中使用返回的 `session_id`，但智能体、权限和 MCP 设置必须相同。省略模型和推理强度时会沿用之前的选择，也可以在下一轮中覆盖。API 会话标识符仅在服务器运行期间有效。启用会话保留后，CLI 的对话记录会留在磁盘上。即使是不保留会话的 API 运行，OpenCode 也会将其原生会话归档保存，Antigravity、Copilot、Gemini 和 Grok 同样会保留各自的会话。删除会话只会释放 API 中的映射，不会删除提供商的对话记录。

### 权限与原生功能

| 智能体 | `read-only` | `workspace-write` | `trusted-tools` |
| --- | --- | --- | --- |
| Codex | 只读沙箱，包括只读命令 | 可写工作区的沙箱和命令 | 完全访问沙箱模式 |
| Claude Code | 受限的 Read、Glob 和 Grep 工具 | 增加 Edit 和 Write | 增加 Bash 和 PowerShell |
| OpenCode | read、glob 和 grep 权限 | 增加编辑 | 增加 shell 和外部目录 |
| Antigravity | 读取文件；拒绝写入、命令、URL 和 MCP | 增加文件写入 | 除 MCP 以外的所有权限 |
| Copilot | `view`、`glob` 和 `grep` 工具 | 增加文件编辑工具 | 增加 shell 工具，允许所有路径和 URL |
| Gemini | 文件读取和搜索工具 | 增加 `write_file` 和 `replace` | 增加 `run_shell_command` |
| Qwen | 文件读取和搜索工具 | 增加 `write_file` 和 `edit` | 除 MCP 以外的所有工具 |
| Grok | 文件读取和搜索工具 | 增加文件编辑工具 | 除 MCP 以外的所有工具 |

| 智能体 | 推理强度 | 结构化输出 | 文本流式输出 | 使用已配置的 MCP |
| --- | --- | --- | --- | --- |
| Codex | 支持 | 支持 | 完整消息 | 支持 |
| Claude Code | 支持 | 支持 | 文本增量 | 支持 |
| OpenCode | 模型 variant | 不支持 | 完整文本片段 | 支持 |
| Antigravity | 支持 | 支持 | 文本增量 | 不支持 |
| Copilot | 支持 | 不支持 | 文本增量 | 不支持 |
| Gemini | 不支持 | 不支持 | 文本增量 | 不支持 |
| Qwen | 不支持 | 支持 | 文本增量 | 不支持 |
| Grok | 支持 | 支持 | 文本增量 | 不支持 |

所有智能体都支持模型选择、会话恢复、取消和用量报告。Copilot 只报告输出 token，因此其聊天响应中没有 `usage`。在 Windows 上，Codex 的 `read-only` 和 `workspace-write` 配置要求已设置好 Codex 沙箱，并且其 `config.toml` 的 `[windows]` 中有 `sandbox` 值。服务器只会传递这一项设置；如果没有该值，Codex 会拒绝所有工具调用。在 Windows 上，Claude Code 和 Grok 的结构化输出需要使用原生可执行文件，而不是 npm 安装的 `.cmd` 包装脚本。

`trusted-tools` 默认禁用，只有服务器管理员启用后才能使用。Claude 的文件工具使用受限模式。OpenCode 会使用生成的智能体权限配置和工具策略运行一个私有服务器，不会更改全局或项目配置文件。该配置会禁用插件和技能，并且只在设置了服务器和工具允许列表时启用 MCP。命令和已配置的 MCP 工具可能会访问工作区以外的内容，具体取决于它们自身的执行权限。

要在运行中启用 MCP，请先完成相应的管理员配置，再将 `options.configured_mcp: true` 与 `workspace-write` 或 `trusted-tools` 一起使用。此时，Codex 使用其本地配置；Claude 加载指定的 MCP 文件和权限允许列表；OpenCode 启用指定的、已预先配置的 MCP 服务器和工具。不支持使用已配置 MCP 的智能体会拒绝该选项，并且其 MCP 工具在所有权限配置中都会被阻止。Grok 仍会启动其自身配置中的 MCP 服务器，但对这些工具的调用会被拒绝。Gemini 适配器会信任工作区，因此 `.gemini` 中的项目设置会生效。 即使 CLI 提供某项功能，能否使用仍可能取决于提供商账户或组织设置。

工具 SSE 事件会在可用时包含 `tool_id`、`tool` 和 `status`。运行对象包含所选的选项，并在 CLI 报告时包含实际使用的模型。各提供商特有的用量详情也可以从运行对象中获取。

聊天请求示例：

```json
{
  "model": "claude",
  "messages": [{"role": "user", "content": "Hello"}],
  "stream": true
}
```

如果设置了服务器令牌，请通过 `Authorization: Bearer <token>` 发送。聊天接口接受字符串消息，支持普通响应和 SSE。CLI 端的工具可能会以 read-only 配置运行。模型、会话、MCP 和模式选项可通过运行 API 使用。目前尚不支持 OpenAI 风格的客户端函数调用和多模态输入。

### 错误

失败的运行的 `status` 为 `"failed"` 或 `"timed_out"`，`error` 中包含以下代码之一。聊天接口返回对应的 HTTP 状态。流式聊天已经以 `200` 开始，因此会在 `[DONE]` 之前通过流发送包含运行代码的 `{"error": {"code", "message"}}`。

| 运行的 `error` | 聊天状态和代码 | 含义 |
| --- | --- | --- |
| `usage_limit_reached` | `429 usage_limit_reached` | 账户的使用额度已用完，需要等待重置 |
| `rate_limited` | `429 rate_limited` | 短时间内请求过多，请稍后重试 |
| `authentication_required` | `502 agent_authentication_required` | CLI 未登录 |
| `timeout` | `504 timeout` | 超过了 `timeout_seconds` |
| 其他 | `502 agent_failed` | 其他失败 |

对于 `usage_limit_reached` 和 `rate_limited`，CLI 的原始消息会放在运行的 `error_message` 和聊天错误的 `message` 中，其中通常包含额度重置的时间。如果 CLI 只将消息输出到 stderr，运行的 `error_message` 为 `null`。其他错误的原始消息可能包含路径或账户信息，因此不会返回。代码根据 CLI 的措辞判断，未识别的消息可能会显示为其他代码。

## 架构

- `adapter.rs`：`AgentAdapter` 定义 CLI 检测、功能声明、进程命令创建和规范化的事件解析。在 `main.rs` 中注册新的实现即可添加提供商，无需更改 API 或调度器。
- `process.rs`：异步处理 stdin/stdout/stderr，并管理进程树的生命周期。使用 Windows Job Object 和 Unix 进程组。
- `runs.rs`：通用运行状态、有界队列与历史记录、取消、超时和事件重放。
- `main.rs`：Axum 路由、认证，以及 OpenAI 兼容文本响应的转换。

服务器最多在内存中保留 128 次运行和 128 个受管会话，并且一次只执行一个运行。`timeout_seconds` 从运行开始时计算，不包括排队时间。断开聊天请求会取消对应的运行，而通过 `/v1/runs` 启动的运行会继续执行。每个会话只能有一个排队中或运行中的轮次。运行用量包含规范化的提示/补全 token 数和提供商特有的详情对象。速率限制的详细程度取决于 CLI 输出。CLI 显示为已安装仅表示找到了可执行文件；认证是否有效需要通过实际运行请求来验证。

## 开发

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

我们在 Windows 上使用 Codex CLI 0.180.0 和 Claude Code 2.1.358 进行了冒烟测试，覆盖运行 API、SSE 重放、原生会话恢复、模型选择和结构化输出。Claude 的文件编辑、shell 执行以及明确允许的本地 MCP 测试工具也已测试成功。OpenCode V2.6.7 的冒烟测试覆盖了模型列表、会话恢复、文件读写、read-only 拒绝、shell、本地 MCP 工具调用、逐步用量和取消。Codex 的本地 MCP 配置还需要在合适的配置下单独进行集成测试。Linux 和 macOS 已包含在 CI 测试矩阵中。Antigravity 1.6.4 和 Copilot CLI 1.0.129 已在 Windows 上使用真实服务进行测试。Gemini CLI 0.74.1、Qwen Code 0.32.0 和 Grok 1.0.116 使用真实 CLI 连接本地模拟模型服务器进行测试，未使用其托管服务。这些测试覆盖了全部三种权限配置、会话恢复、取消，以及受支持时的结构化输出。接下来的集成工作是命名工作区配置。每个适配器都应实现通用 trait，并包含事件解析器测试。

贡献方式请参阅 [CONTRIBUTING.md](CONTRIBUTING.md)，变更记录请参阅 [CHANGELOG.md](CHANGELOG.md)。

## 许可证

[MIT](LICENSE)

本项目为独立项目，与 OpenAI、Anthropic、Google、GitHub、阿里巴巴、xAI 或 OpenCode 没有关联，也未获得其认可。智能体 CLI 需依照各自的许可证另行安装。通过此 API 使用您的账户时，您有责任遵守各提供商的条款。
