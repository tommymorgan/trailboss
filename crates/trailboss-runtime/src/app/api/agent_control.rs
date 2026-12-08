//! Structured chat-submit and turn-abort for running OMP agents, delivered
//! over the reporter control socket instead of the PTY.

use std::sync::mpsc::Sender;
use std::time::Duration;

use crate::api::schema::{
    AgentChatSubmitParams, AgentChatSubmitResult, AgentReplyAnsweredParams,
    AgentReplyAnsweredResult, AgentShutdownParams, AgentShutdownResult, AgentStatus,
    AgentTurnAbortParams, AgentTurnAbortResult, ResponseResult, WaitingFor,
};

use super::responses::{encode_error, encode_error_body, encode_success};
use super::restart_idle::{
    control_roundtrip, exact_session_path, prepare_control_target, ControlReply,
};
use super::App;

/// Reporter-side chat input cap; must not exceed the socket frame we send.
const CHAT_TEXT_LIMIT: usize = 128 * 1024;
/// Chat frames carry user text, so they get a larger cap than control frames.
const CHAT_FRAME_LIMIT: usize = 256 * 1024;
const IDEMPOTENCY_KEY_LIMIT: usize = 256;
const EXIT_WAIT: Duration = Duration::from_secs(8);
const CONTROL_TIMEOUT: Duration = Duration::from_secs(5);

const ATTACHMENTS_MAX_COUNT: usize = 8;
const ATTACHMENT_MAX_BYTES: u64 = 32 * 1024 * 1024;
const ATTACHMENTS_MAX_TOTAL_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug)]
struct ControlCheck {
    target: String,
    shell_pid: u32,
    session_path: String,
}

impl App {
    /// Resolve Core-owned terminal identity before leaving the UI thread.
    pub(super) fn start_agent_conversation(
        &mut self,
        id: String,
        respond_to: Sender<String>,
        operation: &'static str,
        terminal_id: &str,
        params: serde_json::Value,
    ) {
        let input_id = params.get("input_id").cloned();
        let fail = |reason: &str, invocation: &str| {
            conversation_error(&id, reason, invocation, input_id.clone())
        };
        if terminal_id.is_empty() || terminal_id.len() > 256 || id.len() > 256 {
            let _ = respond_to.send(fail("invalid_params", "not_started"));
            return;
        }
        // Legacy agent targets are names/locators. This contract accepts only
        // Core's exact terminal handle, including after supported tab moves.
        let admission = (|| {
            if !cfg!(target_os = "linux") {
                return None;
            }
            let resolved = self.resolve_terminal_target(terminal_id).ok()?;
            if resolved.terminal_id != terminal_id {
                return None;
            }
            let agent = self.agent_info(resolved.ws_idx, resolved.pane_id)?;
            self.reconcile_managed_agent_target(&agent.pane_id);
            let agent = self.agent_info(resolved.ws_idx, resolved.pane_id)?;
            Some(ControlCheck {
                target: terminal_id.to_owned(),
                shell_pid: self.agent_shell_pid(&agent)?,
                session_path: exact_session_path(&agent)?,
            })
        })();
        let Some(check) = admission else {
            let _ = respond_to.send(fail("structured_unavailable", "not_started"));
            return;
        };
        let failure_tx = respond_to.clone();
        let failure_id = id.clone();
        let spawned = crate::thread_spawn::spawn_named("trailboss-conversation", move || {
            let response = conversation_roundtrip(&id, &check, operation, params);
            let _ = respond_to.send(response);
        });
        if spawned.is_err() {
            let _ = failure_tx.send(conversation_error(
                &failure_id,
                "structured_unavailable",
                "not_started",
                None,
            ));
        }
    }

    pub(super) fn start_agent_chat_submit(
        &mut self,
        id: String,
        respond_to: Sender<String>,
        params: AgentChatSubmitParams,
    ) {
        let check = match self.control_check(&id, &params.target) {
            Ok(check) => check,
            Err(response) => return drop(respond_to.send(response)),
        };
        if let Err(reason) = validate_chat(&params) {
            return drop(respond_to.send(encode_error(id, "invalid_params", reason)));
        }
        let spawned = crate::thread_spawn::spawn_named("trailboss-agent-chat", move || {
            let response = match chat_submit_roundtrip(&check, &params) {
                Ok(result) => encode_success(id, ResponseResult::AgentChatSubmitted { result }),
                Err((code, message)) => encode_error(id, &code, message),
            };
            let _ = respond_to.send(response);
        });
        if spawned.is_err() {
            tracing::error!("failed to spawn trailboss-agent-chat thread");
        }
    }

    pub(super) fn start_agent_turn_abort(
        &mut self,
        id: String,
        respond_to: Sender<String>,
        params: AgentTurnAbortParams,
    ) {
        let check = match self.control_check(&id, &params.target) {
            Ok(check) => check,
            Err(response) => return drop(respond_to.send(response)),
        };
        let spawned = crate::thread_spawn::spawn_named("trailboss-agent-abort", move || {
            let response = match turn_abort_roundtrip(&check) {
                Ok(result) => encode_success(id, ResponseResult::AgentTurnAborted { result }),
                Err((code, message)) => encode_error(id, &code, message),
            };
            let _ = respond_to.send(response);
        });
        if spawned.is_err() {
            tracing::error!("failed to spawn trailboss-agent-abort thread");
        }
    }

    /// Marks a Pi agent's reply request as answered for a coordinator that
    /// relayed Tommy's answer. Dialog and approval waits stay with Tommy.
    pub(super) fn start_agent_reply_answered(
        &mut self,
        id: String,
        respond_to: Sender<String>,
        params: AgentReplyAnsweredParams,
    ) {
        self.reconcile_managed_agent_target(&params.target);
        let agent = match self.agent_info_for_target(&params.target) {
            Ok(agent) => agent,
            Err(err) => {
                let body = self.agent_target_error_body(err);
                return drop(respond_to.send(encode_error_body(id, body)));
            }
        };
        let waiting_for = self
            .resolve_terminal_target(&agent.terminal_id)
            .ok()
            .and_then(|resolved| self.pane_metadata(resolved.ws_idx, resolved.pane_id))
            .and_then(|pane| pane.waiting_for);
        if let Err((code, message)) =
            reply_answer_admission(agent.agent.as_deref(), agent.agent_status, waiting_for)
        {
            return drop(respond_to.send(encode_error(id, code, message)));
        }
        let check = match self.control_check(&id, &params.target) {
            Ok(check) => check,
            Err(response) => return drop(respond_to.send(response)),
        };
        let spawned = crate::thread_spawn::spawn_named("trailboss-agent-answered", move || {
            let response = match reply_answered_roundtrip(&check) {
                Ok(result) => encode_success(id, ResponseResult::AgentReplyAnswered { result }),
                Err((code, message)) => encode_error(id, &code, message),
            };
            let _ = respond_to.send(response);
        });
        if spawned.is_err() {
            tracing::error!("failed to spawn trailboss-agent-answered thread");
        }
    }

    /// Shared admission: resolve the agent, its saved OMP session, and the
    /// pane's shell pid before any control traffic is attempted. The Err side
    /// is a fully encoded error response ready to send.
    fn control_check(&mut self, id: &str, target: &str) -> Result<ControlCheck, String> {
        self.reconcile_managed_agent_target(target);
        let agent = match self.agent_info_for_target(target) {
            Ok(agent) => agent,
            Err(err) => {
                return Err(encode_error_body(
                    id.to_owned(),
                    self.agent_target_error_body(err),
                ))
            }
        };
        if !cfg!(target_os = "linux") {
            return Err(encode_error(
                id.to_owned(),
                "structured_unavailable",
                "unsupported_platform",
            ));
        }
        let Some(session_path) = exact_session_path(&agent) else {
            return Err(encode_error(
                id.to_owned(),
                "structured_unavailable",
                "unresolved_session_path",
            ));
        };
        let shell_pid = self.agent_shell_pid(&agent).ok_or_else(|| {
            encode_error(id.to_owned(), "structured_unavailable", "pane_unavailable")
        })?;
        Ok(ControlCheck {
            target: target.to_owned(),
            shell_pid,
            session_path,
        })
    }

    fn agent_shell_pid(&self, agent: &crate::api::schema::AgentInfo) -> Option<u32> {
        let resolved = self.resolve_terminal_target(&agent.terminal_id).ok()?;
        let runtime = self.lookup_runtime_sender(resolved.ws_idx, resolved.pane_id)?;
        runtime.child_pid()
    }

    /// Orderly single-agent shutdown. An agent with no live OMP process is a
    /// completed no-op; a live one is told to abort any in-flight turn and
    /// exit through the reporter's native teardown path.
    pub(super) fn start_agent_shutdown(
        &mut self,
        id: String,
        respond_to: Sender<String>,
        params: AgentShutdownParams,
    ) {
        // No live OMP process behind the pane: shutdown is a completed no-op.
        // An unresolvable target has no live process either, so it lands on
        // the same idempotent result instead of a confusing not-found error.
        self.reconcile_managed_agent_target(&params.target);
        match self.agent_info_for_target(&params.target) {
            Ok(agent) if agent.agent.is_some() => {}
            _ => {
                let _ = respond_to.send(encode_success(
                    id,
                    ResponseResult::AgentStopped {
                        result: AgentShutdownResult {
                            target: params.target,
                            stopped: false,
                        },
                    },
                ));
                return;
            }
        }
        let check = match self.control_check(&id, &params.target) {
            Ok(check) => check,
            Err(response) => return drop(respond_to.send(response)),
        };
        let spawned = crate::thread_spawn::spawn_named("trailboss-agent-shutdown", move || {
            let response = match shutdown_roundtrip(&check) {
                Ok(result) => encode_success(id, ResponseResult::AgentStopped { result }),
                Err((code, message)) => encode_error(id, &code, message),
            };
            let _ = respond_to.send(response);
        });
        if spawned.is_err() {
            tracing::error!("failed to spawn trailboss-agent-shutdown thread");
        }
    }
}

fn validate_chat(params: &AgentChatSubmitParams) -> Result<(), String> {
    if params.text.trim().is_empty() {
        return Err("text must not be empty".into());
    }
    if params.text.len() > CHAT_TEXT_LIMIT {
        return Err(format!("text exceeds {CHAT_TEXT_LIMIT} bytes"));
    }
    if params.idempotency_key.trim().is_empty() {
        return Err("idempotency_key must not be empty".into());
    }
    if params.idempotency_key.len() > IDEMPOTENCY_KEY_LIMIT {
        return Err(format!(
            "idempotency_key exceeds {IDEMPOTENCY_KEY_LIMIT} bytes"
        ));
    }
    if params
        .idempotency_key
        .chars()
        .any(|c| c.is_control() || c.is_whitespace())
    {
        return Err("idempotency_key must not contain control or whitespace characters".into());
    }
    if params.text.trim().is_empty() && params.attachments.is_empty() {
        return Err("text must not be empty".into());
    }
    validate_attachments(&params.target, &params.attachments)
}

fn validate_attachments(
    target: &str,
    attachments: &[crate::api::schema::AgentChatAttachment],
) -> Result<(), String> {
    if attachments.len() > ATTACHMENTS_MAX_COUNT {
        return Err(format!(
            "attachments exceed {ATTACHMENTS_MAX_COUNT} entries"
        ));
    }
    let upload_root = crate::session::data_dir().join("uploads").join(target);
    let mut total: u64 = 0;
    for attachment in attachments {
        if attachment.kind != "image" && attachment.kind != "file" {
            return Err(format!("unsupported attachment kind {}", attachment.kind));
        }
        let path = std::path::Path::new(&attachment.path);
        if !path.is_absolute() || attachment.path.chars().any(|c| c.is_control()) {
            return Err("attachment path must be absolute".into());
        }
        if !path.starts_with(&upload_root) {
            return Err(format!(
                "attachment path must be inside {}",
                upload_root.display()
            ));
        }
        let metadata = std::fs::metadata(path)
            .map_err(|_| format!("attachment missing: {}", attachment.path))?;
        if !metadata.is_file() {
            return Err(format!(
                "attachment is not a regular file: {}",
                attachment.path
            ));
        }
        if metadata.len() > ATTACHMENT_MAX_BYTES {
            return Err(format!(
                "attachment exceeds {ATTACHMENT_MAX_BYTES} bytes: {}",
                attachment.path
            ));
        }
        total += metadata.len();
    }
    if total > ATTACHMENTS_MAX_TOTAL_BYTES {
        return Err(format!(
            "attachments exceed {ATTACHMENTS_MAX_TOTAL_BYTES} bytes total"
        ));
    }
    Ok(())
}

fn chat_submit_roundtrip(
    check: &ControlCheck,
    params: &AgentChatSubmitParams,
) -> Result<AgentChatSubmitResult, (String, String)> {
    let target =
        prepare_control_target(check.shell_pid, &check.session_path).map_err(control_error)?;
    let request = serde_json::json!({
        "operation": "chat_submit",
        "pid": target.agent.pid,
        "pane_id": target.pane_identity,
        "session_path": check.session_path,
        "text": params.text,
        "attachments": params.attachments,
        "idempotency_key": params.idempotency_key,
    });
    let reply = control_roundtrip(&target, request, CHAT_FRAME_LIMIT, CONTROL_TIMEOUT)
        .map_err(control_error)?;
    chat_result_from_reply(check, &reply)
}

fn shutdown_roundtrip(check: &ControlCheck) -> Result<AgentShutdownResult, (String, String)> {
    let target =
        prepare_control_target(check.shell_pid, &check.session_path).map_err(control_error)?;
    let request = serde_json::json!({
        "operation": "shutdown",
        "pid": target.agent.pid,
        "pane_id": target.pane_identity,
        "session_path": check.session_path,
    });
    let reply = control_roundtrip(&target, request, CHAT_FRAME_LIMIT, CONTROL_TIMEOUT)
        .map_err(control_error)?;
    match reply.status.as_str() {
        "accepted" => {
            // The reporter acked native teardown; confirm the process really
            // exited before reporting success.
            let deadline = std::time::Instant::now() + EXIT_WAIT;
            while std::time::Instant::now() < deadline {
                if std::path::Path::new(&format!("/proc/{}", target.agent.pid))
                    .try_exists()
                    .is_ok_and(|exists| !exists)
                {
                    return Ok(AgentShutdownResult {
                        target: check.target.clone(),
                        stopped: true,
                    });
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err((
                "shutdown_timeout".to_owned(),
                "agent accepted shutdown but did not exit in time".to_owned(),
            ))
        }
        _ => Err(skip_error(&reply)),
    }
}

fn chat_result_from_reply(
    check: &ControlCheck,
    reply: &ControlReply,
) -> Result<AgentChatSubmitResult, (String, String)> {
    match reply.status.as_str() {
        "accepted" => Ok(AgentChatSubmitResult {
            target: check.target.clone(),
            turn_id: reply
                .turn_id
                .clone()
                .ok_or_else(|| control_error("missing_turn_id".into()))?,
            deduplicated: reply.reason == "duplicate",
        }),
        _ => Err(skip_error(reply)),
    }
}

fn turn_abort_roundtrip(check: &ControlCheck) -> Result<AgentTurnAbortResult, (String, String)> {
    let target =
        prepare_control_target(check.shell_pid, &check.session_path).map_err(control_error)?;
    let request = serde_json::json!({
        "operation": "abort",
        "pid": target.agent.pid,
        "pane_id": target.pane_identity,
        "session_path": check.session_path,
    });
    let reply = control_roundtrip(&target, request, CHAT_FRAME_LIMIT, CONTROL_TIMEOUT)
        .map_err(control_error)?;
    match reply.status.as_str() {
        "accepted" => Ok(AgentTurnAbortResult {
            target: check.target.clone(),
            aborted: true,
        }),
        // An idle agent has no turn to abort; report that as a completed no-op
        // so callers can retry freely.
        "skipped" if reply.reason == "agent-not-working" => Ok(AgentTurnAbortResult {
            target: check.target.clone(),
            aborted: false,
        }),
        _ => Err(skip_error(&reply)),
    }
}

const DIALOG_WAIT_MESSAGE: &str = "waiting on a dialog; Tommy must answer it in the tab";

/// Core-side gate for `agent.reply_answered`. A waiting report without the
/// question, background or monitor reason is a dialog or approval prompt, which only
/// Tommy may answer. Only the Pi reporter can clear its reply request.
fn reply_answer_admission(
    agent: Option<&str>,
    status: AgentStatus,
    waiting_for: Option<WaitingFor>,
) -> Result<(), (&'static str, String)> {
    let dialog_wait = status == AgentStatus::Blocked
        || (status == AgentStatus::Waiting
            && !matches!(
                waiting_for,
                Some(WaitingFor::Question | WaitingFor::Background | WaitingFor::Monitor)
            ));
    if dialog_wait {
        return Err(("dialog_wait", DIALOG_WAIT_MESSAGE.to_owned()));
    }
    if agent != Some("pi") {
        return Err((
            "reply_answer_unsupported",
            format!(
                "only Pi reporters accept a relayed answer; {} clears its reply request on the user's next input",
                agent.unwrap_or("this agent")
            ),
        ));
    }
    Ok(())
}

fn reply_answered_roundtrip(
    check: &ControlCheck,
) -> Result<AgentReplyAnsweredResult, (String, String)> {
    let target =
        prepare_control_target(check.shell_pid, &check.session_path).map_err(control_error)?;
    let request = serde_json::json!({
        "operation": "reply-answered",
        "pid": target.agent.pid,
        "pane_id": target.pane_identity,
        "session_path": check.session_path,
    });
    let reply = control_roundtrip(&target, request, CHAT_FRAME_LIMIT, CONTROL_TIMEOUT)
        .map_err(control_error)?;
    reply_answered_from_reply(check, &reply)
}

/// The reporter rechecks the dialog gate against its live prompt state, so a
/// dialog opened after Core's check is still refused.
fn reply_answered_from_reply(
    check: &ControlCheck,
    reply: &ControlReply,
) -> Result<AgentReplyAnsweredResult, (String, String)> {
    match (reply.status.as_str(), reply.reason.as_str()) {
        ("accepted", reason) => Ok(AgentReplyAnsweredResult {
            target: check.target.clone(),
            cleared: reason == "cleared",
        }),
        ("skipped", "dialog-wait") => Err(("dialog_wait".into(), DIALOG_WAIT_MESSAGE.into())),
        _ => Err(skip_error(reply)),
    }
}

/// Maps transport/preparation failures onto stable error codes. Missing or
/// unreachable control sockets mean the installed reporter cannot do
/// structured chat (v11 has no socket; v12 has restart only).
fn control_error(reason: String) -> (String, String) {
    if reason == "unsupported_control_endpoint" || reason.starts_with("control_connect_failed") {
        return (
            "structured_unavailable".into(),
            format!("reporter does not support structured control ({reason})"),
        );
    }
    if reason == "process_identity_changed" {
        return ("agent_process_changed".into(), reason);
    }
    ("control_unavailable".into(), reason)
}

fn skip_error(reply: &ControlReply) -> (String, String) {
    if matches!(
        reply.reason.as_str(),
        "invalid-request" | "unsupported-operation"
    ) {
        return (
            "structured_unavailable".into(),
            format!("agent reporter rejected the operation ({})", reply.reason),
        );
    }
    ("control_skipped".into(), reply.reason.clone())
}

fn conversation_error(
    id: &str,
    reason: &str,
    invocation: &str,
    input_id: Option<serde_json::Value>,
) -> String {
    let mut error = serde_json::json!({
        "code": reason, "message": reason, "reason": reason, "invocation": invocation
    });
    if let Some(input_id) = input_id {
        error["input_id"] = input_id;
    }
    serde_json::json!({"id": id, "error": error}).to_string()
}

fn conversation_roundtrip(
    id: &str,
    check: &ControlCheck,
    operation: &str,
    params: serde_json::Value,
) -> String {
    let input_id = params.get("input_id").cloned();
    let fail = |reason: &str, invocation: &str| {
        conversation_error(id, reason, invocation, input_id.clone())
    };
    let target = match prepare_control_target(check.shell_pid, &check.session_path) {
        Ok(target) => target,
        Err(_) => return fail("structured_unavailable", "not_started"),
    };
    let request = serde_json::json!({
        "operation": operation, "pid": target.agent.pid, "pane_id": target.pane_identity,
        "session_path": check.session_path, "terminal_id": check.target, "request_id": id, "params": params
    });
    if serde_json::to_vec(&request).map_or(true, |frame| frame.len() + 1 > CHAT_FRAME_LIMIT) {
        return fail("request_too_large", "not_started");
    }
    if matches!(operation, "conversation_submit" | "conversation_abort") {
        let probe = serde_json::json!({
            "operation": "conversation_capabilities", "pid": target.agent.pid,
            "pane_id": target.pane_identity, "session_path": check.session_path,
            "terminal_id": check.target, "request_id": id,
            "params": {"binding": request["params"]["binding"], "reporter_epoch": request["params"]["reporter_epoch"]}
        });
        let capability = match control_roundtrip(&target, probe, CHAT_FRAME_LIMIT, CONTROL_TIMEOUT)
        {
            Ok(reply) if reply.status == "conversation" => reply.result,
            _ => None,
        };
        let Some(capability) = capability else {
            // Only the read-only probe was written; mutation invocation has not started.
            return fail("structured_unavailable", "not_started");
        };
        let needed: &[&str] = if operation == "conversation_submit" {
            &["guarded_submit_v1", "input_status_v1", "reply_style_v1"]
        } else {
            &["guarded_abort_v1"]
        };
        let supports = |required: &[&str]| {
            capability["capabilities"].as_array().is_some_and(|items| {
                required
                    .iter()
                    .all(|needed| items.iter().any(|item| item.as_str() == Some(*needed)))
            })
        };
        let supported = supports(needed)
            || (operation == "conversation_submit"
                && supports(&[
                    "restricted_app_bridge_v1",
                    "single_outstanding_v1",
                    "restricted_submit_v1",
                    "input_status_v1",
                    "reply_style_v1",
                ]));
        if capability["contract_version"] != 1 || !supported {
            return fail("structured_unavailable", "not_started");
        }
        if capability["binding"] != request["params"]["binding"] {
            return fail("binding_mismatch", "not_started");
        }
        if capability["reporter_epoch"] != request["params"]["reporter_epoch"] {
            return fail("reporter_changed", "not_started");
        }
        if capability["context_epoch"] != request["params"]["context_epoch"] {
            return fail("context_changed", "not_started");
        }
        // The reporter rechecks native guards or opt-in idle/queue admission at
        // invocation. Restricted submit never satisfies native abort guarantees.
    }
    match control_roundtrip(&target, request, CHAT_FRAME_LIMIT, CONTROL_TIMEOUT) {
        Ok(reply) => {
            if let Some(error) = reply.error {
                return serde_json::json!({"id":id,"error":error}).to_string();
            }
            if reply.status == "conversation" {
                if let Some(result) = reply
                    .result
                    .and_then(|value| serde_json::from_value(value).ok())
                {
                    return encode_success(
                        id.to_owned(),
                        ResponseResult::AgentConversation { result },
                    );
                }
            }
            // A pre-capability reporter rejects unknown operations before invocation.
            if reply.status == "skipped" && reply.reason == "invalid-request" {
                return fail("structured_unavailable", "not_started");
            }
            fail("invalid_control_response", "unknown")
        }
        Err(_) => fail("transport_lost", "unknown"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(status: &str, reason: &str, turn_id: Option<&str>) -> ControlReply {
        ControlReply {
            status: status.into(),
            reason: reason.into(),
            turn_id: turn_id.map(str::to_owned),
            result: None,
            error: None,
        }
    }

    fn check() -> ControlCheck {
        ControlCheck {
            target: "agent-1".into(),
            shell_pid: 1,
            session_path: "/s".into(),
        }
    }

    fn params(text: &str, key: &str) -> AgentChatSubmitParams {
        AgentChatSubmitParams {
            target: "agent-1".into(),
            text: text.into(),
            idempotency_key: key.into(),
            attachments: Vec::new(),
        }
    }

    #[test]
    fn attachment_paths_outside_the_upload_area_are_rejected() {
        let attachment = crate::api::schema::AgentChatAttachment {
            path: "/etc/passwd".into(),
            kind: "file".into(),
            name: None,
        };
        let err = validate_attachments("agent-1", &[attachment]).unwrap_err();
        assert!(err.contains("must be inside"), "{err}");
    }

    #[test]
    fn unsupported_attachment_kinds_are_rejected_before_delivery() {
        let attachment = crate::api::schema::AgentChatAttachment {
            path: "/tmp/x".into(),
            kind: "video".into(),
            name: None,
        };
        let err = validate_attachments("agent-1", &[attachment]).unwrap_err();
        assert!(err.contains("unsupported attachment kind"), "{err}");
    }

    #[test]
    fn chat_params_validate_text_and_idempotency_key() {
        assert_eq!(validate_chat(&params("hello", "k1")), Ok(()));
        assert!(validate_chat(&params("  ", "k1")).is_err());
        assert!(validate_chat(&params("x", "has space")).is_err());
        assert!(validate_chat(&params("x", "k\u{7}")).is_err());
        assert!(validate_chat(&params(&"x".repeat(CHAT_TEXT_LIMIT + 1), "k")).is_err());
        assert!(validate_chat(&params("x", &"k".repeat(IDEMPOTENCY_KEY_LIMIT + 1))).is_err());
    }

    #[test]
    fn missing_socket_and_invalid_request_map_to_structured_unavailable() {
        assert_eq!(
            control_error("unsupported_control_endpoint".into()).0,
            "structured_unavailable"
        );
        assert_eq!(
            control_error("control_connect_failed: os error 2".into()).0,
            "structured_unavailable"
        );
        assert_eq!(
            skip_error(&reply("skipped", "invalid-request", None)).0,
            "structured_unavailable"
        );
        assert_eq!(
            skip_error(&reply("skipped", "unsupported-operation", None)).0,
            "structured_unavailable"
        );
    }

    #[test]
    fn accepted_reply_carries_turn_id_and_dedupe_flag() {
        let duplicate =
            chat_result_from_reply(&check(), &reply("accepted", "duplicate", Some("turn-9")))
                .expect("accepted reply maps to a result");
        assert_eq!(duplicate.turn_id, "turn-9");
        assert!(duplicate.deduplicated);

        let fresh = chat_result_from_reply(&check(), &reply("accepted", "", Some("turn-1")))
            .expect("accepted reply maps to a result");
        assert_eq!(fresh.turn_id, "turn-1");
        assert!(!fresh.deduplicated);

        assert!(chat_result_from_reply(&check(), &reply("accepted", "", None)).is_err());
    }

    #[test]
    fn reply_answered_clears_a_reply_request_and_reports_when_none_was_pending() {
        let cleared = reply_answered_from_reply(&check(), &reply("accepted", "cleared", None))
            .expect("accepted reply maps to a result");
        assert!(cleared.cleared);
        let nothing_pending = reply_answered_from_reply(&check(), &reply("accepted", "", None))
            .expect("accepted reply maps to a result");
        assert!(!nothing_pending.cleared);
        assert_eq!(
            reply_answer_admission(Some("pi"), AgentStatus::Waiting, Some(WaitingFor::Question)),
            Ok(())
        );
        assert_eq!(
            reply_answer_admission(Some("pi"), AgentStatus::Working, None),
            Ok(())
        );
        // A condition-monitor wait is the agent's own wait, not a dialog.
        assert_eq!(
            reply_answer_admission(Some("pi"), AgentStatus::Waiting, Some(WaitingFor::Monitor)),
            Ok(())
        );
    }

    #[test]
    fn reply_answered_refuses_a_dialog_wait() {
        for (status, waiting_for) in [
            (AgentStatus::Waiting, None),
            (AgentStatus::Waiting, Some(WaitingFor::Unknown)),
            (AgentStatus::Blocked, None),
        ] {
            let (code, message) =
                reply_answer_admission(Some("pi"), status, waiting_for).unwrap_err();
            assert_eq!(code, "dialog_wait");
            assert_eq!(message, DIALOG_WAIT_MESSAGE);
        }
        let (code, message) =
            reply_answered_from_reply(&check(), &reply("skipped", "dialog-wait", None))
                .unwrap_err();
        assert_eq!(code, "dialog_wait");
        assert_eq!(message, DIALOG_WAIT_MESSAGE);
    }

    #[test]
    fn reply_answered_refuses_non_pi_agents() {
        let (code, _) = reply_answer_admission(
            Some("claude"),
            AgentStatus::Waiting,
            Some(WaitingFor::Question),
        )
        .unwrap_err();
        assert_eq!(code, "reply_answer_unsupported");
        // A dialog wait is reported as such whatever the agent.
        let (code, _) =
            reply_answer_admission(Some("claude"), AgentStatus::Waiting, None).unwrap_err();
        assert_eq!(code, "dialog_wait");
    }

    #[test]
    fn abort_on_idle_is_completed_noop_and_other_skips_error() {
        let idle = reply("skipped", "agent-not-working", None);
        assert_eq!(skip_error(&idle).0, "control_skipped");
        let rejected = reply("skipped", "invalid-request", None);
        assert_eq!(skip_error(&rejected).0, "structured_unavailable");
    }
}
