//! `trailboss doctor` reports a server that is a different build, outdated
//! agent reporters and outdated shipped plugins, each with its fix.
mod support;
use serde_json::json;
use std::{
    path::{Path, PathBuf},
    process::Command,
};
use support::{Core, HOMES};

const REPOSITORY: &str = env!("CARGO_MANIFEST_DIR");
const SHIPPED_DIRECTORIES: [&str; 4] =
    ["agent-tree", "stock-ui", "sidebar-menus", "command-palette"];

/// Runs `trailboss doctor` for `session` with `home` as every home and state
/// directory, so the real agent configuration is never read.
fn doctor(home: &Path, session: &str) -> (i32, String) {
    let mut command = Command::new(support::executable());
    command.args(["--session", session, "doctor"]);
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
    for key in HOMES {
        command.env(key, home);
    }
    command.env("TRAILBOSS_CONFIG_PATH", home.join("config.toml"));
    let output = command.output().unwrap();
    (
        output.status.code().unwrap(),
        String::from_utf8(output.stdout).unwrap(),
    )
}

fn link_shipped_sources(core: &Core) {
    for directory in SHIPPED_DIRECTORIES {
        core.request(
            "plugin.link",
            json!({"path":PathBuf::from(REPOSITORY).join("plugins").join(directory), "enabled":true}),
        );
    }
}

/// The living scenario in features/doctor.feature matches the plan's text.
fn assert_living(title: &str) {
    fn block(source: &str, title: &str) -> Vec<String> {
        let mut lines = source.lines().skip_while(|line| {
            !(line.trim().starts_with("Scenario") && line.trim().ends_with(&format!(": {title}")))
        });
        let mut block: Vec<String> = lines
            .next()
            .map(|line| line.trim().to_owned())
            .into_iter()
            .collect();
        block.extend(
            lines
                .take_while(|line| {
                    !line.trim().starts_with("Scenario")
                        && !line.starts_with("<!--")
                        && !line.starts_with('#')
                })
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_owned),
        );
        block
    }
    let living = block(include_str!("../features/doctor.feature"), title);
    assert!(!living.is_empty(), "living scenario missing: {title}");
    assert_eq!(
        living,
        block(
            include_str!("../plans/2026-11-28-sidebar-status-dots.md"),
            title
        ),
        "living scenario drifted from the plan"
    );
}

#[test]
fn healthy_install_reports_nothing_to_fix() {
    let core = Core::new();
    link_shipped_sources(&core);
    // A client of this build attaches, so the session is a running one.
    let client = core.attach();
    let (code, stdout) = doctor(&core.home, &core.name);
    drop(client);
    assert_eq!(
        (code, stdout.as_str()),
        (
            0,
            "client and server: ok\nagent reporters: ok\nplugins: ok\n"
        )
    );
    assert_living("HealthyInstallReportsNothingToFix");
}

/// Installs the Pi reporter asset under `home`, marked one version behind.
fn install_pi_reporter_one_version_behind(home: &Path) {
    let asset = include_str!(
        "../crates/trailboss-runtime/src/integration/assets/pi/trailboss-agent-state.ts"
    );
    let marker = "TRAILBOSS_INTEGRATION_VERSION=";
    let line = asset.lines().find(|line| line.contains(marker)).unwrap();
    let version: u32 = line.split(marker).nth(1).unwrap().trim().parse().unwrap();
    let behind = asset.replace(
        &format!("{marker}{version}"),
        &format!("{marker}{}", version - 1),
    );
    let extensions = home.join(".pi/agent/extensions");
    std::fs::create_dir_all(&extensions).unwrap();
    std::fs::write(extensions.join("trailboss-agent-state.ts"), behind).unwrap();
}

#[test]
fn outdated_reporter_is_named_with_its_fix() {
    let core = Core::new();
    install_pi_reporter_one_version_behind(&core.home);
    let (code, stdout) = doctor(&core.home, &core.name);
    assert_eq!(
        (code, stdout.as_str()),
        (
            1,
            "client and server: ok\n\
             Pi reporter is outdated\n\
             fix: trailboss integration install pi\n\
             running Pi agents load the new reporter only after they restart\n\
             plugins: ok\n"
        )
    );
    assert_living("OutdatedReporterIsNamedWithItsFix");
}
