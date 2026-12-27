use super::{
    AgentAdapter, AgentEvent, Capabilities, Invocation, LaunchRequest, ModelInfo, NO_MCP_SERVER,
    Permission, ToolEvent, Usage, available_permissions, profiles, string_event, temp_file,
};
use serde_json::Value;
use std::{io, path::Path};
use tokio::process::Command;

/// Google Gemini CLI.
pub struct Gemini;

impl AgentAdapter for Gemini {
    fn id(&self) -> &'static str {
        "gemini"
    }
    fn executable(&self) -> &'static str {
        "gemini"
    }
    fn permissions(&self) -> &'static [Permission] {
        available_permissions()
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            model_selection: true,
            model_catalog: "cli_catalog",
            reasoning_efforts: &[],
            permission_profiles: profiles(false),
            session_resume: true,
            configured_mcp: false,
            structured_output: false,
            text_streaming: "delta",
            usage: true,
            cancellation: true,
        }
    }

    fn catalog_command(&self, executable: &Path) -> io::Result<Option<Command>> {
        let mut command = Command::new(executable);
        command.args(["models", "list", "--output-format", "json"]);
        Ok(Some(command))
    }

    fn parse_catalog(&self, output: &[u8]) -> io::Result<Vec<ModelInfo>> {
        let catalog: Vec<Value> = serde_json::from_slice(output).map_err(io::Error::other)?;
        Ok(catalog
            .iter()
            .filter_map(|model| {
                Some(ModelInfo {
                    id: model["id"].as_str()?.to_owned(),
                    display_name: model["displayName"].as_str().map(str::to_owned),
                    reasoning_efforts: vec![],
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
        let policy = temp_file(".toml", &policy(request.permission))?;
        let mut command = Command::new(executable);
        command
            .current_dir(workspace)
            .args([
                "--output-format",
                "stream-json",
                "--skip-trust",
                "--extensions",
                "none",
                "--allowed-mcp-server-names",
                NO_MCP_SERVER,
                "--approval-mode",
                if request.permission == Permission::TrustedTools {
                    "yolo"
                } else {
                    "default"
                },
                "--admin-policy",
            ])
            .arg(policy.path());
        super::add_model_options(&mut command, request.options);
        if let Some(id) = &request.session.native_id {
            command.arg("--resume").arg(id);
        }
        Ok(Invocation {
            command,
            stdin: Some(request.prompt.to_owned()),
            artifacts: vec![policy],
        })
    }

    fn parse_line(&self, line: &str) -> io::Result<Vec<AgentEvent>> {
        let event: Value = serde_json::from_str(line).map_err(io::Error::other)?;
        let tool = |status: Option<&str>| ToolEvent {
            tool_id: event["tool_id"].as_str().map(str::to_owned),
            tool: event["tool_name"].as_str().map(str::to_owned),
            status: status.map(str::to_owned),
        };
        Ok(match event["type"].as_str() {
            Some("init") => {
                let mut events = string_event(&event["session_id"], AgentEvent::Session);
                events.extend(string_event(&event["model"], AgentEvent::Model));
                events
            }
            Some("message") if event["role"] == "assistant" => {
                string_event(&event["content"], AgentEvent::Delta)
            }
            Some("tool_use") => vec![AgentEvent::ToolStarted(tool(None))],
            Some("tool_result") => {
                let status = if event["status"] == "success" {
                    "completed"
                } else {
                    "failed"
                };
                vec![AgentEvent::ToolCompleted(tool(Some(status)))]
            }
            Some("error") if event["severity"] == "error" => {
                string_event(&event["message"], AgentEvent::Error)
            }
            Some("result") => {
                let stats = &event["stats"];
                let mut events = Vec::new();
                if !stats.is_null() {
                    events.push(AgentEvent::Usage(Usage {
                        prompt_tokens: stats["input_tokens"].as_u64(),
                        completion_tokens: stats["output_tokens"].as_u64(),
                        provider_details: stats.clone(),
                    }));
                }
                events.push(if event["status"] == "success" {
                    AgentEvent::DeltasCompleted
                } else {
                    AgentEvent::Error(
                        event["error"]["message"]
                            .as_str()
                            .unwrap_or("Gemini run failed")
                            .to_owned(),
                    )
                });
                events
            }
            _ => vec![],
        })
    }
}

/// Admin-tier policy: deny every tool, including MCP tools, except the profile's own.
fn policy(permission: Permission) -> String {
    let mut tools = vec![
        "read_file",
        "read_many_files",
        "list_directory",
        "glob",
        "grep_search",
    ];
    if permission != Permission::ReadOnly {
        tools.extend(["write_file", "replace"]);
    }
    if permission == Permission::TrustedTools {
        tools.push("run_shell_command");
    }
    format!(
        "[[rule]]\ntoolName = \"*\"\ndecision = \"deny\"\npriority = 900\n\n\
         [[rule]]\ntoolName = {tools:?}\ndecision = \"allow\"\npriority = 950\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_stream_events() {
        let events = Gemini
            .parse_line(r#"{"type":"message","role":"user","content":"prompt"}"#)
            .unwrap();
        assert!(events.is_empty());
        let events = Gemini
            .parse_line(r#"{"type":"message","role":"assistant","content":"hi","delta":true}"#)
            .unwrap();
        assert!(matches!(&events[..], [AgentEvent::Delta(text)] if text == "hi"));
        let events = Gemini
            .parse_line(
                r#"{"type":"result","status":"success","stats":{"input_tokens":4,"output_tokens":2}}"#,
            )
            .unwrap();
        assert!(
            matches!(&events[..], [AgentEvent::Usage(usage), AgentEvent::DeltasCompleted] if usage.prompt_tokens == Some(4))
        );
    }

    #[test]
    fn policy_limits_tools_by_profile() {
        let read_only = policy(Permission::ReadOnly);
        assert!(read_only.contains("toolName = \"*\"\ndecision = \"deny\""));
        assert!(!read_only.contains("write_file") && !read_only.contains("run_shell_command"));
        let write = policy(Permission::WorkspaceWrite);
        assert!(write.contains("write_file") && !write.contains("run_shell_command"));
        assert!(policy(Permission::TrustedTools).contains("run_shell_command"));
    }
}
