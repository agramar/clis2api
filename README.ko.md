# clis2api

[![CI](https://github.com/agramar/clis2api/actions/workflows/ci.yml/badge.svg)](https://github.com/agramar/clis2api/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

[English](README.md) | **한국어** | [简体中文](README.zh-CN.md) | [日本語](README.ja.md)

[문서 사이트](https://agramar.github.io/clis2api/ko/)

로컬에 설치된 LLM 에이전트 CLI를 웹 API로 제공합니다. Windows, macOS, Linux에서 동작합니다. 서버는 현재 사용자 계정으로 실행되며 CLI에 이미 설정된 인증을 그대로 사용합니다.

지원 에이전트:

| 에이전트 | ID | CLI |
| --- | --- | --- |
| OpenAI Codex | `codex` | `codex` |
| Claude Code | `claude` | `claude` |
| OpenCode | `opencode` | `opencode`(V2.2.3 이상) |
| Google Antigravity | `agy` | `agy` |
| GitHub Copilot | `copilot` | `copilot` |
| Google Gemini CLI | `gemini` | `gemini` |
| Qwen Code | `qwen` | `qwen` |
| xAI Grok Build | `grok` | `grok` |

> [!WARNING]
> 이 API를 호출할 수 있는 사람은 누구나 여러분의 사용자 계정으로 에이전트를 실행할 수 있습니다. `CLIS2API_TOKEN`을 설정하고, 원격 접속이 필요하지 않다면 루프백 주소에서만 실행하세요. 사용하기 전에 [보안 정책](SECURITY.md)을 읽어 주세요.

## 빠른 시작

안정 버전 Rust 툴체인과 플랫폼의 네이티브 링커를 설치합니다. 지원하는 에이전트 CLI를 하나 이상 따로 설치하고 로그인한 뒤 실행합니다.

```sh
git clone https://github.com/agramar/clis2api.git
cd clis2api
export CLIS2API_TOKEN="choose-a-long-random-value"
cargo run --release
```

PowerShell에서는 `$env:CLIS2API_TOKEN = "choose-a-long-random-value"`로 토큰을 설정합니다.

API의 기본 주소는 `http://127.0.0.1:8765`입니다. 같은 환경 변수를 설정한 다른 터미널에서 발견된 에이전트를 확인하고 메시지를 보내 보세요.

```sh
curl http://127.0.0.1:8765/v1/agents \
  -H "Authorization: Bearer $CLIS2API_TOKEN"

curl http://127.0.0.1:8765/v1/chat/completions \
  -H "Authorization: Bearer $CLIS2API_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"model": "claude", "messages": [{"role": "user", "content": "Hello"}]}'
```

`model`에는 위 표의 에이전트 ID를 넣습니다.

## 설정

| 환경 변수 | 기본값 |
| --- | --- |
| `CLIS2API_BIND` | `127.0.0.1:8765` |
| `CLIS2API_TOKEN` | 미설정. 루프백이 아닌 주소에 바인딩할 때 필수이며, 항상 설정하는 것을 권장 |
| `CLIS2API_WORKSPACE` | 서버의 현재 작업 디렉터리 |
| `CLIS2API_<ID>_BIN` | 에이전트 CLI의 경로(예: `CLIS2API_CODEX_BIN`). 기본적으로 PATH에서 CLI를 검색 |
| `CLIS2API_ALLOW_TRUSTED_TOOLS` | 미설정. `true`이면 제한 없는 명령 실행 프로필을 활성화 |
| `CLIS2API_CODEX_CONFIGURED_MCP` | 미설정. `true`이면 요청별로 로컬 Codex 설정을 사용할 수 있도록 허용 |
| `CLIS2API_CLAUDE_MCP_CONFIG` | 선택 사항. 관리자가 지정한 MCP JSON 설정 파일 |
| `CLIS2API_CLAUDE_MCP_ALLOWED_TOOLS` | 선택 사항. 허용할 MCP 도구 또는 서버 이름(쉼표로 구분) |
| `CLIS2API_OPENCODE_MCP_SERVERS` | 선택 사항. 허용할 OpenCode MCP 서버 이름(쉼표로 구분) |
| `CLIS2API_OPENCODE_MCP_ALLOWED_TOOLS` | 선택 사항. 허용할 OpenCode MCP 도구 이름(쉼표로 구분) |

신뢰할 수 있는 작업 공간과 사용자 설정을 사용하세요. read-only와 workspace-write는 CLI마다 다르게 적용되는 권한 프로필이며, 작업 공간은 프로세스가 시작되는 디렉터리일 뿐입니다. 파일 시스템을 확실히 격리하려면 운영체제 수준의 샌드박스가 필요합니다. 다른 컴퓨터에서 접속할 때는 인증을 적용한 TLS 리버스 프록시를 사용하세요. 토큰이 없으면 서버는 `Host`가 `localhost`이거나 루프백 주소인 요청만 받고, 나머지에는 `403 host_not_allowed`로 응답합니다. Docker Desktop 클라이언트에서 접속하려면 접근 가능한 바인딩 주소와 방화벽 규칙을 설정한 뒤 `http://host.docker.internal:8765/v1`을 사용합니다.

## API

| 메서드 | 경로 | 설명 |
| --- | --- | --- |
| GET | `/health` | 서버 상태 |
| GET | `/v1/agents` | 발견된 CLI와 지원 기능 |
| GET | `/v1/agents/{id}` | 개별 에이전트의 지원 기능 |
| GET | `/v1/agents/{id}/models` | CLI의 모델 목록 또는 문서화된 모델 별칭 |
| POST | `/v1/runs` | 실행 시작 |
| GET | `/v1/runs/{id}` | 실행 상태, 결과, 사용량 |
| GET | `/v1/runs/{id}/events` | SSE 이벤트 재생 및 실시간 수신 |
| POST | `/v1/runs/{id}/cancel` | 실행을 취소하고 종료 상태가 될 때까지 대기 |
| GET | `/v1/sessions` | API가 관리하는 세션 목록 |
| DELETE | `/v1/sessions/{id}` | API가 관리하는 유휴 세션 해제 |
| GET | `/v1/models` | 사용 가능한 CLI 별칭 |
| POST | `/v1/chat/completions` | 텍스트 전용 OpenAI 호환 채팅 |

실행 요청 예시:

```json
{
  "agent": "codex",
  "workspace": "default",
  "prompt": "Summarize this project's structure.",
  "permission": "read-only",
  "timeout_seconds": 300,
  "persist_session": true,
  "options": {
    "reasoning_effort": "low"
  }
}
```

에이전트가 해당 기능을 지원한다고 표시하면 같은 옵션을 여러 에이전트에 사용할 수 있습니다. `options.model`은 모델 이름이나 별칭을 선택하고, `options.reasoning_effort`는 추론 강도를 요청합니다. 사용할 수 있는 강도는 모델마다 다릅니다. Codex, OpenCode, Antigravity, Gemini, Grok은 CLI의 모델 목록을 반환합니다. Claude와 Copilot은 문서화된 모델 별칭을 반환하며, 실제 사용 가능 여부는 로그인한 계정에 따라 다릅니다. Qwen은 빈 목록을 반환하지만 모델 이름을 지정할 수는 있습니다. OpenCode는 `provider/model#variant` 형식으로 모델을 선택하며, 모델을 지정하면 `reasoning_effort`를 variant로 변환할 수 있습니다. API는 실행을 예약하기 전에 요청한 기능을 지원하는지 검증합니다.

구조화된 출력이 필요하면 `options.output_schema`에 JSON Schema 객체를 넣습니다. 스키마는 CLI의 네이티브 구조화 출력 인터페이스로 전달되며, 완료된 실행에는 텍스트 결과와 함께 `structured_output`이 포함됩니다.

### 세션

API 실행은 기본적으로 세션을 유지하지 않습니다. 새 세션을 시작하려면 `persist_session`을 `true`로 설정하세요. 실행이 완료된 뒤 반환된 `session_id`를 다음 실행에 사용할 수 있으며, 이때 에이전트, 권한, MCP 설정이 같아야 합니다. 모델과 추론 강도는 생략하면 이전 값을 이어받고, 다음 턴에서 바꿀 수도 있습니다. API 세션 식별자는 서버가 실행되는 동안에만 유효합니다. 세션 유지를 켜면 CLI의 대화 기록이 디스크에 남습니다. OpenCode는 세션을 유지하지 않는 API 실행에서도 자체 세션을 보관 처리하여 남기며, Antigravity, Copilot, Gemini, Grok도 자체 세션을 남깁니다. 세션을 삭제하면 API의 연결 정보만 해제되고 제공자의 대화 기록은 삭제되지 않습니다.

### 권한과 네이티브 기능

| 에이전트 | `read-only` | `workspace-write` | `trusted-tools` |
| --- | --- | --- | --- |
| Codex | 읽기 전용 샌드박스(읽기 전용 명령 포함) | 작업 공간 쓰기 샌드박스와 명령 실행 | 전체 접근 샌드박스 모드 |
| Claude Code | 제한된 Read, Glob, Grep 도구 | Edit, Write 추가 | Bash, PowerShell 추가 |
| OpenCode | read, glob, grep 권한 | 편집 추가 | 셸과 외부 디렉터리 추가 |
| Antigravity | 파일 읽기. 쓰기, 명령, URL, MCP는 거부 | 파일 쓰기 추가 | MCP를 제외한 모든 권한 |
| Copilot | `view`, `glob`, `grep` 도구 | 파일 편집 도구 추가 | 셸 도구 추가, 모든 경로와 URL 허용 |
| Gemini | 파일 읽기와 검색 도구 | `write_file`, `replace` 추가 | `run_shell_command` 추가 |
| Qwen | 파일 읽기와 검색 도구 | `write_file`, `edit` 추가 | MCP를 제외한 모든 도구 |
| Grok | 파일 읽기와 검색 도구 | 파일 편집 도구 추가 | MCP를 제외한 모든 도구 |

| 에이전트 | 추론 강도 | 구조화된 출력 | 텍스트 스트리밍 | MCP 설정 사용 |
| --- | --- | --- | --- | --- |
| Codex | 지원 | 지원 | 완성된 메시지 단위 | 지원 |
| Claude Code | 지원 | 지원 | 텍스트 델타 | 지원 |
| OpenCode | 모델 variant | 미지원 | 완성된 텍스트 파트 단위 | 지원 |
| Antigravity | 지원 | 지원 | 텍스트 델타 | 미지원 |
| Copilot | 지원 | 미지원 | 텍스트 델타 | 미지원 |
| Gemini | 미지원 | 미지원 | 텍스트 델타 | 미지원 |
| Qwen | 미지원 | 지원 | 텍스트 델타 | 미지원 |
| Grok | 지원 | 지원 | 텍스트 델타 | 미지원 |

모든 에이전트가 모델 선택, 세션 재개, 취소, 사용량 보고를 지원합니다. Copilot은 출력 토큰만 알려 주므로 채팅 응답에 `usage`가 없습니다. Windows에서 Codex의 `read-only`와 `workspace-write` 프로필을 사용하려면 Codex 샌드박스를 설정하고 Codex `config.toml`의 `[windows]`에 `sandbox` 값이 있어야 합니다. 서버는 이 설정만 전달하며, 값이 없으면 Codex가 모든 도구 호출을 거부합니다. Windows에서 Claude Code와 Grok의 구조화된 출력을 사용하려면 npm이 설치하는 `.cmd` 래퍼가 아니라 네이티브 실행 파일이 필요합니다.

`trusted-tools`는 서버 관리자가 활성화해야만 사용할 수 있습니다. Claude의 파일 도구는 제한 모드로 동작합니다. OpenCode는 생성된 에이전트 권한 프로필과 도구 정책으로 전용 서버를 실행하며, 전역 설정이나 프로젝트 설정 파일을 변경하지 않습니다. 이 프로필은 플러그인과 스킬을 비활성화하고, 서버와 도구 허용 목록이 있을 때만 MCP를 활성화합니다. 명령과 설정된 MCP 도구는 각자의 실행 권한에 따라 작업 공간 밖에도 접근할 수 있습니다.

실행에서 MCP를 사용하려면 관리자 설정을 마친 뒤 `workspace-write` 또는 `trusted-tools`와 함께 `options.configured_mcp: true`를 지정합니다. 그러면 Codex는 로컬 설정을 사용하고, Claude는 지정된 MCP 파일과 권한 허용 목록을 불러오며, OpenCode는 미리 설정된 MCP 서버와 도구 중 지정된 것을 활성화합니다. MCP 설정 사용을 지원하지 않는 에이전트는 이 옵션을 거부하며, 모든 프로필에서 MCP 도구가 차단됩니다. Grok은 자체 설정에 있는 MCP 서버를 시작하기는 하지만 도구 호출은 거부됩니다. Gemini 어댑터는 작업 공간을 신뢰하므로 `.gemini`의 프로젝트 설정이 적용됩니다. CLI에 있는 기능이라도 제공자 계정이나 조직 설정에 따라 사용하지 못할 수 있습니다.

도구 SSE 이벤트에는 가능한 경우 `tool_id`, `tool`, `status`가 포함됩니다. 실행 객체에는 선택한 옵션이 포함되며, CLI가 알려 주는 경우 실제로 사용된 모델도 포함됩니다. 제공자별 상세 사용량도 실행 객체에서 확인할 수 있습니다.

채팅 요청 예시:

```json
{
  "model": "claude",
  "messages": [{"role": "user", "content": "Hello"}],
  "stream": true
}
```

서버 토큰을 설정했다면 `Authorization: Bearer <token>` 헤더로 보냅니다. 채팅은 문자열 메시지를 받으며 일반 응답과 SSE를 지원합니다. CLI 쪽 도구는 read-only 프로필로 동작할 수 있습니다. 모델, 세션, MCP, 스키마 옵션은 실행 API에서 사용할 수 있습니다. OpenAI 방식의 클라이언트 함수 호출과 멀티모달 입력은 아직 지원하지 않습니다.

### 오류

실패한 실행은 `status`가 `"failed"` 또는 `"timed_out"`이고, `error`에 아래 코드가 들어갑니다. 채팅은 해당하는 HTTP 상태를 반환합니다. 스트리밍 채팅은 이미 `200`으로 시작했으므로 `[DONE]` 전에 실행 코드를 담은 `{"error": {"code", "message"}}`를 스트림으로 보냅니다.

| 실행의 `error` | 채팅 상태와 코드 | 의미 |
| --- | --- | --- |
| `usage_limit_reached` | `429 usage_limit_reached` | 계정의 사용량을 모두 소진함. 초기화될 때까지 기다려야 함 |
| `rate_limited` | `429 rate_limited` | 짧은 시간에 요청이 너무 많음. 잠시 후 재시도 |
| `authentication_required` | `502 agent_authentication_required` | CLI에 로그인되어 있지 않음 |
| `timeout` | `504 timeout` | `timeout_seconds`를 초과함 |
| 기타 | `502 agent_failed` | 그 밖의 실패 |

`usage_limit_reached`와 `rate_limited`에서는 CLI의 원문 메시지를 실행의 `error_message`와 채팅 오류의 `message`로 전달합니다. 여기에 한도가 초기화되는 시각이 들어 있는 경우가 많습니다. CLI가 메시지를 stderr에만 출력하면 실행의 `error_message`는 `null`입니다. 다른 오류의 원문은 경로나 계정 정보가 들어 있을 수 있어 반환하지 않습니다. 코드는 CLI의 문구를 보고 정하므로, 알려지지 않은 문구는 다른 코드로 표시될 수 있습니다.

## 구조

- `adapter.rs`: `AgentAdapter`가 CLI 탐색, 지원 기능, 프로세스 명령 생성, 정규화된 이벤트 파싱을 정의합니다. 새 구현을 `main.rs`에 등록하면 API나 스케줄러를 바꾸지 않고 제공자를 추가할 수 있습니다.
- `process.rs`: 비동기 stdin/stdout/stderr 처리와 프로세스 트리의 수명 관리를 담당합니다. Windows Job Object와 Unix 프로세스 그룹을 사용합니다.
- `runs.rs`: 공통 실행 상태, 크기가 제한된 대기열과 기록, 취소, 시간 제한, 이벤트 재생을 담당합니다.
- `main.rs`: Axum 라우트, 인증, OpenAI 호환 텍스트 응답 변환을 담당합니다.

서버는 실행과 관리 세션을 각각 최대 128개까지 메모리에 보관하고, 한 번에 하나의 실행만 처리합니다. `timeout_seconds`는 대기 시간을 빼고 실행이 시작된 때부터 계산합니다. 채팅 요청의 연결을 끊으면 해당 실행이 취소되지만, `/v1/runs`로 시작한 실행은 계속됩니다. 세션 하나에는 대기 중이거나 실행 중인 턴이 하나만 있을 수 있습니다. 실행 사용량에는 정규화된 프롬프트/완성 토큰 수와 제공자별 상세 객체가 포함됩니다. 속도 제한 정보의 상세 수준은 CLI 출력에 따라 다릅니다. CLI가 설치됨으로 표시되는 것은 실행 파일을 찾았다는 뜻이며, 인증 여부는 실제로 요청을 실행해야 확인됩니다.

## 개발

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

Windows 스모크 테스트에서 Codex CLI 0.180.0과 Claude Code 2.1.358로 실행 API, SSE 재생, 네이티브 세션 재개, 모델 선택, 구조화된 출력을 확인했습니다. Claude의 파일 편집, 셸 실행, 명시적으로 허용한 로컬 MCP 테스트 도구도 정상 동작했습니다. OpenCode V2.6.7에서는 모델 목록, 세션 재개, 파일 읽기/쓰기, read-only 거부, 셸, 로컬 MCP 도구 호출, 단계별 사용량, 취소를 확인했습니다. Codex의 로컬 MCP 설정 프로필은 적절한 설정을 갖춘 별도의 통합 테스트가 필요합니다. Linux와 macOS는 CI 테스트 매트릭스에 포함되어 있습니다. Antigravity 1.6.4와 Copilot CLI 1.0.129는 Windows에서 실제 서비스로 시험했습니다. Gemini CLI 0.74.1, Qwen Code 0.32.0, Grok 1.0.116은 실제 CLI를 호스팅 서비스가 아닌 로컬의 모의 모델 서버에 연결하여 시험했습니다. 이 시험에서 세 가지 권한 프로필, 세션 재개, 취소와, 지원하는 경우 구조화된 출력을 확인했습니다. 다음 통합 작업은 이름을 지정할 수 있는 작업 공간 프로필입니다. 각 어댑터는 공통 트레이트를 구현하고 이벤트 파서 테스트를 포함해야 합니다.

기여 방법은 [CONTRIBUTING.md](CONTRIBUTING.md), 변경 내역은 [CHANGELOG.md](CHANGELOG.md)를 참고하세요.

## 라이선스

[MIT](LICENSE)

이 프로젝트는 독립 프로젝트이며 OpenAI, Anthropic, Google, GitHub, Alibaba, xAI, OpenCode와 제휴 관계가 없고 이들의 보증을 받지 않습니다. 에이전트 CLI는 각자의 라이선스에 따라 별도로 설치합니다. 이 API로 본인 계정을 사용할 때 각 제공자의 약관을 지킬 책임은 사용자에게 있습니다.
