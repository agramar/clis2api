use super::{
    AgentAdapter, AgentEvent, Capabilities, Invocation, LaunchRequest, ModelInfo, Permission,
    ToolEvent, Usage, available_permissions, profiles, string_event,
};
use serde_json::{Value, json};
use std::{io, path::Path};
use tokio::process::Command;

/// GitHub Copilot CLI.
pub struct Copilot;

const READ_TOOLS: &[&str] = &["view", "glob", "grep"];
const WRITE_TOOLS: &[&str] = &["create", "edit", "apply_patch"];
const SHELL_TOOLS: &[&str] = &[
    "bash",
    "read_bash",
    "write_bash",
    "stop_bash",
    "list_bash",
    "powershell",
    "read_powershell",
    "write_powershell",
    "stop_powershell",
    "list_powershell",
];

impl AgentAdapter for Copilot {
    fn id(&self) -> &'static str {
        "copilot"
    }
    fn executable(&self) -> &'static str {
        "copilot"
    }
    fn permissions(&self) -> &'static [Permission] {
        available_permissions()
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            model_selection: true,
            model_catalog: "documented_aliases",
            reasoning_efforts: &["none", "minimal", "low", "medium", "high", "xhigh", "max"],
            permission_profiles: profiles(false),
            session_resume: true,
            configured_mcp: false,
            structured_output: false,
            text_streaming: "delta",
            usage: true,
            cancellation: true,
        }
    }

    fn model_aliases(&self) -> Vec<ModelInfo> {
        vec![ModelInfo {
            id: "auto".into(),
            display_name: None,
            reasoning_efforts: vec![],
        }]
    }

    fn invocation(
        &self,
        executable: &Path,
        workspace: &Path,
        request: LaunchRequest<'_>,
    ) -> io::Result<Invocation> {
        let mut command = Command::new(executable);
        command
            .current_dir(workspace)
            .env_remove("COPILOT_ALLOW_ALL")
            .args([
                "--output-format",
                "json",
                "--no-color",
                "--no-ask-user",
                "--no-auto-update",
                "--disable-builtin-mcps",
            ]);
        // The tool allowlist also hides MCP tools from the user's configuration.
        command.arg("--available-tools").args(READ_TOOLS);
        match request.permission {
            Permission::ReadOnly => {
                command.args(["--deny-tool", "write", "shell"]);
            }
            Permission::WorkspaceWrite => {
                command.args(WRITE_TOOLS);
                command.args(["--allow-tool", "write", "--deny-tool", "shell"]);
            }
            Permission::TrustedTools => {
                command.args(WRITE_TOOLS).args(SHELL_TOOLS);
                command.arg("--allow-all");
            }
        }
        super::add_model_options(&mut command, request.options);
        if let Some(id) = &request.session.native_id {
            command.arg(format!("--resume={id}"));
        }
        Ok(Invocation {
            command,
            stdin: Some(request.prompt.to_owned()),
            artifacts: vec![],
        })
    }

    fn parse_line(&self, line: &str) -> io::Result<Vec<AgentEvent>> {
        let event: Value = serde_json::from_str(line).map_err(io::Error::other)?;
        let data = &event["data"];
        let tool = |status: Option<&str>| ToolEvent {
            tool_id: data["toolCallId"].as_str().map(str::to_owned),
            tool: data["toolName"].as_str().map(str::to_owned),
            status: status.map(str::to_owned),
        };
        Ok(match event["type"].as_str() {
            Some("session.start") => string_event(&data["sessionId"], AgentEvent::Session),
            Some("session.tools_updated") => string_event(&data["model"], AgentEvent::Model),
            Some("assistant.message_delta") => {
                string_event(&data["deltaContent"], AgentEvent::Delta)
            }
            Some("assistant.message") => {
                let mut events = Vec::new();
                // Messages that only request tools have empty content.
                if data["content"]
                    .as_str()
                    .is_some_and(|text| !text.is_empty())
                {
                    events.extend(string_event(&data["content"], AgentEvent::Message));
                }
                if let Some(output) = data["outputTokens"].as_u64() {
                    events.push(AgentEvent::UsageDelta(Usage {
                        prompt_tokens: None,
                        completion_tokens: Some(output),
                        provider_details: json!({"output_tokens": output, "model": data["model"]}),
                    }));
                }
                events
            }
            Some("tool.execution_start") => vec![AgentEvent::ToolStarted(tool(None))],
            Some("tool.execution_complete") => {
                let status = if data["success"] == true {
                    "completed"
                } else {
                    "failed"
                };
                vec![AgentEvent::ToolCompleted(tool(Some(status)))]
            }
            Some("session.error") => string_event(&data["message"], AgentEvent::Error),
            Some("result") => string_event(&event["sessionId"], AgentEvent::Session),
            _ => vec![],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_messages_tools_and_session() {
        let events = Copilot
            .parse_line(
                r#"{"type":"assistant.message","data":{"content":"","outputTokens":50,"model":"m"}}"#,
            )
            .unwrap();
        assert!(
            matches!(&events[..], [AgentEvent::UsageDelta(usage)] if usage.completion_tokens == Some(50))
        );
        let events = Copilot
            .parse_line(
                r#"{"type":"assistant.message","data":{"content":"done","outputTokens":6}}"#,
            )
            .unwrap();
        assert!(
            matches!(&events[..], [AgentEvent::Message(text), AgentEvent::UsageDelta(_)] if text == "done")
        );
        let events = Copilot
            .parse_line(
                r#"{"type":"tool.execution_complete","data":{"toolCallId":"t1","success":false}}"#,
            )
            .unwrap();
        assert!(
            matches!(&events[..], [AgentEvent::ToolCompleted(tool)] if tool.status.as_deref() == Some("failed"))
        );
        let events = Copilot
            .parse_line(r#"{"type":"result","sessionId":"s1","exitCode":0}"#)
            .unwrap();
        assert!(matches!(&events[..], [AgentEvent::Session(id)] if id == "s1"));
    }
}
