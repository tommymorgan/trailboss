mod actions;
mod claude_settings;
mod command;
mod config_edit;
mod config_file;
mod env;
mod file_ops;
mod opencode_config;
mod registry;
mod shell;
mod targets;
mod types;
mod version;

pub(crate) use actions::{
    install_experimental_letta, install_experimental_shell, install_target,
    uninstall_experimental_letta, uninstall_experimental_shell, uninstall_target,
};
#[cfg(test)]
pub(crate) use env::integration_env_lock;
pub(crate) use env::{
    apply_pane_base_env, claude_dir, codex_dir, copilot_dir, home_dir, kimi_dir, letta_dir,
    omp_extension_dir, pi_extension_dir, qwen_dir, TRAILBOSS_PANE_ID_ENV_VAR,
    TRAILBOSS_TAB_ID_ENV_VAR, TRAILBOSS_WORKSPACE_ID_ENV_VAR,
};
pub(crate) use registry::{
    command_available, experimental_letta_integration_status,
    experimental_shell_integration_status, installed_integration_statuses,
    integration_recommendations, integration_target_label, integration_target_name,
    outdated_installed_integrations, print_outdated_update_notice,
};
pub(crate) use shell::pane_bash_rcfile;
pub(crate) use types::{
    ExperimentalIntegrationStatus, IntegrationRecommendation, IntegrationStatus,
    IntegrationStatusKind,
};

/// CLI labels for experimental integrations that are intentionally not part of
/// the frozen client endpoint `IntegrationTarget` enum. Empty this list once the
/// agent registry provides first-class target registration.
pub(crate) const EXPERIMENTAL_INTEGRATION_TARGET_LABELS: &[&str] = &["letta", "shell"];

const PI_EXTENSION_INSTALL_NAME: &str = "trailboss-agent-state.ts";
const PI_EXTENSION_ASSET: &str = include_str!("assets/pi/trailboss-agent-state.ts");
const PI_INTEGRATION_VERSION: u32 = 19;
const OMP_EXTENSION_INSTALL_NAME: &str = "trailboss-omp-agent-state.ts";
const OMP_EXTENSION_ASSET: &str = include_str!("assets/omp/trailboss-agent-state.ts");
const OMP_INTEGRATION_VERSION: u32 = 22;
const SHARED_CONVERSATION_ASSET: &str = include_str!("assets/shared/trailboss-conversation.ts");
const SHARED_CONVERSATION_IMPORT_MARKER: &str = "// trailboss:inline-shared-conversation";

/// Returns `asset` as installed: its shared conversation import line is replaced
/// by the shared module, so the installed reporter is one self-contained file.
/// Shared imports the reporter already declares are dropped to avoid duplicate bindings.
fn installed_reporter(asset: &str) -> String {
    let mut installed = String::with_capacity(asset.len() + SHARED_CONVERSATION_ASSET.len());
    for line in asset.split_inclusive('\n') {
        if !line.trim_end().ends_with(SHARED_CONVERSATION_IMPORT_MARKER) {
            installed.push_str(line);
            continue;
        }
        for shared in SHARED_CONVERSATION_ASSET.split_inclusive('\n') {
            let duplicate_import =
                shared.starts_with("import ") && asset.lines().any(|own| own == shared.trim_end());
            if !duplicate_import {
                installed.push_str(shared);
            }
        }
    }
    installed
}
const CLAUDE_HOOK_INSTALL_NAME: &str = if cfg!(windows) {
    "trailboss-agent-state.ps1"
} else {
    "trailboss-agent-state.sh"
};
const CLAUDE_HOOK_ASSET: &str = if cfg!(windows) {
    include_str!("assets/claude/trailboss-agent-state.ps1")
} else {
    include_str!("assets/claude/trailboss-agent-state.sh")
};
const CLAUDE_INTEGRATION_VERSION: u32 = 10;
const CODEX_HOOK_INSTALL_NAME: &str = if cfg!(windows) {
    "trailboss-agent-state.ps1"
} else {
    "trailboss-agent-state.sh"
};
const CODEX_HOOK_ASSET: &str = if cfg!(windows) {
    include_str!("assets/codex/trailboss-agent-state.ps1")
} else {
    include_str!("assets/codex/trailboss-agent-state.sh")
};
const CODEX_INTEGRATION_VERSION: u32 = 9;
const KIMI_HOOK_INSTALL_NAME: &str = if cfg!(windows) {
    "trailboss-agent-state.ps1"
} else {
    "trailboss-agent-state.sh"
};
const KIMI_HOOK_ASSET: &str = if cfg!(windows) {
    include_str!("assets/kimi/trailboss-agent-state.ps1")
} else {
    include_str!("assets/kimi/trailboss-agent-state.sh")
};
const KIMI_INTEGRATION_VERSION: u32 = 8;
const KIMI_CONFIG_BLOCK_BEGIN: &str = "# >>> trailboss kimi integration";
const KIMI_CONFIG_BLOCK_END: &str = "# <<< trailboss kimi integration";
const KIMI_MIN_VERSION: &str = "0.14.0";
const KIMI_ASK_USER_QUESTION_MATCHER: &str = "^AskUserQuestion$";
const KIMI_OTHER_TOOL_MATCHER: &str = "^(?!AskUserQuestion$).*$";
const KIMI_HOOK_EVENTS: [(&str, Option<&str>, &str); 12] = [
    ("SessionStart", None, "session"),
    ("UserPromptSubmit", None, "working"),
    ("PreToolUse", Some(KIMI_OTHER_TOOL_MATCHER), "working"),
    (
        "PreToolUse",
        Some(KIMI_ASK_USER_QUESTION_MATCHER),
        "waiting",
    ),
    (
        "PostToolUse",
        Some(KIMI_ASK_USER_QUESTION_MATCHER),
        "working",
    ),
    (
        "PostToolUseFailure",
        Some(KIMI_ASK_USER_QUESTION_MATCHER),
        "working",
    ),
    ("SubagentStart", None, "working"),
    ("PreCompact", None, "working"),
    ("PermissionRequest", None, "waiting"),
    ("PermissionResult", None, "working"),
    ("Stop", None, "idle"),
    ("Interrupt", None, "idle"),
];
const COPILOT_HOOK_INSTALL_NAME: &str = if cfg!(windows) {
    "trailboss-agent-state.ps1"
} else {
    "trailboss-agent-state.sh"
};
const COPILOT_HOOK_ASSET: &str = if cfg!(windows) {
    include_str!("assets/copilot/trailboss-agent-state.ps1")
} else {
    include_str!("assets/copilot/trailboss-agent-state.sh")
};
const COPILOT_INTEGRATION_VERSION: u32 = 3;
const COPILOT_HOOK_EVENTS: [&str; 1] = ["SessionStart"];
const COPILOT_REMOVED_LIFECYCLE_HOOK_EVENTS: [&str; 9] = [
    "UserPromptSubmit",
    "PreToolUse",
    "PostToolUse",
    "PostToolUseFailure",
    "Stop",
    "agentStop",
    "SessionEnd",
    "notification",
    "sessionStart",
];
const DEVIN_HOOK_INSTALL_NAME: &str = if cfg!(windows) {
    "trailboss-agent-state.ps1"
} else {
    "trailboss-agent-state.sh"
};
const DEVIN_HOOK_ASSET: &str = if cfg!(windows) {
    include_str!("assets/devin/trailboss-agent-state.ps1")
} else {
    include_str!("assets/devin/trailboss-agent-state.sh")
};
const DEVIN_INTEGRATION_VERSION: u32 = 2;
const DEVIN_HOOK_EVENTS: [(&str, &str); 6] = [
    ("SessionStart", "session"),
    ("UserPromptSubmit", "session"),
    ("PreToolUse", "session"),
    ("PostToolUse", "session"),
    ("PermissionRequest", "session"),
    ("Stop", "session"),
];
const DEVIN_REMOVED_LIFECYCLE_HOOK_EVENTS: [(&str, &str); 6] = [
    ("UserPromptSubmit", "working"),
    ("PreToolUse", "working"),
    ("PostToolUse", "working"),
    ("PermissionRequest", "blocked"),
    ("Stop", "idle"),
    ("SessionEnd", "release"),
];
const DROID_HOOK_INSTALL_NAME: &str = if cfg!(windows) {
    "trailboss-agent-state.ps1"
} else {
    "trailboss-agent-state.sh"
};
const DROID_HOOK_ASSET: &str = if cfg!(windows) {
    include_str!("assets/droid/trailboss-agent-state.ps1")
} else {
    include_str!("assets/droid/trailboss-agent-state.sh")
};
const DROID_INTEGRATION_VERSION: u32 = 3;
const DROID_HOOK_EVENTS: [(&str, &str); 1] = [("SessionStart", "session")];
const DROID_REMOVED_LIFECYCLE_HOOK_EVENTS: [(&str, &str); 9] = [
    ("SessionStart", "idle"),
    ("UserPromptSubmit", "working"),
    ("PreToolUse", "working"),
    ("PostToolUse", "working"),
    ("Notification", "blocked"),
    ("Stop", "idle"),
    ("SubagentStop", "working"),
    ("PreCompact", "working"),
    ("SessionEnd", "release"),
];
const OPENCODE_PLUGIN_INSTALL_NAME: &str = "trailboss-agent-state.js";
const OPENCODE_PLUGIN_ASSET: &str = include_str!("assets/opencode/trailboss-agent-state.js");
const OPENCODE_TUI_PLUGIN_INSTALL_NAME: &str = "trailboss-tui-session.js";
const OPENCODE_TUI_PLUGIN_SPEC: &str = "./trailboss-tui-session.js";
const OPENCODE_TUI_PLUGIN_ASSET: &str = include_str!("assets/opencode/trailboss-tui-session.js");
const OPENCODE_V2_TUI_PLUGIN_DIR: &str = "trailboss-opencode";
const OPENCODE_V2_TUI_PLUGIN_SPEC: &str = "./trailboss-opencode";
const OPENCODE_V2_TUI_PLUGIN_ASSET: &str = include_str!("assets/opencode/tui.js");
const OPENCODE_INTEGRATION_VERSION: u32 = 14;
const KILO_PLUGIN_INSTALL_NAME: &str = "trailboss-agent-state.js";
const KILO_PLUGIN_ASSET: &str = include_str!("assets/kilo/trailboss-agent-state.js");
const KILO_INTEGRATION_VERSION: u32 = 5;
const HERMES_PLUGIN_INSTALL_NAME: &str = "trailboss-agent-state";
const HERMES_PLUGIN_MANIFEST_INSTALL_NAME: &str = "plugin.yaml";
const HERMES_PLUGIN_INIT_INSTALL_NAME: &str = "__init__.py";
const HERMES_PLUGIN_MANIFEST_ASSET: &str = include_str!("assets/hermes/plugin.yaml");
const HERMES_PLUGIN_INIT_ASSET: &str = include_str!("assets/hermes/__init__.py");
const HERMES_INTEGRATION_VERSION: u32 = 5;
const QODERCLI_HOOK_INSTALL_NAME: &str = if cfg!(windows) {
    "trailboss-agent-state.ps1"
} else {
    "trailboss-agent-state.sh"
};
const QODERCLI_HOOK_ASSET: &str = if cfg!(windows) {
    include_str!("assets/qodercli/trailboss-agent-state.ps1")
} else {
    include_str!("assets/qodercli/trailboss-agent-state.sh")
};
const QODERCLI_INTEGRATION_VERSION: u32 = 3;
const QODERCLI_HOOK_EVENTS: [(&str, &str); 1] = [("SessionStart", "session")];
const QWEN_HOOK_INSTALL_NAME: &str = if cfg!(windows) {
    "trailboss-agent-session.ps1"
} else {
    "trailboss-agent-session.sh"
};
const QWEN_HOOK_ASSET: &str = if cfg!(windows) {
    include_str!("assets/qwen/trailboss-agent-session.ps1")
} else {
    include_str!("assets/qwen/trailboss-agent-session.sh")
};
const QWEN_INTEGRATION_VERSION: u32 = 1;
const QWEN_HOOK_EVENTS: [(&str, &str); 1] = [("SessionStart", "session")];
const LETTA_HOOK_INSTALL_NAME: &str = if cfg!(windows) {
    "trailboss-agent-session.ps1"
} else {
    "trailboss-agent-session.sh"
};
const LETTA_HOOK_ASSET: &str = if cfg!(windows) {
    include_str!("assets/letta/trailboss-agent-session.ps1")
} else {
    include_str!("assets/letta/trailboss-agent-session.sh")
};
const LETTA_INTEGRATION_VERSION: u32 = 1;
const LETTA_HOOK_TIMEOUT_MS: u64 = 10_000;
const QODERCLI_REMOVED_LIFECYCLE_HOOK_EVENTS: [(&str, &str); 12] = [
    ("SessionStart", "idle"),
    ("UserPromptSubmit", "working"),
    ("PreToolUse", "working"),
    ("PostToolUse", "working"),
    ("PostToolUseFailure", "working"),
    ("SubagentStart", "working"),
    ("SubagentStop", "working"),
    ("PreCompact", "working"),
    ("Notification", "blocked"),
    ("PermissionRequest", "blocked"),
    ("Stop", "idle"),
    ("SessionEnd", "release"),
];
const CURSOR_HOOK_INSTALL_NAME: &str = if cfg!(windows) {
    "trailboss-agent-state.ps1"
} else {
    "trailboss-agent-state.sh"
};
const CURSOR_HOOK_ASSET: &str = if cfg!(windows) {
    include_str!("assets/cursor/trailboss-agent-state.ps1")
} else {
    include_str!("assets/cursor/trailboss-agent-state.sh")
};
const CURSOR_INTEGRATION_VERSION: u32 = 1;
#[cfg(windows)]
const ANTIGRAVITY_CLI_HOOK_INSTALL_NAME: &str = "trailboss-agent-state.ps1";
#[cfg(not(windows))]
const ANTIGRAVITY_CLI_HOOK_INSTALL_NAME: &str = "trailboss-agent-state.sh";
#[cfg(windows)]
const ANTIGRAVITY_CLI_HOOK_ASSET: &str =
    include_str!("assets/antigravity_cli/trailboss-agent-state.ps1");
#[cfg(not(windows))]
const ANTIGRAVITY_CLI_HOOK_ASSET: &str =
    include_str!("assets/antigravity_cli/trailboss-agent-state.sh");
const ANTIGRAVITY_CLI_INTEGRATION_VERSION: u32 = 3;
/// Antigravity CLI keys `hooks.json` by hook name, so every Trailboss entry lives
/// under one Trailboss-owned block that install rewrites and uninstall removes.
const ANTIGRAVITY_CLI_HOOK_BLOCK_NAME: &str = "trailboss";
const ANTIGRAVITY_CLI_HOOK_TIMEOUT_SEC: u64 = 10;
/// `(event, reported action)`. Session-only: `PreInvocation` is the only event
/// we need because it carries `conversationId`. The others cannot express
/// lifecycle safely — Antigravity CLI has no blocked event, `PostInvocation` is
/// skipped on interruption, and `Stop` is end-of-turn rather than process exit.
/// Screen detection owns agent state instead.
///
/// `PreInvocation` takes a flat handler list; only the `PreToolUse`/`PostToolUse`
/// events accept a `matcher`/`hooks` wrapper, and sending one here would
/// invalidate the whole file.
const ANTIGRAVITY_CLI_HOOK_EVENTS: [(&str, &str); 1] = [("PreInvocation", "session")];
const INTEGRATION_VERSION_MARKER: &str = "TRAILBOSS_INTEGRATION_VERSION=";
const MASTRACODE_HOOK_INSTALL_NAME: &str = if cfg!(windows) {
    "trailboss-agent-state.ps1"
} else {
    "trailboss-agent-state.sh"
};
const MASTRACODE_HOOK_ASSET: &str = if cfg!(windows) {
    include_str!("assets/mastracode/trailboss-agent-state.ps1")
} else {
    include_str!("assets/mastracode/trailboss-agent-state.sh")
};
const MASTRACODE_INTEGRATION_VERSION: u32 = 3;
const MASTRACODE_HOOK_TIMEOUT_MS: u64 = 10_000;
const MASTRACODE_REMOVED_HOOK_EVENTS: [(&str, &str); 3] = [
    ("SessionStart", "idle"),
    ("SessionEnd", "release"),
    ("PermissionRequest", "blocked"),
];
const MASTRACODE_HOOK_EVENTS: [(&str, &str); 11] = [
    ("SessionStart", "session"),
    ("UserPromptSubmit", "working"),
    ("AgentStart", "working"),
    ("PreToolUse", "working"),
    ("PermissionRequest", "waiting"),
    ("PermissionResult", "working"),
    ("SubagentStart", "working"),
    ("SubagentEnd", "working"),
    ("Interrupt", "idle"),
    ("AgentEnd", "idle"),
    ("Stop", "idle"),
];
const GROK_HOOK_INSTALL_NAME: &str = if cfg!(windows) {
    "trailboss-agent-state.ps1"
} else {
    "trailboss-agent-state.sh"
};
const GROK_HOOK_CONFIG_INSTALL_NAME: &str = "trailboss.json";
const GROK_HOOK_ASSET: &str = if cfg!(windows) {
    include_str!("assets/grok/trailboss-agent-state.ps1")
} else {
    include_str!("assets/grok/trailboss-agent-state.sh")
};
const GROK_INTEGRATION_VERSION: u32 = 2;

pub(crate) const INSTALL_WARNING_PREFIX: &str = "warning:";

#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;
