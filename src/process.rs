use crate::adapter::{AgentAdapter, AgentEvent, Invocation, LaunchRequest};
use std::{io, path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, Command},
};

/// How long to wait for remaining output after the CLI itself has exited.
const PIPE_GRACE: Duration = Duration::from_secs(2);

pub async fn execute(
    adapter: &dyn AgentAdapter,
    executable: &Path,
    workspace: &Path,
    request: LaunchRequest<'_>,
    mut on_event: impl FnMut(AgentEvent),
) -> io::Result<()> {
    let Invocation {
        mut command,
        stdin: input,
        artifacts: _artifacts,
    } = adapter.invocation(executable, workspace, request)?;
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    ProcessTree::configure(&mut command);
    let mut child = command.spawn()?;
    let _tree = ProcessTree::attach(&child)?;
    let mut stdin = child.stdin.take().expect("piped stdin");
    let stdout = child.stdout.take().expect("piped stdout");
    let mut stderr = child.stderr.take().expect("piped stderr");

    let write_prompt = async move {
        let write = async {
            if let Some(input) = input {
                stdin.write_all(input.as_bytes()).await?;
            }
            stdin.shutdown().await
        };
        match write.await {
            // The CLI exited or stopped reading. Its exit status and stderr tell the reason.
            Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(()),
            result => result,
        }
    };
    let read_events = async {
        let mut reader = BufReader::new(stdout);
        let mut line = Vec::new();
        while reader.read_until(b'\n', &mut line).await? != 0 {
            // CLIs can mix plain text, such as update notices, into their JSON output.
            if let Ok(events) = adapter.parse_line(String::from_utf8_lossy(&line).trim()) {
                for event in events {
                    on_event(event);
                }
            }
            line.clear();
        }
        Ok::<_, io::Error>(())
    };
    let mut stderr_tail = Vec::new();
    let read_stderr = async {
        let mut buffer = [0; 4096];
        loop {
            let count = stderr.read(&mut buffer).await?;
            if count == 0 {
                break;
            }
            stderr_tail.extend_from_slice(&buffer[..count]);
            if stderr_tail.len() > 8192 {
                stderr_tail.drain(..stderr_tail.len() - 8192);
            }
        }
        Ok::<_, io::Error>(())
    };
    let status = {
        let pipes = async { tokio::try_join!(write_prompt, read_events, read_stderr) };
        tokio::pin!(pipes);
        tokio::select! {
            result = &mut pipes => {
                result?;
                child.wait().await?
            }
            status = child.wait() => {
                let status = status?;
                // A background process can keep the pipes open after the CLI exits.
                if let Ok(result) = tokio::time::timeout(PIPE_GRACE, &mut pipes).await {
                    result?;
                }
                status
            }
        }
    };
    if !status.success() {
        // Keep diagnostics for classification without returning arbitrary stderr to clients.
        let diagnostic = String::from_utf8_lossy(&stderr_tail);
        let kind = classify_error(&diagnostic);
        return Err(io::Error::other(format!(
            "{kind}: CLI exited with {status}"
        )));
    }
    Ok(())
}

pub fn classify_error(message: &str) -> &'static str {
    let message = message.to_ascii_lowercase();
    if [
        "usage limit",
        "usage_limit_reached",
        "hit your limit",
        "session limit",
        "weekly limit",
        "daily quota",
        "quota will reset",
        "insufficient_quota",
        "credit balance",
    ]
    .iter()
    .any(|s| message.contains(s))
    {
        "usage_limit_reached"
    } else if [
        "rate limit",
        "rate_limited",
        "quota",
        "too many requests",
        "429",
    ]
    .iter()
    .any(|s| message.contains(s))
    {
        "rate_limited"
    } else if [
        "not logged in",
        "authentication",
        "authentication_required",
        "unauthorized",
        "401",
        "login required",
    ]
    .iter()
    .any(|s| message.contains(s))
    {
        "authentication_required"
    } else {
        "execution_failed"
    }
}

#[cfg(unix)]
struct ProcessTree(u32);

#[cfg(unix)]
impl ProcessTree {
    fn configure(command: &mut Command) {
        command.process_group(0);
    }
    fn attach(child: &Child) -> io::Result<Self> {
        child
            .id()
            .map(Self)
            .ok_or_else(|| io::Error::other("missing child pid"))
    }
}

#[cfg(unix)]
impl Drop for ProcessTree {
    fn drop(&mut self) {
        // A negative PID addresses the dedicated process group.
        unsafe {
            libc::kill(-(self.0 as i32), libc::SIGKILL);
        }
    }
}

#[cfg(windows)]
struct ProcessTree(usize);

#[cfg(windows)]
impl ProcessTree {
    fn configure(command: &mut Command) {
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }

    fn attach(child: &Child) -> io::Result<Self> {
        use windows_sys::Win32::System::JobObjects::*;
        let process = child
            .raw_handle()
            .ok_or_else(|| io::Error::other("missing process handle"))?;
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return Err(io::Error::last_os_error());
            }
            let guard = Self(job as usize);
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as _,
                std::mem::size_of_val(&info) as u32,
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            if AssignProcessToJobObject(job, process) == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(guard)
        }
    }
}

#[cfg(windows)]
impl Drop for ProcessTree {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.0 as _);
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::adapter::{Capabilities, Codex, Permission, RunOptions, SessionMode};
    use serde_json::Value;

    /// Runs a shell script as the CLI and treats every JSON string it prints as a message.
    pub struct ScriptAdapter {
        pub id: &'static str,
        pub windows: &'static str,
        pub unix: &'static str,
    }

    impl AgentAdapter for ScriptAdapter {
        fn id(&self) -> &'static str {
            self.id
        }
        fn executable(&self) -> &'static str {
            if cfg!(windows) {
                "powershell.exe"
            } else {
                "/bin/sh"
            }
        }
        fn permissions(&self) -> &'static [Permission] {
            &[Permission::ReadOnly]
        }
        fn capabilities(&self) -> Capabilities {
            Codex.capabilities()
        }
        fn invocation(
            &self,
            executable: &Path,
            workspace: &Path,
            request: LaunchRequest<'_>,
        ) -> io::Result<Invocation> {
            let mut command = Command::new(executable);
            command.current_dir(workspace);
            if cfg!(windows) {
                command.args(["-NoProfile", "-NonInteractive", "-Command", self.windows]);
            } else {
                command.args(["-c", self.unix]);
            }
            Ok(Invocation {
                command,
                stdin: Some(request.prompt.to_owned()),
                artifacts: vec![],
            })
        }
        fn parse_line(&self, line: &str) -> io::Result<Vec<AgentEvent>> {
            let event: Value = serde_json::from_str(line).map_err(io::Error::other)?;
            Ok(event
                .as_str()
                .map(|text| AgentEvent::Message(text.to_owned()))
                .into_iter()
                .collect())
        }
    }

    async fn run(
        windows: &'static str,
        unix: &'static str,
        prompt: &str,
    ) -> (io::Result<()>, Vec<String>) {
        let adapter = ScriptAdapter {
            id: "script",
            windows,
            unix,
        };
        let executable = adapter.discover().expect("test shell installed");
        let mut messages = Vec::new();
        let result = tokio::time::timeout(
            Duration::from_secs(20),
            execute(
                &adapter,
                &executable,
                &std::env::temp_dir(),
                LaunchRequest {
                    permission: Permission::ReadOnly,
                    prompt,
                    options: &RunOptions::default(),
                    session: &SessionMode {
                        persist: false,
                        native_id: None,
                    },
                },
                |event| {
                    if let AgentEvent::Message(text) = event {
                        messages.push(text);
                    }
                },
            ),
        )
        .await
        .expect("subprocess timed out");
        (result, messages)
    }

    #[test]
    fn exhausted_usage_is_distinct_from_rate_limits() {
        for message in [
            "You\u{2019}ve hit your usage limit. Try again at 3:55 PM.",
            "You've hit your limit",
            "usage_limit_reached: CLI exited with 1",
        ] {
            assert_eq!(classify_error(message), "usage_limit_reached", "{message}");
        }
        for message in ["Rate limit exceeded", "HTTP 429", "Quota exceeded"] {
            assert_eq!(classify_error(message), "rate_limited", "{message}");
        }
    }

    #[tokio::test]
    async fn subprocess_reads_prompt_and_emits_event() {
        let (result, messages) = run(
            "[Console]::Out.WriteLine(([Console]::In.ReadToEnd() | ConvertTo-Json -Compress))",
            "printf '\"%s\"\\n' \"$(cat)\"",
            "hello",
        )
        .await;
        result.expect("subprocess failed");
        assert_eq!(messages, ["hello"]);
    }

    #[tokio::test]
    async fn plain_text_output_is_skipped() {
        let (result, messages) = run(
            "'Update available: 2.0'; ''; '\"hello\"'",
            "echo 'Update available: 2.0'; echo; echo '\"hello\"'",
            "x",
        )
        .await;
        result.expect("subprocess failed");
        assert_eq!(messages, ["hello"]);
    }

    #[tokio::test]
    async fn early_exit_keeps_the_cause_with_a_large_prompt() {
        let (result, _) = run(
            "[Console]::Error.WriteLine('not logged in'); exit 1",
            "echo 'not logged in' >&2; exit 1",
            &"x".repeat(900_000),
        )
        .await;
        let error = result.unwrap_err().to_string();
        assert!(error.starts_with("authentication_required"), "{error}");
    }

    #[tokio::test]
    async fn background_process_does_not_delay_completion() {
        let (result, messages) = run(
            "Start-Process -NoNewWindow ping '-n 60 127.0.0.1'; '\"hello\"'",
            "sleep 60 & echo '\"hello\"'",
            "x",
        )
        .await;
        result.expect("subprocess failed");
        assert_eq!(messages, ["hello"]);
    }
}
