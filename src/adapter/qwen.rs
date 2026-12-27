use super::{
    AgentAdapter, AgentEvent, Capabilities, Invocation, LaunchRequest, NO_MCP_SERVER, Permission,
    Usage, available_permissions, parse_messages_stream, profiles, temp_file,
};
use std::{ffi::OsString, io, path::Path};
use tokio::process::Command;

/// Qwen Code.
pub struct Qwen;

impl AgentAdapter for Qwen {
    fn id(&self) -> &'static str {
        "qwen"
    }
    fn executable(&self) -> &'static str {
        "qwen"
    }
    fn permissions(&self) -> &'static [Permission] {
        available_permissions()
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            model_selection: true,
            model_catalog: "unavailable",
            reasoning_efforts: &[],
            permission_profiles: profiles(false),
            session_resume: true,
            configured_mcp: false,
            structured_output: true,
            text_streaming: "delta",
            usage: true,
            cancellation: true,
        }
    }

    fn invocation(
        &self,
        executable: &Path,
        workspace: &Path,
        request: LaunchRequest<'_>,
    ) -> io::Result<Invocation> {
        let mut command = Command::new(executable);
        command.current_dir(workspace).args([
            "--output-format",
            "stream-json",
            "--include-partial-messages",
            "--extensions",
            "none",
            "--allowed-mcp-server-names",
            NO_MCP_SERVER,
            "--approval-mode",
            match request.permission {
                Permission::ReadOnly => "default",
                Permission::WorkspaceWrite => "auto-edit",
                Permission::TrustedTools => "yolo",
            },
        ]);
        if request.permission != Permission::TrustedTools {
            for tool in ["read_file", "glob", "grep_search", "list_directory"] {
                command.args(["--core-tools", tool]);
            }
            if request.permission == Permission::WorkspaceWrite {
                command.args(["--core-tools", "write_file", "--core-tools", "edit"]);
            }
            // These stay available despite the core tool allowlist. `agent` can start other CLIs.
            for tool in [
                "agent",
                "skill",
                "enter_worktree",
                "exit_worktree",
                "send_message",
            ] {
                command.args(["--exclude-tools", tool]);
            }
        }
        if !request.session.persist {
            command.arg("--chat-recording=false");
        }
        super::add_model_options(&mut command, request.options);
        let mut artifacts = Vec::new();
        if let Some(schema) = &request.options.output_schema {
            let file = temp_file(".json", &schema.to_string())?;
            let mut value = OsString::from("@");
            value.push(file.path());
            command.arg("--json-schema").arg(value);
            artifacts.push(file);
        }
        if let Some(id) = &request.session.native_id {
            command.arg("--resume").arg(id);
        }
        Ok(Invocation {
            command,
            stdin: Some(request.prompt.to_owned()),
            artifacts,
        })
    }

    fn parse_line(&self, line: &str) -> io::Result<Vec<AgentEvent>> {
        // Unlike Claude Code, input_tokens already includes cached tokens.
        parse_messages_stream(line, |raw| Usage {
            prompt_tokens: raw["input_tokens"].as_u64(),
            completion_tokens: raw["output_tokens"].as_u64(),
            provider_details: raw,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_does_not_count_cached_tokens_twice() {
        let events = Qwen
            .parse_line(r#"{"type":"result","is_error":false,"result":"hi","usage":{"input_tokens":10,"output_tokens":5,"cache_read_input_tokens":8,"total_tokens":15}}"#)
            .unwrap();
        assert!(
            matches!(&events[..], [AgentEvent::Usage(usage), AgentEvent::Message(text)] if usage.prompt_tokens == Some(10) && text == "hi")
        );
    }
}
