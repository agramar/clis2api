use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    io::{self, Write},
    path::{Path, PathBuf},
};
use tokio::process::Command;

mod agy;
mod copilot;
mod gemini;
mod grok;
mod opencode;
mod qwen;
pub use agy::Agy;
pub use copilot::Copilot;
pub use gemini::Gemini;
pub use grok::Grok;
pub use opencode::OpenCode;
pub use qwen::Qwen;

/// Allowlisting a server name that does not exist keeps a CLI from starting any MCP server.
const NO_MCP_SERVER: &str = "clis2api-none";

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Permission {
    ReadOnly,
    WorkspaceWrite,
    TrustedTools,
}

#[derive(Clone, Debug, Serialize)]
pub struct PermissionProfile {
    pub permission: Permission,
    pub file_read: bool,
    pub file_write: bool,
    pub command_execution: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct Capabilities {
    pub model_selection: bool,
    pub model_catalog: &'static str,
    pub reasoning_efforts: &'static [&'static str],
    pub permission_profiles: Vec<PermissionProfile>,
    pub session_resume: bool,
    pub configured_mcp: bool,
    pub structured_output: bool,
    pub text_streaming: &'static str,
    pub usage: bool,
    pub cancellation: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct ModelInfo {
    pub id: String,
    pub display_name: Option<String>,
    pub reasoning_efforts: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RunOptions {
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub output_schema: Option<Value>,
    pub configured_mcp: bool,
}

pub struct SessionMode {
    pub persist: bool,
    pub native_id: Option<String>,
}

pub struct LaunchRequest<'a> {
    pub permission: Permission,
    pub prompt: &'a str,
    pub options: &'a RunOptions,
    pub session: &'a SessionMode,
}

#[derive(Debug)]
pub enum AgentEvent {
    Message(String),
    Delta(String),
    /// The text streamed since the last tool call is the final message.
    DeltasCompleted,
    ToolStarted(ToolEvent),
    ToolCompleted(ToolEvent),
    Session(String),
    Model(String),
    StructuredOutput(Value),
    Usage(Usage),
    UsageDelta(Usage),
    Error(String),
}

#[derive(Clone, Debug, Serialize)]
pub struct ToolEvent {
    pub tool_id: Option<String>,
    pub tool: Option<String>,
    pub status: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Usage {
    pub prompt_tokens: Option<u64>,
    pub completion_tokens: Option<u64>,
    pub provider_details: Value,
}

impl Usage {
    fn codex(raw: Value) -> Self {
        Self {
            prompt_tokens: raw["input_tokens"].as_u64(),
            completion_tokens: raw["output_tokens"].as_u64(),
            provider_details: raw,
        }
    }

    fn claude(raw: Value) -> Self {
        let prompt_tokens = raw["input_tokens"].as_u64().map(|input| {
            input
                .saturating_add(raw["cache_read_input_tokens"].as_u64().unwrap_or(0))
                .saturating_add(raw["cache_creation_input_tokens"].as_u64().unwrap_or(0))
        });
        Self {
            prompt_tokens,
            completion_tokens: raw["output_tokens"].as_u64(),
            provider_details: raw,
        }
    }
}

pub struct Invocation {
    pub command: Command,
    pub stdin: Option<String>,
    pub artifacts: Vec<tempfile::NamedTempFile>,
}

/// All CLI-specific invocation and event interpretation lives behind this interface.
pub trait AgentAdapter: Send + Sync {
    fn id(&self) -> &'static str;
    fn executable(&self) -> &'static str;
    fn permissions(&self) -> &'static [Permission];
    fn capabilities(&self) -> Capabilities;
    fn invocation(
        &self,
        executable: &Path,
        workspace: &Path,
        request: LaunchRequest<'_>,
    ) -> io::Result<Invocation>;
    fn parse_line(&self, line: &str) -> std::io::Result<Vec<AgentEvent>>;
    fn catalog_command(&self, _executable: &Path) -> io::Result<Option<Command>> {
        Ok(None)
    }
    fn parse_catalog(&self, _output: &[u8]) -> io::Result<Vec<ModelInfo>> {
        Ok(vec![])
    }
    fn model_aliases(&self) -> Vec<ModelInfo> {
        vec![]
    }

    fn valid_session_id(&self, id: &str) -> bool {
        uuid::Uuid::parse_str(id).is_ok()
    }

    fn validate_native_options(&self, _options: &RunOptions) -> Result<(), &'static str> {
        Ok(())
    }

    fn valid_model_id(&self, model: &str) -> bool {
        model
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-/:".contains(&b))
    }

    fn validate(
        &self,
        permission: Permission,
        options: &RunOptions,
        session_requested: bool,
    ) -> Result<(), &'static str> {
        let capabilities = self.capabilities();
        if !self.permissions().contains(&permission) {
            return Err("unsupported_permission");
        }
        if let Some(model) = &options.model {
            if !capabilities.model_selection {
                return Err("unsupported_model_selection");
            }
            if model.is_empty()
                || model.len() > 128
                || !model.as_bytes()[0].is_ascii_alphanumeric()
                || !self.valid_model_id(model)
            {
                return Err("invalid_model");
            }
        }
        if let Some(effort) = &options.reasoning_effort
            && !capabilities.reasoning_efforts.contains(&effort.as_str())
        {
            return Err("unsupported_reasoning_effort");
        }
        if let Some(schema) = &options.output_schema {
            if !capabilities.structured_output {
                return Err("unsupported_structured_output");
            }
            if !schema.is_object() || schema.to_string().len() > 12_000 {
                return Err("invalid_output_schema");
            }
        }
        if session_requested && !capabilities.session_resume {
            return Err("unsupported_session");
        }
        if options.configured_mcp
            && (!capabilities.configured_mcp || permission == Permission::ReadOnly)
        {
            return Err("unsupported_mcp_profile");
        }
        self.validate_native_options(options)
    }

    fn discover(&self) -> Option<PathBuf> {
        discover_executable(self.id(), self.executable())
    }
}

fn discover_executable(id: &str, executable: &str) -> Option<PathBuf> {
    let key = format!("CLIS2API_{}_BIN", id.to_ascii_uppercase());
    match std::env::var_os(key) {
        Some(path) => PathBuf::from(path)
            .canonicalize()
            .ok()
            .filter(|p| p.is_file()),
        None => which::which(executable).ok(),
    }
}

pub struct Codex;
pub struct Claude;

impl AgentAdapter for Codex {
    fn id(&self) -> &'static str {
        "codex"
    }
    fn executable(&self) -> &'static str {
        "codex"
    }
    fn permissions(&self) -> &'static [Permission] {
        available_permissions()
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            model_selection: true,
            model_catalog: "cli_catalog",
            reasoning_efforts: &[
                "none",
                "minimal",
                "low",
                "medium",
                "high",
                "xhigh",
                "max",
                "ultra",
                "persistent",
            ],
            permission_profiles: profiles(true),
            session_resume: true,
            configured_mcp: std::env::var("CLIS2API_CODEX_CONFIGURED_MCP").as_deref() == Ok("true"),
            structured_output: true,
            text_streaming: "message",
            usage: true,
            cancellation: true,
        }
    }

    fn catalog_command(&self, executable: &Path) -> io::Result<Option<Command>> {
        let mut command = Command::new(executable);
        command.args(["debug", "models"]);
        Ok(Some(command))
    }

    fn parse_catalog(&self, output: &[u8]) -> io::Result<Vec<ModelInfo>> {
        let catalog: Value = serde_json::from_slice(output).map_err(io::Error::other)?;
        let models = catalog["models"]
            .as_array()
            .ok_or_else(|| io::Error::other("invalid model catalog"))?;
        Ok(models
            .iter()
            .filter(|model| model["visibility"] != "hide")
            .filter_map(|model| {
                Some(ModelInfo {
                    id: model["slug"].as_str()?.to_owned(),
                    display_name: model["display_name"].as_str().map(str::to_owned),
                    reasoning_efforts: model["supported_reasoning_levels"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|level| level["effort"].as_str().map(str::to_owned))
                        .collect(),
                })
            })
            .collect())
    }

    fn invocation(
        &self,
        executable: &Path,
        workspace: &Path,
        request: LaunchRequest<'_>,
    ) -> io::Result<Invocation> {
        let sandbox = match request.permission {
            Permission::ReadOnly => "read-only",
            Permission::WorkspaceWrite => "workspace-write",
            Permission::TrustedTools => "danger-full-access",
        };
        let mut command = Command::new(executable);
        command.current_dir(workspace).args([
            "--ask-for-approval",
            "never",
            "--sandbox",
            sandbox,
            "exec",
        ]);
        if request.session.native_id.is_some() {
            command.arg("resume");
        }
        command.args(["--json", "--skip-git-repo-check"]);
        if !request.options.configured_mcp {
            command.arg("--ignore-user-config");
            // Without this setting, Codex on Windows has no sandbox and rejects every tool call.
            if cfg!(windows)
                && let Some(mode) = codex_config().as_deref().and_then(codex_windows_sandbox)
            {
                command.args(["--config", &format!("windows.sandbox=\"{mode}\"")]);
            }
        }
        if !request.session.persist {
            command.arg("--ephemeral");
        }
        add_model_options(&mut command, request.options);
        let mut artifacts = Vec::new();
        if let Some(schema) = &request.options.output_schema {
            let file = temp_file(".json", &schema.to_string())?;
            command.arg("--output-schema").arg(file.path());
            artifacts.push(file);
        }
        if let Some(id) = &request.session.native_id {
            command.arg(id);
        }
        command.arg("-");
        Ok(Invocation {
            command,
            stdin: Some(request.prompt.to_owned()),
            artifacts,
        })
    }

    fn parse_line(&self, line: &str) -> std::io::Result<Vec<AgentEvent>> {
        let event: Value = serde_json::from_str(line).map_err(std::io::Error::other)?;
        let item = &event["item"];
        Ok(match event["type"].as_str() {
            Some("thread.started") => {
                let mut events = string_event(&event["thread_id"], AgentEvent::Session);
                events.extend(string_event(&event["model"], AgentEvent::Model));
                events
            }
            Some("item.started")
                if matches!(item["type"].as_str(), Some("agent_message" | "reasoning")) =>
            {
                vec![]
            }
            Some("item.started") => vec![AgentEvent::ToolStarted(codex_tool(item))],
            Some("item.completed") => match item["type"].as_str() {
                Some("agent_message") => string_event(&item["text"], AgentEvent::Message),
                Some("reasoning") => vec![],
                _ => vec![AgentEvent::ToolCompleted(codex_tool(item))],
            },
            Some("turn.completed") if !event["usage"].is_null() => {
                vec![AgentEvent::Usage(Usage::codex(event["usage"].clone()))]
            }
            Some("turn.failed") => string_event(&event["error"]["message"], AgentEvent::Error),
            Some("error") => string_event(&event["message"], AgentEvent::Error),
            _ => vec![],
        })
    }
}

impl AgentAdapter for Claude {
    fn id(&self) -> &'static str {
        "claude"
    }
    fn executable(&self) -> &'static str {
        "claude"
    }
    fn permissions(&self) -> &'static [Permission] {
        available_permissions()
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            model_selection: true,
            model_catalog: "documented_aliases",
            reasoning_efforts: &["low", "medium", "high", "xhigh", "max"],
            permission_profiles: profiles(false),
            session_resume: true,
            configured_mcp: claude_mcp().is_some(),
            structured_output: true,
            text_streaming: "delta",
            usage: true,
            cancellation: true,
        }
    }

    fn model_aliases(&self) -> Vec<ModelInfo> {
        ["sonnet", "opus", "haiku", "fable"]
            .into_iter()
            .map(|id| ModelInfo {
                id: id.into(),
                display_name: None,
                reasoning_efforts: vec![],
            })
            .collect()
    }

    fn invocation(
        &self,
        executable: &Path,
        workspace: &Path,
        request: LaunchRequest<'_>,
    ) -> io::Result<Invocation> {
        let mut command = Command::new(executable);
        command.env_remove("CLAUDECODE");
        let tools = match request.permission {
            Permission::ReadOnly => "Read,Glob,Grep",
            Permission::WorkspaceWrite => "Read,Glob,Grep,Edit,Write",
            Permission::TrustedTools => "Read,Glob,Grep,Edit,Write,Bash,PowerShell",
        };
        let mcp = if request.options.configured_mcp {
            Some(claude_mcp().ok_or_else(|| io::Error::other("MCP profile unavailable"))?)
        } else {
            None
        };
        let allowed_tools = mcp.as_ref().map_or_else(
            || tools.to_owned(),
            |(_, allowed)| format!("{tools},{allowed}"),
        );
        command.current_dir(workspace).args([
            "-p",
            "--output-format",
            "stream-json",
            "--verbose",
            "--include-partial-messages",
            "--permission-mode",
            "dontAsk",
            "--permission-prompts",
            "none",
            "--restricted",
            "--tools",
            tools,
            "--allowedTools",
            &allowed_tools,
            "--strict-mcp-config",
        ]);
        if let Some((path, _)) = mcp {
            command.arg("--mcp-config").arg(path);
        } else {
            command.args(["--disallowedTools", "mcp__*"]);
        }
        if !request.session.persist {
            command.arg("--no-session-persistence");
        }
        if let Some(id) = &request.session.native_id {
            command.arg("--resume").arg(id);
        }
        add_model_options(&mut command, request.options);
        if let Some(schema) = &request.options.output_schema {
            require_native_executable(executable)?;
            command.arg("--json-schema").arg(schema.to_string());
        }
        Ok(Invocation {
            command,
            stdin: Some(request.prompt.to_owned()),
            artifacts: vec![],
        })
    }

    fn parse_line(&self, line: &str) -> std::io::Result<Vec<AgentEvent>> {
        parse_messages_stream(line, Usage::claude)
    }
}

/// Parses the Claude Code `stream-json` format, which other CLIs also emit.
fn parse_messages_stream(line: &str, usage: fn(Value) -> Usage) -> io::Result<Vec<AgentEvent>> {
    let event: Value = serde_json::from_str(line).map_err(io::Error::other)?;
    Ok(match event["type"].as_str() {
        Some("system") if event["subtype"] == "init" => {
            let mut events = string_event(&event["session_id"], AgentEvent::Session);
            events.extend(string_event(&event["model"], AgentEvent::Model));
            events
        }
        Some("stream_event") => {
            let inner = &event["event"];
            match inner["type"].as_str() {
                Some("content_block_delta") if inner["delta"]["type"] == "text_delta" => {
                    string_event(&inner["delta"]["text"], AgentEvent::Delta)
                }
                Some("content_block_start") if inner["content_block"]["type"] == "tool_use" => {
                    vec![AgentEvent::ToolStarted(ToolEvent {
                        tool_id: inner["content_block"]["id"].as_str().map(str::to_owned),
                        tool: inner["content_block"]["name"].as_str().map(str::to_owned),
                        status: None,
                    })]
                }
                _ => vec![],
            }
        }
        Some("result") => {
            let mut events = Vec::new();
            if !event["usage"].is_null() {
                events.push(AgentEvent::Usage(usage(event["usage"].clone())));
            }
            if event["is_error"] == true {
                events.push(AgentEvent::Error(
                    event["result"]
                        .as_str()
                        .unwrap_or("Agent run failed")
                        .to_owned(),
                ));
            } else {
                events.extend(string_event(&event["result"], AgentEvent::Message));
                if !event["structured_output"].is_null() {
                    events.push(AgentEvent::StructuredOutput(
                        event["structured_output"].clone(),
                    ));
                }
            }
            events
        }
        Some("user") => event["message"]["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|item| item["type"] == "tool_result")
            .filter_map(|item| {
                item["tool_use_id"].as_str().map(|id| {
                    AgentEvent::ToolCompleted(ToolEvent {
                        tool_id: Some(id.to_owned()),
                        tool: None,
                        status: Some(
                            if item["is_error"] == true {
                                "failed"
                            } else {
                                "completed"
                            }
                            .into(),
                        ),
                    })
                })
            })
            .collect(),
        _ => vec![],
    })
}

fn codex_config() -> Option<String> {
    let home = std::env::var_os("CODEX_HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
        .or_else(|| Some(std::env::home_dir()?.join(".codex")))?;
    std::fs::read_to_string(home.join("config.toml")).ok()
}

/// Returns the sandbox mode the user has set up, ignoring the rest of their configuration.
fn codex_windows_sandbox(config: &str) -> Option<&'static str> {
    let config: toml::Table = config.parse().ok()?;
    match config.get("windows")?.get("sandbox")?.as_str()? {
        "elevated" => Some("elevated"),
        "unelevated" => Some("unelevated"),
        _ => None,
    }
}

fn codex_tool(item: &Value) -> ToolEvent {
    ToolEvent {
        tool_id: item["id"].as_str().map(str::to_owned),
        tool: item["tool"]
            .as_str()
            .or_else(|| item["type"].as_str())
            .map(str::to_owned),
        status: item["status"].as_str().map(str::to_owned),
    }
}

fn available_permissions() -> &'static [Permission] {
    if std::env::var("CLIS2API_ALLOW_TRUSTED_TOOLS").as_deref() == Ok("true") {
        &[
            Permission::ReadOnly,
            Permission::WorkspaceWrite,
            Permission::TrustedTools,
        ]
    } else {
        &[Permission::ReadOnly, Permission::WorkspaceWrite]
    }
}

fn profiles(command_execution: bool) -> Vec<PermissionProfile> {
    available_permissions()
        .iter()
        .copied()
        .map(|permission| PermissionProfile {
            permission,
            file_read: true,
            file_write: permission != Permission::ReadOnly,
            command_execution: command_execution || permission == Permission::TrustedTools,
        })
        .collect()
}

fn add_model_options(command: &mut Command, options: &RunOptions) {
    if let Some(model) = &options.model {
        command.arg("--model").arg(model);
    }
    if let Some(effort) = &options.reasoning_effort {
        command.arg("--effort").arg(effort);
    }
}

fn claude_mcp() -> Option<(PathBuf, String)> {
    let path = PathBuf::from(std::env::var_os("CLIS2API_CLAUDE_MCP_CONFIG")?)
        .canonicalize()
        .ok()?;
    let allowed = std::env::var("CLIS2API_CLAUDE_MCP_ALLOWED_TOOLS").ok()?;
    if !path.is_file()
        || allowed.is_empty()
        || !allowed.split(',').all(|tool| {
            tool.starts_with("mcp__")
                && tool.len() > 5
                && tool
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        })
    {
        return None;
    }
    Some((path, allowed))
}

fn temp_file(suffix: &str, content: &str) -> io::Result<tempfile::NamedTempFile> {
    let mut file = tempfile::Builder::new().suffix(suffix).tempfile()?;
    file.write_all(content.as_bytes())?;
    file.flush()?;
    Ok(file)
}

/// Inline JSON arguments do not survive the batch file wrappers that npm creates on Windows.
fn require_native_executable(executable: &Path) -> io::Result<()> {
    if cfg!(windows)
        && executable
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat"))
    {
        return Err(io::Error::other(
            "Structured output requires a native executable on Windows",
        ));
    }
    Ok(())
}

fn string_event(value: &Value, constructor: fn(String) -> AgentEvent) -> Vec<AgentEvent> {
    value
        .as_str()
        .map(|text| vec![constructor(text.to_owned())])
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn codex_keeps_only_a_known_windows_sandbox_mode() {
        let config = "model = \"m\"\n[windows]\nsandbox = \"elevated\"\n";
        assert_eq!(codex_windows_sandbox(config), Some("elevated"));
        assert_eq!(
            codex_windows_sandbox("[windows]\nsandbox = \"other\""),
            None
        );
        assert_eq!(codex_windows_sandbox("model = \"m\""), None);
    }

    #[test]
    fn codex_final_message() {
        let events = Codex
            .parse_line(
                &json!({"type":"item.completed","item":{"type":"agent_message","text":"hello"}})
                    .to_string(),
            )
            .unwrap();
        assert!(matches!(&events[..], [AgentEvent::Message(text)] if text == "hello"));
    }

    #[test]
    fn claude_partial_and_final_message() {
        let events = Claude.parse_line(&json!({"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"hello"}}}).to_string()).unwrap();
        assert!(matches!(&events[..], [AgentEvent::Delta(text)] if text == "hello"));
        let events = Claude.parse_line(&json!({"type":"result","result":"hello","usage":{"input_tokens":2,"output_tokens":1,"cache_read_input_tokens":3,"cache_creation_input_tokens":4},"is_error":false}).to_string()).unwrap();
        assert!(
            matches!(&events[..], [AgentEvent::Usage(usage), AgentEvent::Message(text)] if text == "hello" && usage.prompt_tokens == Some(9))
        );
    }

    #[test]
    fn capabilities_validate_provider_options() {
        let options = RunOptions {
            reasoning_effort: Some("persistent".into()),
            ..Default::default()
        };
        assert!(Codex.validate(Permission::ReadOnly, &options, true).is_ok());
        assert_eq!(
            Claude.validate(Permission::ReadOnly, &options, true),
            Err("unsupported_reasoning_effort")
        );
        let options = RunOptions {
            model: Some("--unexpected-flag".into()),
            ..Default::default()
        };
        assert_eq!(
            Codex.validate(Permission::ReadOnly, &options, false),
            Err("invalid_model")
        );
    }

    #[test]
    fn codex_catalog_normalizes_model_ids_and_effort() {
        let catalog = json!({"models":[{"slug":"visible","display_name":"Visible","visibility":"list","supported_reasoning_levels":[{"effort":"high"}]},{"slug":"hidden","visibility":"hide"}]});
        let models = Codex.parse_catalog(catalog.to_string().as_bytes()).unwrap();
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].id, "visible");
        assert_eq!(models[0].reasoning_efforts, ["high"]);
    }

    #[test]
    fn claude_structured_output_keeps_json_value() {
        let events = Claude.parse_line(&json!({"type":"result","result":"","structured_output":{"answer":"ok"}, "is_error":false}).to_string()).unwrap();
        assert!(
            matches!(&events[..], [AgentEvent::Message(_), AgentEvent::StructuredOutput(value)] if value["answer"] == "ok")
        );
    }
}
