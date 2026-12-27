use crate::{
    adapter::{
        AgentAdapter, AgentEvent, LaunchRequest, Permission, RunOptions, SessionMode, Usage,
    },
    process,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::{Semaphore, watch};
use uuid::Uuid;

pub struct Agent {
    pub adapter: Box<dyn AgentAdapter>,
    pub executable: Option<PathBuf>,
}

#[derive(Clone)]
pub struct Manager {
    pub agents: Arc<Vec<Agent>>,
    pub workspace: PathBuf,
    registry: Arc<Mutex<Registry>>,
    slots: Arc<Semaphore>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunRequest {
    pub agent: String,
    pub prompt: String,
    #[serde(default = "default_workspace")]
    pub workspace: String,
    #[serde(default = "default_permission")]
    pub permission: Permission,
    #[serde(default = "default_timeout")]
    pub timeout_seconds: u64,
    #[serde(default)]
    pub options: RunOptions,
    #[serde(default)]
    pub persist_session: bool,
    #[serde(default)]
    pub session_id: Option<Uuid>,
}

#[derive(Default)]
struct Registry {
    runs: HashMap<Uuid, Arc<Run>>,
    sessions: HashMap<Uuid, Session>,
}

impl Registry {
    fn oldest_finished_run(&self) -> Option<Uuid> {
        self.runs
            .iter()
            .filter_map(|(id, run)| Some((run.record.lock().unwrap().finished?, *id)))
            .min()
            .map(|(_, id)| id)
    }
}

struct Session {
    info: SessionInfo,
    native_id: Option<String>,
}

#[derive(Clone, Serialize)]
pub struct SessionInfo {
    pub id: Uuid,
    pub agent: String,
    pub permission: Permission,
    pub configured_mcp: bool,
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub busy: bool,
}

fn default_workspace() -> String {
    "default".into()
}
fn default_permission() -> Permission {
    Permission::ReadOnly
}
fn default_timeout() -> u64 {
    300
}

#[derive(Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Queued,
    Running,
    Completed,
    Failed,
    Cancelled,
    TimedOut,
}

impl Status {
    pub fn terminal(self) -> bool {
        matches!(
            self,
            Self::Completed | Self::Failed | Self::Cancelled | Self::TimedOut
        )
    }
}

#[derive(Clone, Serialize)]
pub struct Event {
    pub id: usize,
    pub kind: &'static str,
    pub data: Value,
}

#[derive(Clone, Serialize)]
pub struct Snapshot {
    pub id: Uuid,
    pub agent: String,
    pub permission: Permission,
    pub model: Option<String>,
    pub resolved_model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub configured_mcp: bool,
    pub status: Status,
    pub result: Option<String>,
    pub structured_output: Option<Value>,
    pub session_id: Option<Uuid>,
    pub usage: Option<Usage>,
    pub error: Option<String>,
    /// The CLI's own message, set only for usage and rate limits.
    pub error_message: Option<String>,
}

struct Record {
    snapshot: Snapshot,
    events: Vec<Event>,
    last_error: Option<String>,
    limit_message: Option<(&'static str, String)>,
    native_session_id: Option<String>,
    tools: HashMap<String, String>,
    deltas: String,
    finished: Option<Instant>,
}

pub struct Run {
    record: Mutex<Record>,
    pub changed: watch::Sender<usize>,
    cancel: watch::Sender<bool>,
}

impl Run {
    fn new(request: &RunRequest, session_id: Option<Uuid>) -> Self {
        let snapshot = Snapshot {
            id: Uuid::new_v4(),
            agent: request.agent.clone(),
            permission: request.permission,
            model: request.options.model.clone(),
            resolved_model: None,
            reasoning_effort: request.options.reasoning_effort.clone(),
            configured_mcp: request.options.configured_mcp,
            status: Status::Queued,
            result: None,
            structured_output: None,
            session_id,
            usage: None,
            error: None,
            error_message: None,
        };
        let (changed, _) = watch::channel(0);
        let (cancel, _) = watch::channel(false);
        Self {
            record: Mutex::new(Record {
                snapshot,
                events: vec![],
                last_error: None,
                limit_message: None,
                native_session_id: None,
                tools: HashMap::new(),
                deltas: String::new(),
                finished: None,
            }),
            changed,
            cancel,
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        self.record.lock().unwrap().snapshot.clone()
    }

    pub fn events_after(&self, offset: usize) -> (Vec<Event>, bool) {
        let record = self.record.lock().unwrap();
        (
            record.events.iter().skip(offset).cloned().collect(),
            record.snapshot.status.terminal(),
        )
    }

    fn publish(&self, record: &mut Record, kind: &'static str, data: Value) {
        let id = record.events.len() + 1;
        record.events.push(Event { id, kind, data });
        self.changed.send_replace(id);
    }

    fn status(&self, status: Status, error: Option<String>) {
        let mut record = self.record.lock().unwrap();
        record.snapshot.status = status;
        if status.terminal() {
            record.finished = Some(Instant::now());
        }
        record.snapshot.error_message = record
            .limit_message
            .clone()
            .filter(|(code, _)| error.as_deref() == Some(*code))
            .map(|(_, message)| message);
        record.snapshot.error = error;
        let kind = match status {
            Status::Queued => "run.queued",
            Status::Running => "run.started",
            Status::Completed => "run.completed",
            Status::Failed => "run.failed",
            Status::Cancelled => "run.cancelled",
            Status::TimedOut => "run.timed_out",
        };
        let data = json!(record.snapshot);
        self.publish(&mut record, kind, data);
    }

    fn on_event(&self, event: AgentEvent) {
        let mut record = self.record.lock().unwrap();
        let (kind, data) = match event {
            AgentEvent::Message(text) => {
                record.snapshot.result = Some(text.clone());
                ("message.completed", json!({"text": text}))
            }
            AgentEvent::Delta(text) => {
                record.deltas.push_str(&text);
                ("message.delta", json!({"text": text}))
            }
            AgentEvent::DeltasCompleted => {
                let text = std::mem::take(&mut record.deltas);
                record.snapshot.result = Some(text.clone());
                ("message.completed", json!({"text": text}))
            }
            AgentEvent::ToolStarted(tool) => {
                record.deltas.clear();
                if let (Some(id), Some(name)) = (&tool.tool_id, &tool.tool) {
                    record.tools.insert(id.clone(), name.clone());
                }
                ("tool.started", json!(tool))
            }
            AgentEvent::ToolCompleted(mut tool) => {
                if let Some(id) = &tool.tool_id {
                    let name = record.tools.remove(id);
                    if tool.tool.is_none() {
                        tool.tool = name;
                    }
                }
                ("tool.completed", json!(tool))
            }
            AgentEvent::Session(id) => {
                if record.native_session_id.as_deref() == Some(id.as_str()) {
                    return;
                }
                record.native_session_id = Some(id.clone());
                (
                    "session.started",
                    json!({"session_id": record.snapshot.session_id, "provider_session_id": id}),
                )
            }
            AgentEvent::Model(model) => {
                record.snapshot.resolved_model = Some(model.clone());
                ("model.selected", json!({"model": model}))
            }
            AgentEvent::StructuredOutput(value) => {
                record.snapshot.result = Some(value.to_string());
                record.snapshot.structured_output = Some(value.clone());
                ("message.structured", value)
            }
            AgentEvent::Usage(usage) => {
                record.snapshot.usage = Some(usage.clone());
                ("usage", json!(usage))
            }
            AgentEvent::UsageDelta(usage) => {
                let total = record.snapshot.usage.get_or_insert_with(|| Usage {
                    prompt_tokens: Some(0),
                    completion_tokens: Some(0),
                    provider_details: json!({"steps": []}),
                });
                total.prompt_tokens = total
                    .prompt_tokens
                    .zip(usage.prompt_tokens)
                    .map(|(a, b)| a.saturating_add(b));
                total.completion_tokens = total
                    .completion_tokens
                    .zip(usage.completion_tokens)
                    .map(|(a, b)| a.saturating_add(b));
                if let Some(steps) = total.provider_details["steps"].as_array_mut() {
                    steps.push(usage.provider_details);
                }
                ("usage", json!(total))
            }
            AgentEvent::Error(message) => {
                let code = process::classify_error(&message);
                record.last_error = Some(code.to_owned());
                // Other messages can hold paths or account details, so only their code is exposed.
                if matches!(code, "usage_limit_reached" | "rate_limited") {
                    let message: String = message.chars().take(500).collect();
                    record.limit_message = Some((code, message.clone()));
                    ("agent.error", json!({"code": code, "message": message}))
                } else {
                    ("agent.error", json!({"code": code}))
                }
            }
        };
        self.publish(&mut record, kind, data);
    }

    pub fn cancel(&self) {
        self.cancel.send_replace(true);
    }

    fn finish_result(&self, structured: bool) -> Result<(), String> {
        let mut record = self.record.lock().unwrap();
        if structured && record.snapshot.structured_output.is_none() {
            let value = record
                .snapshot
                .result
                .as_deref()
                .and_then(|text| serde_json::from_str::<Value>(text).ok())
                .ok_or_else(|| {
                    record
                        .last_error
                        .clone()
                        .unwrap_or_else(|| "missing_structured_output".into())
                })?;
            record.snapshot.structured_output = Some(value.clone());
            self.publish(&mut record, "message.structured", value);
        }
        if record.snapshot.result.is_none() {
            return Err(record
                .last_error
                .clone()
                .unwrap_or_else(|| "missing_result".into()));
        }
        Ok(())
    }

    pub async fn wait(&self) -> Snapshot {
        let mut changed = self.changed.subscribe();
        loop {
            let snapshot = self.snapshot();
            if snapshot.status.terminal() {
                return snapshot;
            }
            let _ = changed.changed().await;
        }
    }
}

impl Manager {
    pub fn new(workspace: PathBuf, adapters: Vec<Box<dyn AgentAdapter>>) -> Self {
        let agents = adapters
            .into_iter()
            .map(|adapter| {
                let executable = adapter.discover();
                Agent {
                    adapter,
                    executable,
                }
            })
            .collect();
        Self {
            agents: Arc::new(agents),
            workspace,
            registry: Arc::default(),
            slots: Arc::new(Semaphore::new(1)),
        }
    }

    pub fn get(&self, id: Uuid) -> Option<Arc<Run>> {
        self.registry.lock().unwrap().runs.get(&id).cloned()
    }

    pub fn sessions(&self) -> Vec<SessionInfo> {
        self.registry
            .lock()
            .unwrap()
            .sessions
            .values()
            .map(|session| session.info.clone())
            .collect()
    }

    pub fn remove_session(&self, id: Uuid) -> Result<(), &'static str> {
        let mut registry = self.registry.lock().unwrap();
        let session = registry.sessions.get(&id).ok_or("session_not_found")?;
        if session.info.busy {
            return Err("session_busy");
        }
        registry.sessions.remove(&id);
        Ok(())
    }

    pub fn start(&self, mut request: RunRequest) -> Result<Arc<Run>, &'static str> {
        if request.workspace != "default" {
            return Err("unknown_workspace");
        }
        if request.prompt.trim().is_empty() || request.prompt.len() > 1_000_000 {
            return Err("invalid_prompt");
        }
        if !(1..=3600).contains(&request.timeout_seconds) {
            return Err("invalid_timeout");
        }
        let index = self
            .agents
            .iter()
            .position(|agent| agent.adapter.id() == request.agent)
            .ok_or("unknown_agent")?;
        let agent = &self.agents[index];
        if agent.executable.is_none() {
            return Err("agent_unavailable");
        }
        let persist = request.persist_session || request.session_id.is_some();
        if request.session_id.is_none() {
            agent
                .adapter
                .validate(request.permission, &request.options, persist)?;
        }

        let mut registry = self.registry.lock().unwrap();
        let evict = if registry.runs.len() >= 128 {
            Some(registry.oldest_finished_run().ok_or("server_busy")?)
        } else {
            None
        };
        let (session_id, native_id) = if let Some(id) = request.session_id {
            let session = registry.sessions.get_mut(&id).ok_or("session_not_found")?;
            if session.info.busy {
                return Err("session_busy");
            }
            if session.info.agent != request.agent
                || session.info.permission != request.permission
                || session.info.configured_mcp != request.options.configured_mcp
            {
                return Err("session_profile_mismatch");
            }
            let native_id = session.native_id.clone().ok_or("session_unavailable")?;
            if request.options.model.is_none() {
                request.options.model = session.info.model.clone();
            }
            if request.options.reasoning_effort.is_none()
                && request.options.model == session.info.model
            {
                request.options.reasoning_effort = session.info.reasoning_effort.clone();
            }
            agent
                .adapter
                .validate(request.permission, &request.options, persist)?;
            session.info.busy = true;
            (Some(id), Some(native_id))
        } else if persist {
            if registry.sessions.len() >= 128 {
                return Err("session_limit");
            }
            let id = Uuid::new_v4();
            registry.sessions.insert(
                id,
                Session {
                    info: SessionInfo {
                        id,
                        agent: request.agent.clone(),
                        permission: request.permission,
                        configured_mcp: request.options.configured_mcp,
                        model: request.options.model.clone(),
                        reasoning_effort: request.options.reasoning_effort.clone(),
                        busy: true,
                    },
                    native_id: None,
                },
            );
            (Some(id), None)
        } else {
            (None, None)
        };
        let run = Arc::new(Run::new(&request, session_id));
        if let Some(id) = evict {
            registry.runs.remove(&id);
        }
        registry.runs.insert(run.snapshot().id, run.clone());
        drop(registry);
        run.status(Status::Queued, None);

        let manager = self.clone();
        let worker = run.clone();
        tokio::spawn(async move {
            let mut cancel = worker.cancel.subscribe();
            let work = async {
                let _slot = manager.slots.acquire().await.expect("semaphore open");
                worker.status(Status::Running, None);
                let agent = &manager.agents[index];
                let session = SessionMode {
                    persist,
                    native_id: native_id.clone(),
                };
                let execution = process::execute(
                    agent.adapter.as_ref(),
                    agent.executable.as_ref().unwrap(),
                    &manager.workspace,
                    LaunchRequest {
                        permission: request.permission,
                        prompt: &request.prompt,
                        options: &request.options,
                        session: &session,
                    },
                    |event| worker.on_event(event),
                );
                // Time spent waiting for the slot does not count towards the timeout.
                tokio::time::timeout(Duration::from_secs(request.timeout_seconds), execution).await
            };
            let (mut status, mut error) = tokio::select! {
                biased;
                _ = cancel.wait_for(|cancelled| *cancelled) => (Status::Cancelled, None),
                result = work => match result {
                    Err(_) => (Status::TimedOut, Some("timeout".into())),
                    Ok(Err(error)) => {
                        let recorded = worker.record.lock().unwrap().last_error.clone();
                        (Status::Failed, Some(recorded.unwrap_or_else(|| process::classify_error(&error.to_string()).to_owned())))
                    }
                    Ok(Ok(())) => match worker.finish_result(request.options.output_schema.is_some()) {
                        Ok(()) => (Status::Completed, None),
                        Err(error) => (Status::Failed, Some(error)),
                    },
                }
            };
            if let Some(id) = session_id {
                let reported = worker.record.lock().unwrap().native_session_id.clone();
                let invalid = reported
                    .as_ref()
                    .is_some_and(|id| !manager.agents[index].adapter.valid_session_id(id));
                let mut registry = manager.registry.lock().unwrap();
                if status == Status::Completed
                    && (invalid
                        || native_id.is_none() && reported.is_none()
                        || native_id.is_some() && reported.is_some() && native_id != reported)
                {
                    status = Status::Failed;
                    error = Some("session_id_unavailable".into());
                }
                if status == Status::Completed {
                    let session = registry.sessions.get_mut(&id).expect("reserved session");
                    session.native_id = reported.or(native_id);
                    session.info.busy = false;
                    session.info.model = request.options.model.clone();
                    session.info.reasoning_effort = request.options.reasoning_effort.clone();
                } else if native_id.is_none() {
                    registry.sessions.remove(&id);
                } else {
                    registry
                        .sessions
                        .get_mut(&id)
                        .expect("reserved session")
                        .info
                        .busy = false;
                }
            }
            worker.status(status, error);
        });
        Ok(run)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{adapter::ToolEvent, process::tests::ScriptAdapter};

    fn request(agent: &str, timeout_seconds: u64) -> RunRequest {
        serde_json::from_value(
            json!({"agent": agent, "prompt": "test", "timeout_seconds": timeout_seconds}),
        )
        .unwrap()
    }

    #[test]
    fn only_limit_errors_expose_the_cli_message() {
        for (text, code, message) in [
            (
                "Usage limit reached, resets at 3 PM",
                "usage_limit_reached",
                Some("Usage limit reached, resets at 3 PM"),
            ),
            ("cannot open /home/me/secret", "execution_failed", None),
        ] {
            let run = Run::new(&request("codex", 1), None);
            run.on_event(AgentEvent::Error(text.into()));
            let recorded = run.record.lock().unwrap().last_error.clone();
            run.status(Status::Failed, recorded);
            let snapshot = run.snapshot();
            assert_eq!(snapshot.error.as_deref(), Some(code));
            assert_eq!(snapshot.error_message.as_deref(), message);
            let events = json!(run.events_after(0).0).to_string();
            assert_eq!(events.contains(text), message.is_some());
        }
    }

    #[test]
    fn oldest_finished_run_is_evicted_first() {
        let mut registry = Registry::default();
        let mut add = || {
            let run = Arc::new(Run::new(&request("codex", 1), None));
            registry.runs.insert(run.snapshot().id, run.clone());
            run
        };
        let (active, late, early) = (add(), add(), add());
        active.status(Status::Running, None);
        early.status(Status::Failed, None);
        std::thread::sleep(Duration::from_millis(50));
        late.status(Status::Completed, None);
        assert_eq!(registry.oldest_finished_run(), Some(early.snapshot().id));
    }

    #[tokio::test]
    async fn waiting_in_the_queue_does_not_use_up_the_timeout() {
        let script = |id, windows, unix| -> Box<dyn AgentAdapter> {
            Box::new(ScriptAdapter { id, windows, unix })
        };
        let manager = Manager::new(
            std::env::temp_dir(),
            vec![
                script(
                    "slow",
                    "Start-Sleep 7; '\"done\"'",
                    "sleep 7; echo '\"done\"'",
                ),
                script("fast", "'\"done\"'", "echo '\"done\"'"),
            ],
        );
        let slow = manager.start(request("slow", 30)).unwrap();
        let fast = manager.start(request("fast", 6)).unwrap();
        assert!(slow.wait().await.status == Status::Completed);
        assert!(fast.wait().await.status == Status::Completed);
    }

    #[test]
    fn streamed_text_after_the_last_tool_becomes_the_result() {
        let request: RunRequest =
            serde_json::from_value(json!({"agent": "gemini", "prompt": "test"})).unwrap();
        let run = Run::new(&request, None);
        run.on_event(AgentEvent::Delta("Reading".into()));
        run.on_event(AgentEvent::ToolStarted(ToolEvent {
            tool_id: None,
            tool: None,
            status: None,
        }));
        run.on_event(AgentEvent::Delta("final ".into()));
        run.on_event(AgentEvent::Delta("answer".into()));
        run.on_event(AgentEvent::DeltasCompleted);
        assert_eq!(run.snapshot().result.as_deref(), Some("final answer"));
    }

    #[test]
    fn incremental_usage_and_repeated_native_session_events() {
        let request = RunRequest {
            agent: "opencode".into(),
            prompt: "test".into(),
            workspace: default_workspace(),
            permission: Permission::ReadOnly,
            timeout_seconds: default_timeout(),
            options: RunOptions::default(),
            persist_session: true,
            session_id: None,
        };
        let run = Run::new(&request, Some(Uuid::new_v4()));
        run.on_event(AgentEvent::Session("ses_abc".into()));
        run.on_event(AgentEvent::Session("ses_abc".into()));
        for count in [2, 3] {
            run.on_event(AgentEvent::UsageDelta(Usage {
                prompt_tokens: Some(count),
                completion_tokens: Some(1),
                provider_details: json!({"count":count}),
            }));
        }
        let usage = run.snapshot().usage.unwrap();
        assert_eq!(usage.prompt_tokens, Some(5));
        assert_eq!(usage.completion_tokens, Some(2));
        assert_eq!(usage.provider_details["steps"].as_array().unwrap().len(), 2);
        assert_eq!(
            run.events_after(0)
                .0
                .iter()
                .filter(|event| event.kind == "session.started")
                .count(),
            1
        );
    }
}
