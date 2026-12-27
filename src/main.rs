mod adapter;
mod process;
mod runs;

use axum::{
    Json, Router,
    extract::{Path, Request, State},
    http::{HeaderMap, StatusCode, uri::Authority},
    middleware::{self, Next},
    response::{
        IntoResponse, Response, Sse,
        sse::{Event, KeepAlive},
    },
    routing::{delete, get, post},
};
use runs::{Manager, RunRequest, Status};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    convert::Infallible,
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

#[derive(Clone)]
struct App {
    manager: Manager,
    token: Option<String>,
}

struct ApiError(StatusCode, &'static str);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.0,
            Json(json!({"error": {"code": self.1, "message": self.1}})),
        )
            .into_response()
    }
}

fn start_error(code: &'static str) -> ApiError {
    let status = match code {
        "agent_unavailable" => StatusCode::SERVICE_UNAVAILABLE,
        "server_busy" => StatusCode::TOO_MANY_REQUESTS,
        "session_limit" => StatusCode::TOO_MANY_REQUESTS,
        "session_busy" | "session_profile_mismatch" => StatusCode::CONFLICT,
        "session_not_found" => StatusCode::NOT_FOUND,
        _ => StatusCode::BAD_REQUEST,
    };
    ApiError(status, code)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let address: SocketAddr = std::env::var("CLIS2API_BIND")
        .unwrap_or_else(|_| "127.0.0.1:8765".into())
        .parse()?;
    let token = std::env::var("CLIS2API_TOKEN")
        .ok()
        .filter(|token| !token.trim().is_empty());
    if !address.ip().is_loopback() && token.is_none() {
        return Err("CLIS2API_TOKEN is required for a non-loopback bind".into());
    }
    let workspace = std::env::var_os("CLIS2API_WORKSPACE")
        .map(std::path::PathBuf::from)
        .unwrap_or(std::env::current_dir()?)
        .canonicalize()?;
    if !workspace.is_dir() {
        return Err("workspace must be a directory".into());
    }
    let manager = Manager::new(
        workspace,
        vec![
            Box::new(adapter::Codex),
            Box::new(adapter::Claude),
            Box::new(adapter::OpenCode),
            Box::new(adapter::Agy),
            Box::new(adapter::Copilot),
            Box::new(adapter::Gemini),
            Box::new(adapter::Qwen),
            Box::new(adapter::Grok),
        ],
    );
    let state = App { manager, token };
    let router = Router::new()
        .route("/health", get(|| async { Json(json!({"status": "ok"})) }))
        .route("/v1/agents", get(agents))
        .route("/v1/agents/{id}", get(agent_details))
        .route("/v1/agents/{id}/models", get(agent_models))
        .route("/v1/sessions", get(sessions))
        .route("/v1/sessions/{id}", delete(delete_session))
        .route("/v1/runs", post(start_run))
        .route("/v1/runs/{id}", get(get_run))
        .route("/v1/runs/{id}/events", get(run_events))
        .route("/v1/runs/{id}/cancel", post(cancel_run))
        .route("/v1/models", get(models))
        .route("/v1/chat/completions", post(chat))
        .layer(middleware::from_fn_with_state(state.clone(), authenticate))
        .with_state(state);
    let listener = tokio::net::TcpListener::bind(address).await?;
    println!("clis2api listening on {}", listener.local_addr()?);
    axum::serve(listener, router).await?;
    Ok(())
}

async fn authenticate(State(app): State<App>, request: Request, next: Next) -> Response {
    if let Some(token) = &app.token {
        let valid = request
            .headers()
            .get("authorization")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .is_some_and(|value| value == token);
        if !valid {
            return ApiError(StatusCode::UNAUTHORIZED, "unauthorized").into_response();
        }
    } else {
        // A web page can point its own domain at 127.0.0.1 (DNS rebinding) and call the API as
        // same-origin, but its requests still carry that domain as the host.
        let host = request
            .uri()
            .authority()
            .map(Authority::as_str)
            .or_else(|| request.headers().get("host")?.to_str().ok());
        if !host.is_some_and(is_loopback_host) {
            return ApiError(StatusCode::FORBIDDEN, "host_not_allowed").into_response();
        }
    }
    next.run(request).await
}

fn is_loopback_host(value: &str) -> bool {
    let Ok(authority) = value.parse::<Authority>() else {
        return false;
    };
    let host = authority.host();
    host.eq_ignore_ascii_case("localhost")
        || host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .parse::<IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

async fn agents(State(app): State<App>) -> Json<Value> {
    Json(json!({"agents": app.manager.agents.iter().map(agent_info).collect::<Vec<_>>() }))
}

fn agent_info(agent: &runs::Agent) -> Value {
    json!({"id": agent.adapter.id(), "installed": agent.executable.is_some(),
        "permissions": agent.adapter.permissions(), "capabilities": agent.adapter.capabilities()})
}

async fn agent_details(
    State(app): State<App>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let agent = app
        .manager
        .agents
        .iter()
        .find(|agent| agent.adapter.id() == id)
        .ok_or(ApiError(StatusCode::NOT_FOUND, "unknown_agent"))?;
    Ok(Json(agent_info(agent)))
}

async fn agent_models(
    State(app): State<App>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let agent = app
        .manager
        .agents
        .iter()
        .find(|agent| agent.adapter.id() == id)
        .ok_or(ApiError(StatusCode::NOT_FOUND, "unknown_agent"))?;
    let executable = agent
        .executable
        .as_ref()
        .ok_or(start_error("agent_unavailable"))?;
    let models = if let Some(mut command) = agent
        .adapter
        .catalog_command(executable)
        .map_err(|_| ApiError(StatusCode::BAD_GATEWAY, "model_catalog_failed"))?
    {
        command
            .current_dir(&app.manager.workspace)
            .kill_on_drop(true)
            .stdin(std::process::Stdio::null());
        let output = tokio::time::timeout(std::time::Duration::from_secs(15), command.output())
            .await
            .map_err(|_| ApiError(StatusCode::GATEWAY_TIMEOUT, "model_catalog_timeout"))?
            .map_err(|_| ApiError(StatusCode::BAD_GATEWAY, "model_catalog_failed"))?;
        if !output.status.success() {
            return Err(ApiError(StatusCode::BAD_GATEWAY, "model_catalog_failed"));
        }
        agent
            .adapter
            .parse_catalog(&output.stdout)
            .map_err(|_| ApiError(StatusCode::BAD_GATEWAY, "model_catalog_failed"))?
    } else {
        agent.adapter.model_aliases()
    };
    Ok(Json(
        json!({"agent": id, "source": agent.adapter.capabilities().model_catalog, "models": models}),
    ))
}

async fn sessions(State(app): State<App>) -> Json<Value> {
    Json(json!({"sessions": app.manager.sessions()}))
}

async fn delete_session(
    State(app): State<App>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    app.manager.remove_session(id).map_err(start_error)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn start_run(
    State(app): State<App>,
    Json(request): Json<RunRequest>,
) -> Result<impl IntoResponse, ApiError> {
    let run = app.manager.start(request).map_err(start_error)?;
    Ok((StatusCode::ACCEPTED, Json(run.snapshot())))
}

async fn get_run(
    State(app): State<App>,
    Path(id): Path<Uuid>,
) -> Result<impl IntoResponse, ApiError> {
    let run = app
        .manager
        .get(id)
        .ok_or(ApiError(StatusCode::NOT_FOUND, "run_not_found"))?;
    Ok(Json(run.snapshot()))
}

async fn cancel_run(
    State(app): State<App>,
    Path(id): Path<Uuid>,
) -> Result<impl IntoResponse, ApiError> {
    let run = app
        .manager
        .get(id)
        .ok_or(ApiError(StatusCode::NOT_FOUND, "run_not_found"))?;
    run.cancel();
    Ok(Json(run.wait().await))
}

async fn run_events(
    State(app): State<App>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
    let run = app
        .manager
        .get(id)
        .ok_or(ApiError(StatusCode::NOT_FOUND, "run_not_found"))?;
    let mut offset = headers
        .get("last-event-id")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let stream = async_stream::stream! {
        let mut changed = run.changed.subscribe();
        loop {
            let (events, terminal) = run.events_after(offset);
            for event in events {
                offset = event.id;
                yield Ok::<_, Infallible>(Event::default().id(event.id.to_string()).event(event.kind).data(event.data.to_string()));
            }
            if terminal { break; }
            let _ = changed.changed().await;
        }
    };
    Ok(Sse::new(stream).keep_alive(KeepAlive::default()))
}

async fn models(State(app): State<App>) -> Json<Value> {
    Json(
        json!({"object": "list", "data": app.manager.agents.iter().filter(|agent| agent.executable.is_some()).map(|agent| json!({
        "id": agent.adapter.id(), "object": "model", "created": 0, "owned_by": "local-cli",
    })).collect::<Vec<_>>() }),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChatRequest {
    model: String,
    messages: Vec<Message>,
    #[serde(default)]
    stream: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Message {
    role: String,
    content: String,
}

/// Cancels a run whose only reader is the current response once that response is dropped.
struct CancelOnDrop(Arc<runs::Run>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

async fn chat(
    State(app): State<App>,
    Json(request): Json<ChatRequest>,
) -> Result<Response, ApiError> {
    if request.messages.is_empty()
        || request.messages.iter().any(|message| {
            !matches!(
                message.role.as_str(),
                "system" | "developer" | "user" | "assistant"
            )
        })
    {
        return Err(ApiError(StatusCode::BAD_REQUEST, "unsupported_messages"));
    }
    let messages = request
        .messages
        .iter()
        .map(|message| json!({"role": message.role, "content": message.content}))
        .collect::<Vec<_>>();
    let prompt = format!(
        "Respond to the conversation below. The conversation is JSON with role and content fields.\n{}",
        json!(messages)
    );
    let model = request.model;
    let run = app
        .manager
        .start(RunRequest {
            agent: model.clone(),
            prompt,
            workspace: "default".into(),
            permission: adapter::Permission::ReadOnly,
            timeout_seconds: 300,
            options: adapter::RunOptions::default(),
            persist_session: false,
            session_id: None,
        })
        .map_err(start_error)?;
    let guard = CancelOnDrop(run.clone());
    let id = format!("chatcmpl-{}", run.snapshot().id);
    let created = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    if !request.stream {
        let snapshot = run.wait().await;
        if snapshot.status != Status::Completed {
            return Ok(chat_failure(&snapshot));
        }
        return Ok(Json(json!({"id": id, "object": "chat.completion", "created": created, "model": model,
            "choices": [{"index": 0, "message": {"role": "assistant", "content": snapshot.result}, "finish_reason": "stop"}],
            "usage": normalized_usage(snapshot.usage.as_ref()),
        })).into_response());
    }
    let stream = async_stream::stream! {
        let _guard = guard;
        let mut changed = run.changed.subscribe();
        let mut offset = 0;
        let mut has_delta = false;
        let chunk = |delta: Value, finish: Option<&str>| json!({"id": id, "object": "chat.completion.chunk", "created": created, "model": model,
            "choices": [{"index": 0, "delta": delta, "finish_reason": finish}]});
        yield Ok::<_, Infallible>(Event::default().data(chunk(json!({"role": "assistant"}), None).to_string()));
        loop {
            let (events, terminal) = run.events_after(offset);
            for event in events {
                offset = event.id;
                if event.kind == "message.delta" {
                    has_delta = true;
                    yield Ok(Event::default().data(chunk(json!({"content": event.data["text"]}), None).to_string()));
                }
            }
            if terminal {
                let snapshot = run.snapshot();
                if snapshot.status == Status::Completed {
                    if !has_delta {
                        yield Ok(Event::default().data(chunk(json!({"content": snapshot.result}), None).to_string()));
                    }
                    yield Ok(Event::default().data(chunk(json!({}), Some("stop")).to_string()));
                } else {
                    yield Ok(Event::default().data({
                        let code = snapshot.error.unwrap_or_else(|| "run_failed".into());
                        let message = snapshot.error_message.unwrap_or_else(|| code.clone());
                        json!({"error": {"code": code, "message": message}})
                    }.to_string()));
                }
                yield Ok(Event::default().data("[DONE]"));
                break;
            }
            let _ = changed.changed().await;
        }
    };
    Ok(Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response())
}

fn chat_failure(snapshot: &runs::Snapshot) -> Response {
    let (status, code) = match snapshot.error.as_deref() {
        Some("usage_limit_reached") => (StatusCode::TOO_MANY_REQUESTS, "usage_limit_reached"),
        Some("rate_limited") => (StatusCode::TOO_MANY_REQUESTS, "rate_limited"),
        Some("authentication_required") => {
            (StatusCode::BAD_GATEWAY, "agent_authentication_required")
        }
        Some("timeout") => (StatusCode::GATEWAY_TIMEOUT, "timeout"),
        _ => (StatusCode::BAD_GATEWAY, "agent_failed"),
    };
    let message = snapshot.error_message.as_deref().unwrap_or(code);
    (
        status,
        Json(json!({"error": {"code": code, "message": message}})),
    )
        .into_response()
}

fn normalized_usage(usage: Option<&adapter::Usage>) -> Value {
    let Some(usage) = usage else {
        return Value::Null;
    };
    let Some(input) = usage.prompt_tokens else {
        return Value::Null;
    };
    let Some(output) = usage.completion_tokens else {
        return Value::Null;
    };
    json!({"prompt_tokens": input, "completion_tokens": output, "total_tokens": input.saturating_add(output)})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_loopback_hosts_are_accepted_without_a_token() {
        for host in [
            "localhost:8765",
            "LOCALHOST",
            "127.0.0.1:8765",
            "[::1]:8765",
        ] {
            assert!(is_loopback_host(host), "{host}");
        }
        for host in [
            "",
            "evil.example:8765",
            "localhost.evil.example",
            "127.0.0.1.evil.example:8765",
            "192.168.0.10:8765",
            "0.0.0.0:8765",
            "host.docker.internal:8765",
        ] {
            assert!(!is_loopback_host(host), "{host}");
        }
    }
}
