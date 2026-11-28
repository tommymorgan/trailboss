use std::process::Command;

/// Removes inherited Trailboss, Herdr and agent configuration variables, so
/// `trailboss doctor` never reads the real agent configuration directories.
pub fn remove_inherited_agent_environment(command: &mut Command) {
    for (key, _) in std::env::vars_os().filter(|(key, _)| {
        let name = key.to_string_lossy();
        name.starts_with("TRAILBOSS_")
            || name.starts_with("HERDR_")
            || name.starts_with("PI_")
            || matches!(
                name.as_ref(),
                "CLAUDE_CONFIG_DIR"
                    | "CODEX_HOME"
                    | "KIMI_CODE_HOME"
                    | "COPILOT_HOME"
                    | "QODER_CONFIG_DIR"
                    | "QWEN_HOME"
                    | "CURSOR_CONFIG_DIR"
                    | "ANTIGRAVITY_CLI_CONFIG_DIR"
                    | "GROK_CONFIG_DIR"
                    | "GROK_HOME"
                    | "HERMES_HOME"
            )
    }) {
        command.env_remove(key);
    }
}
