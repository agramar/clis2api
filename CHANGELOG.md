# Changelog

Notable changes to this project are recorded here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- HTTP API for running Codex, Claude Code, OpenCode, Antigravity, Copilot, Gemini, Qwen Code and Grok, with SSE event replay, cancellation and timeouts.
- Session resume, model and reasoning effort selection, structured output and opt-in MCP support, depending on the agent.
- Text-only OpenAI-compatible chat completions endpoint.
- `read-only`, `workspace-write` and administrator-enabled `trusted-tools` permission profiles.
- `usage_limit_reached` error, separate from `rate_limited`, with the CLI's own message for both.
- DNS rebinding protection: without a token, only requests with a loopback `Host` are accepted.
- Documentation in English, Korean, Simplified Chinese and Japanese, also published as a website.
