use super::{
    AgentAdapter, AgentEvent, Capabilities, Invocation, LaunchRequest, ModelInfo, Permission,
    RunOptions, ToolEvent, Usage, available_permissions, discover_executable, profiles,
    string_event,
};
use serde_json::{Value, json};
use std::{
    io,
    path::{Path, PathBuf},
};
use tokio::process::Command;

pub struct OpenCode;

impl AgentAdapter for OpenCode {
    fn id(&self) -> &'static str {
        "opencode"
    }
    fn executable(&self) -> &'static str {
        "opencode"
    }
    fn permissions(&self) -> &'static [Permission] {
        available_permissions()
    }

    fn discover(&self) -> Option<PathBuf> {
        let executable = discover_executable(self.id(), self.executable())?;
        let output = std::process::Command::new(&executable)
            .arg("--version")
            .output()
            .ok()?;
        if !output.status.success() || !supported_version(&String::from_utf8_lossy(&output.stdout))
        {
            return None;
        }
        Some(executable)
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            model_selection: true,
            model_catalog: "cli_catalog",
            reasoning_efforts: &["none", "minimal", "low", "medium", "high", "xhigh", "max"],
            permission_profiles: profiles(false),
            session_resume: true,
            configured_mcp: mcp_profile().is_some(),
            structured_output: false,
            text_streaming: "message",
            usage: true,
            cancellation: true,
        }
    }

    fn valid_session_id(&self, id: &str) -> bool {
        id.strip_prefix("ses_").is_some_and(|suffix| {
            !suffix.is_empty()
                && suffix.len() <= 124
                && suffix
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        })
    }

    fn validate_native_options(&self, options: &RunOptions) -> Result<(), &'static str> {
        if let Some(model) = &options.model {
            if let (Some((_, variant)), Some(effort)) =
                (model.split_once('#'), &options.reasoning_effort)
                && variant != effort
            {
                return Err("conflicting_model_variant");
            }
        } else if options.reasoning_effort.is_some() {
            return Err("model_required_for_reasoning_effort");
        }
        Ok(())
    }

    fn valid_model_id(&self, model: &str) -> bool {
        valid_model(model)
    }

    fn catalog_command(&self, executable: &Path) -> io::Result<Option<Command>> {
        let mut command = Command::new(executable);
        command.args(["models", "--standalone"]).env(
            "OPENCODE_CONFIG_CONTENT",
            inline_config(Permission::ReadOnly, None)?,
        );
        Ok(Some(command))
    }

    fn parse_catalog(&self, output: &[u8]) -> io::Result<Vec<ModelInfo>> {
        let output = std::str::from_utf8(output).map_err(io::Error::other)?;
        let mut models: Vec<_> = output
            .lines()
            .map(str::trim)
            .filter(|line| valid_model(line))
            .map(|id| ModelInfo {
                id: id.to_owned(),
                display_name: None,
                reasoning_efforts: vec![],
            })
            .collect();
        models.dedup_by(|a, b| a.id == b.id);
        Ok(models)
    }

    fn invocation(
        &self,
        executable: &Path,
        workspace: &Path,
        request: LaunchRequest<'_>,
    ) -> io::Result<Invocation> {
        let mcp = if request.options.configured_mcp {
            Some(
                mcp_profile()
                    .ok_or_else(|| io::Error::other("OpenCode MCP profile unavailable"))?,
            )
        } else {
            None
        };
        let mut command = Command::new(executable);
        command
            .current_dir(workspace)
            .args([
                "run",
                "--standalone",
                "--format",
                "json",
                "--archived",
                "--agent",
                "clis2api",
            ])
            .env(
                "OPENCODE_CONFIG_CONTENT",
                inline_config(request.permission, mcp.as_ref())?,
            );
        if let Some(model) = &request.options.model {
            let model = match &request.options.reasoning_effort {
                Some(effort) if !model.contains('#') => format!("{model}#{effort}"),
                _ => model.clone(),
            };
            command.arg("--model").arg(model);
        }
        if let Some(id) = &request.session.native_id {
            command.arg("--session").arg(id);
        }
        Ok(Invocation {
            command,
            stdin: Some(request.prompt.to_owned()),
            artifacts: vec![],
        })
    }

    fn parse_line(&self, line: &str) -> io::Result<Vec<AgentEvent>> {
        let event: Value = serde_json::from_str(line).map_err(io::Error::other)?;
        let part = &event["part"];
        Ok(match event["type"].as_str() {
            Some("step_start") => string_event(&event["sessionID"], AgentEvent::Session),
            Some("text") => string_event(&part["text"], AgentEvent::Message),
            Some("tool_use") => {
                let status = part["state"]["status"].as_str().map(str::to_owned);
                let event = ToolEvent {
                    tool_id: part["callID"]
                        .as_str()
                        .or_else(|| part["id"].as_str())
                        .map(str::to_owned),
                    tool: part["tool"].as_str().map(str::to_owned),
                    status,
                };
                if matches!(event.status.as_deref(), Some("pending" | "running")) {
                    vec![AgentEvent::ToolStarted(event)]
                } else {
                    vec![AgentEvent::ToolCompleted(event)]
                }
            }
            Some("step_finish") if !part["tokens"].is_null() => {
                let tokens = &part["tokens"];
                let prompt_tokens = tokens["input"].as_u64().map(|count| {
                    count
                        .saturating_add(tokens["cache"]["read"].as_u64().unwrap_or(0))
                        .saturating_add(tokens["cache"]["write"].as_u64().unwrap_or(0))
                });
                let completion_tokens = tokens["output"]
                    .as_u64()
                    .map(|count| count.saturating_add(tokens["reasoning"].as_u64().unwrap_or(0)));
                vec![AgentEvent::UsageDelta(Usage {
                    prompt_tokens,
                    completion_tokens,
                    provider_details: json!({"tokens": tokens, "cost":part["cost"], "reason": part["reason"]}),
                })]
            }
            Some("error") => vec![AgentEvent::Error(
                event["error"]["data"]["message"]
                    .as_str()
                    .or_else(|| event["error"]["message"].as_str())
                    .or_else(|| event["error"].as_str())
                    .unwrap_or("OpenCode run failed")
                    .to_owned(),
            )],
            _ => vec![],
        })
    }
}

fn supported_version(text: &str) -> bool {
    let Some(version) = text.split_whitespace().last() else {
        return false;
    };
    let version = version.trim_start_matches('v');
    let mut parts = version.split('.');
    let major = parts.next().and_then(|s| s.parse::<u32>().ok());
    let minor = parts.next().and_then(|s| s.parse::<u32>().ok());
    let patch = parts
        .next()
        .and_then(|s| s.split('-').next()?.parse::<u32>().ok());
    matches!((major, minor, patch), (Some(2), Some(minor), Some(patch)) if (minor, patch) >= (2, 3))
}

fn valid_model(model: &str) -> bool {
    let (base, variant) = model
        .split_once('#')
        .map_or((model, None), |(base, variant)| (base, Some(variant)));
    base.split_once('/')
        .is_some_and(|(provider, id)| !provider.is_empty() && !id.is_empty())
        && base
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-/:~".contains(&b))
        && variant.is_none_or(|variant| {
            !variant.is_empty()
                && variant
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        })
}

struct McpProfile {
    servers: Vec<String>,
    tools: Vec<String>,
}

fn configured_names(key: &str) -> Option<Vec<String>> {
    let raw = std::env::var(key).ok()?;
    let names: Vec<_> = raw.split(',').map(str::trim).collect();
    if names.iter().any(|name| {
        name.is_empty()
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
    }) {
        return None;
    }
    Some(names.into_iter().map(str::to_owned).collect())
}

fn mcp_profile() -> Option<McpProfile> {
    Some(McpProfile {
        servers: configured_names("CLIS2API_OPENCODE_MCP_SERVERS")?,
        tools: configured_names("CLIS2API_OPENCODE_MCP_ALLOWED_TOOLS")?,
    })
}

fn rule(action: &str, resource: &str, effect: &str) -> Value {
    json!({"action":action,"resource":resource,"effect":effect})
}

fn config(permission: Permission, mcp: Option<&McpProfile>) -> Value {
    let mut permissions = vec![rule("*", "*", "deny")];
    for action in ["read", "glob", "grep"] {
        permissions.push(rule(action, "*", "allow"));
    }
    if permission != Permission::ReadOnly {
        permissions.push(rule("edit", "*", "allow"));
    }
    if permission == Permission::TrustedTools {
        permissions.extend([
            rule("shell", "*", "allow"),
            rule("external_directory", "*", "allow"),
        ]);
    }
    // Disable external tools and plugins unless an explicit server/tool allowlist is provided.
    let mut policies = vec![
        rule("mcp.use", "*", "deny"),
        rule("skill.use", "*", "deny"),
        rule("plugin.use", "*", "deny"),
        rule("tool.use", "subagent:*", "deny"),
    ];
    if permission != Permission::TrustedTools {
        policies.extend([
            rule("tool.use", "shell:*", "deny"),
            rule("tool.use", "external_directory:*", "deny"),
        ]);
    }
    if permission == Permission::ReadOnly {
        policies.push(rule("tool.use", "edit:*", "deny"));
    }
    if let Some(profile) = mcp {
        for server in &profile.servers {
            policies.push(rule("mcp.use", server, "allow"));
        }
        for tool in &profile.tools {
            permissions.push(rule(tool, "*", "allow"));
        }
    }
    json!({"agents":{"clis2api":{"mode":"primary","permissions":permissions}}, "policies":policies})
}

fn inline_config(permission: Permission, mcp: Option<&McpProfile>) -> io::Result<String> {
    let generated = config(permission, mcp);
    let base = match std::env::var("OPENCODE_CONFIG_CONTENT") {
        Ok(raw) => serde_json::from_str(&raw).map_err(io::Error::other)?,
        Err(std::env::VarError::NotPresent) => json!({}),
        Err(error) => return Err(io::Error::other(error)),
    };
    Ok(merge_config(base, generated)?.to_string())
}

fn merge_config(mut base: Value, generated: Value) -> io::Result<Value> {
    let object = base
        .as_object_mut()
        .ok_or_else(|| io::Error::other("OpenCode inline config must be an object"))?;
    let agents = object
        .entry("agents")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| io::Error::other("OpenCode agents config must be an object"))?;
    agents.insert("clis2api".into(), generated["agents"]["clis2api"].clone());
    let policies = object
        .entry("policies")
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .ok_or_else(|| io::Error::other("OpenCode policies config must be an array"))?;
    policies.extend(
        generated["policies"]
            .as_array()
            .expect("generated policies")
            .iter()
            .cloned(),
    );
    Ok(base)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_version_session_and_model_variant() {
        assert!(supported_version("opencode v2.6.7"));
        assert!(!supported_version("1.1.49"));
        assert!(!supported_version("2.2.2"));
        assert!(OpenCode.valid_session_id("ses_d4d04465effeEKvvmZexe140or"));
        assert!(!OpenCode.valid_session_id("--last"));
        assert!(valid_model(
            "openrouter/~anthropic/claude-sonnet-latest#high"
        ));
        assert!(!valid_model("provider/"));
    }

    #[test]
    fn parses_native_session_text_usage_and_tool() {
        let events = OpenCode
            .parse_line(r#"{"type":"step_start","sessionID":"ses_abc"}"#)
            .unwrap();
        assert!(matches!(&events[..], [AgentEvent::Session(id)] if id == "ses_abc"));
        let events = OpenCode
            .parse_line(r#"{"type":"text","part":{"text":"OK"}}"#)
            .unwrap();
        assert!(matches!(&events[..], [AgentEvent::Message(text)] if text == "OK"));
        let events = OpenCode.parse_line(r#"{"type":"step_finish","part":{"tokens":{"input":4,"output":2,"reasoning":1,"cache":{"read":3,"write":2}},"cost":0}}"#).unwrap();
        assert!(
            matches!(&events[..], [AgentEvent::UsageDelta(usage)] if usage.prompt_tokens == Some(9) && usage.completion_tokens == Some(3))
        );
        let events = OpenCode.parse_line(r#"{"type":"tool_use","part":{"tool":"read","callID":"tool1","state":{"status":"completed"}}}"#).unwrap();
        assert!(
            matches!(&events[..], [AgentEvent::ToolCompleted(tool)] if tool.tool.as_deref() == Some("read"))
        );
    }

    #[test]
    fn read_only_config_hard_denies_writes_and_shell() {
        let config = config(Permission::ReadOnly, None);
        let policies = config["policies"].as_array().unwrap();
        for resource in ["edit:*", "shell:*", "external_directory:*"] {
            assert!(policies.contains(&rule("tool.use", resource, "deny")));
        }
        assert!(policies.contains(&rule("mcp.use", "*", "deny")));
    }

    #[test]
    fn preserves_existing_inline_config_and_appends_restrictions() {
        let original = json!({"model":"custom/model", "agents":{"other":{"mode":"primary"}}, "policies":[rule("tool.use", "shell:*", "allow")]});
        let merged = merge_config(original, config(Permission::ReadOnly, None)).unwrap();
        assert_eq!(merged["model"], "custom/model");
        assert_eq!(merged["agents"]["other"]["mode"], "primary");
        assert_eq!(
            merged["policies"].as_array().unwrap().last(),
            Some(&rule("tool.use", "edit:*", "deny"))
        );
    }
}
