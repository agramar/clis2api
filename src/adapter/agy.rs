use super::{
    AgentAdapter, AgentEvent, Capabilities, Invocation, LaunchRequest, ModelInfo, Permission,
    ToolEvent, Usage, available_permissions, profiles, string_event, temp_file,
};
use serde_json::{Value, json};
use std::{io, path::Path};
use tokio::process::Command;

/// Google Antigravity CLI.
pub struct Agy;

impl AgentAdapter for Agy {
    fn id(&self) -> &'static str {
        "agy"
    }
    fn executable(&self) -> &'static str {
        "agy"
    }
    fn permissions(&self) -> &'static [Permission] {
        available_permissions()
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            model_selection: true,
            model_catalog: "cli_catalog",
            reasoning_efforts: &["none", "low", "medium", "high", "xhigh", "max"],
            permission_profiles: profiles(false),
            session_resume: true,
            configured_mcp: false,
            structured_output: true,
            text_streaming: "delta",
            usage: true,
            cancellation: true,
        }
    }

    fn catalog_command(&self, executable: &Path) -> io::Result<Option<Command>> {
        let mut command = Command::new(executable);
        command.arg("models");
        Ok(Some(command))
    }

    fn parse_catalog(&self, output: &[u8]) -> io::Result<Vec<ModelInfo>> {
        let output = std::str::from_utf8(output).map_err(io::Error::other)?;
        Ok(output
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .map(|(id, name)| ModelInfo {
                id: id.trim().to_owned(),
                display_name: Some(name.trim().to_owned()),
                reasoning_efforts: vec![],
            })
            .collect())
    }

    fn invocation(
        &self,
        executable: &Path,
        workspace: &Path,
        request: LaunchRequest<'_>,
    ) -> io::Result<Invocation> {
        let mut artifacts = vec![temp_file(
            ".json",
            &settings(request.permission).to_string(),
        )?];
        let mut command = Command::new(executable);
        command
            .current_dir(workspace)
            .args([
                "--input-format",
                "stream-json",
                "--output-format",
                "stream-json",
                "--no-server",
                "--disable-slash-commands",
                "--settings",
            ])
            .arg(artifacts[0].path());
        match request.permission {
            Permission::ReadOnly => command.args(["--mode", "default"]),
            Permission::WorkspaceWrite => command.args(["--mode", "accept-edits"]),
            Permission::TrustedTools => command.arg("--dangerously-skip-permissions"),
        };
        super::add_model_options(&mut command, request.options);
        if let Some(schema) = &request.options.output_schema {
            let file = temp_file(".json", &schema.to_string())?;
            command.arg("--json-schema").arg(file.path());
            artifacts.push(file);
        }
        if let Some(id) = &request.session.native_id {
            command.arg("--conversation").arg(id);
        }
        let prompt = json!({"event": "user", "message": {"content": request.prompt}});
        Ok(Invocation {
            command,
            stdin: Some(format!("{prompt}\n")),
            artifacts,
        })
    }

    fn parse_line(&self, line: &str) -> io::Result<Vec<AgentEvent>> {
        let event: Value = serde_json::from_str(line).map_err(io::Error::other)?;
        Ok(match event["event"].as_str() {
            Some("init") => {
                let mut events = string_event(&event["conversation_id"], AgentEvent::Session);
                events.extend(string_event(&event["init"]["model"], AgentEvent::Model));
                events
            }
            Some("step_update") => {
                let step = &event["step_update"];
                match step["step_type"].as_str() {
                    Some("agent_response") => string_event(&step["text_delta"], AgentEvent::Delta),
                    Some("tool") => {
                        let mut tool = ToolEvent {
                            tool_id: step["step_index"].as_u64().map(|index| index.to_string()),
                            tool: step["tool_name"].as_str().map(str::to_owned),
                            status: None,
                        };
                        match step["state"].as_str() {
                            Some("ACTIVE") => vec![AgentEvent::ToolStarted(tool)],
                            Some(state) => {
                                tool.status = Some(
                                    if state == "DONE" {
                                        "completed"
                                    } else {
                                        "failed"
                                    }
                                    .into(),
                                );
                                vec![AgentEvent::ToolCompleted(tool)]
                            }
                            None => vec![],
                        }
                    }
                    _ => vec![],
                }
            }
            Some("result") => {
                let result = &event["result"];
                let mut events = Vec::new();
                if !result["usage"].is_null() {
                    events.push(AgentEvent::Usage(usage(result["usage"].clone())));
                }
                if result["status"] == "SUCCESS" {
                    events.extend(string_event(&result["response"], AgentEvent::Message));
                    if !result["structured_output"].is_null() {
                        events.push(AgentEvent::StructuredOutput(
                            result["structured_output"].clone(),
                        ));
                    }
                } else {
                    events.push(AgentEvent::Error(
                        result["error"]
                            .as_str()
                            .unwrap_or("Antigravity run failed")
                            .to_owned(),
                    ));
                }
                events
            }
            _ => vec![],
        })
    }
}

/// Session-only settings. Deny rules win over the user's own allow rules.
fn settings(permission: Permission) -> Value {
    let mut deny = vec!["mcp(*)"];
    if permission != Permission::TrustedTools {
        deny.extend(["command(*)", "read_url(*)", "execute_url(*)"]);
    }
    if permission == Permission::ReadOnly {
        deny.push("write_file(*)");
    }
    json!({"permissions": {"deny": deny}})
}

fn usage(raw: Value) -> Usage {
    // input_tokens excludes cached tokens; output_tokens includes thinking tokens.
    Usage {
        prompt_tokens: raw["input_tokens"]
            .as_u64()
            .map(|input| input.saturating_add(raw["cache_read_tokens"].as_u64().unwrap_or(0))),
        completion_tokens: raw["output_tokens"].as_u64(),
        provider_details: raw,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_session_tools_and_result() {
        let events = Agy
            .parse_line(r#"{"event":"init","conversation_id":"c1","init":{}}"#)
            .unwrap();
        assert!(matches!(&events[..], [AgentEvent::Session(id)] if id == "c1"));
        let events = Agy
            .parse_line(r#"{"event":"step_update","step_update":{"step_index":4,"state":"ERROR","step_type":"tool","tool_name":"write_file"}}"#)
            .unwrap();
        assert!(
            matches!(&events[..], [AgentEvent::ToolCompleted(tool)] if tool.tool_id.as_deref() == Some("4") && tool.status.as_deref() == Some("failed"))
        );
        let events = Agy
            .parse_line(r#"{"event":"result","result":{"status":"SUCCESS","response":"hi","structured_output":{"a":1},"usage":{"input_tokens":10,"output_tokens":4,"cache_read_tokens":5}}}"#)
            .unwrap();
        assert!(
            matches!(&events[..], [AgentEvent::Usage(usage), AgentEvent::Message(text), AgentEvent::StructuredOutput(_)] if text == "hi" && usage.prompt_tokens == Some(15))
        );
        let events = Agy
            .parse_line(r#"{"event":"result","result":{"status":"ERROR","response":"","error":"bad model"}}"#)
            .unwrap();
        assert!(matches!(&events[..], [AgentEvent::Error(text)] if text == "bad model"));
    }

    #[test]
    fn restricted_profiles_deny_tools() {
        let denies = |permission, rule: &str| {
            settings(permission)["permissions"]["deny"]
                .as_array()
                .unwrap()
                .contains(&json!(rule))
        };
        assert!(denies(Permission::ReadOnly, "write_file(*)"));
        assert!(denies(Permission::ReadOnly, "command(*)"));
        assert!(denies(Permission::WorkspaceWrite, "command(*)"));
        assert!(!denies(Permission::WorkspaceWrite, "write_file(*)"));
        assert!(denies(Permission::TrustedTools, "mcp(*)"));
    }

    #[test]
    fn parses_model_catalog() {
        let models = Agy
            .parse_catalog(b"Fetching available models...\nmodel-high\tModel (High)\n")
            .unwrap();
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].id, "model-high");
    }
}
