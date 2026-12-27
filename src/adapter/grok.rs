use super::{
    AgentAdapter, AgentEvent, Capabilities, Invocation, LaunchRequest, ModelInfo, Permission,
    Usage, available_permissions, parse_messages_stream, profiles, require_native_executable,
};
use std::{io, path::Path};
use tokio::process::Command;

/// xAI Grok Build CLI.
pub struct Grok;

impl AgentAdapter for Grok {
    fn id(&self) -> &'static str {
        "grok"
    }
    fn executable(&self) -> &'static str {
        "grok"
    }
    fn permissions(&self) -> &'static [Permission] {
        available_permissions()
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            model_selection: true,
            model_catalog: "cli_catalog",
            reasoning_efforts: &["none", "minimal", "low", "medium", "high", "xhigh", "max"],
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
            .map(str::trim)
            .filter_map(|line| line.strip_prefix("* ").or_else(|| line.strip_prefix("- ")))
            .filter_map(|line| line.split_whitespace().next())
            .map(|id| ModelInfo {
                id: id.to_owned(),
                display_name: None,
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
        let mut command = Command::new(executable);
        command.current_dir(workspace).args([
            "--no-auto-update",
            "--output-format",
            "streaming-messages-json",
            "--include-partial-messages",
            "--no-memory",
            "--deny",
            "MCPTool(*)",
        ]);
        if request.permission == Permission::TrustedTools {
            command.arg("--always-approve");
        } else {
            command.args([
                "--permission-mode",
                "dontAsk",
                "--no-subagents",
                "--deny",
                "Bash",
                "--deny",
                "WebFetch",
                "--deny",
                "WebSearch",
            ]);
            if request.permission == Permission::ReadOnly {
                command.args(["--tools", "read_file,grep,list_dir", "--deny", "Edit"]);
            } else {
                command.args([
                    "--tools",
                    "read_file,grep,list_dir,search_replace,write",
                    "--allow",
                    "Edit",
                ]);
            }
        }
        super::add_model_options(&mut command, request.options);
        if let Some(schema) = &request.options.output_schema {
            require_native_executable(executable)?;
            command.arg("--json-schema").arg(schema.to_string());
        }
        if let Some(id) = &request.session.native_id {
            command.arg("--resume").arg(id);
        }
        // Without a value, -p reads the prompt from stdin. It must be the last argument.
        command.arg("-p");
        Ok(Invocation {
            command,
            stdin: Some(request.prompt.to_owned()),
            artifacts: vec![],
        })
    }

    fn parse_line(&self, line: &str) -> io::Result<Vec<AgentEvent>> {
        parse_messages_stream(line, Usage::claude)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_model_catalog() {
        let models = Grok
            .parse_catalog(b"Default model: grok-4.6\n\nAvailable models:\n  * grok-4.6 (default)\n  - grok-4.5\n")
            .unwrap();
        let ids: Vec<_> = models.iter().map(|model| model.id.as_str()).collect();
        assert_eq!(ids, ["grok-4.6", "grok-4.5"]);
    }
}
