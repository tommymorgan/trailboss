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

/// A fresh home directory and session name; the Core launched on it removes it.
fn owned_home(prefix: &str) -> (PathBuf, String) {
    let name = format!(
        "{prefix}-{:x}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let home = std::env::temp_dir().join(&name);
    std::fs::create_dir_all(&home).unwrap();
    (home, name)
}

/// A copy of this build's executable with bytes appended: it runs and
/// reports the same version string, but it is a different build.
fn different_build(directory: &Path) -> PathBuf {
    use std::io::Write;
    std::fs::create_dir_all(directory).unwrap();
    let copy = directory.join("trailboss");
    std::fs::copy(support::executable(), &copy).unwrap();
    std::fs::OpenOptions::new()
        .append(true)
        .open(&copy)
        .unwrap()
        .write_all(b"different build")
        .unwrap();
    copy
}

#[test]
fn different_server_build_is_reported_with_its_fix() {
    let (home, name) = owned_home("other-build");
    let server = different_build(&home.join("bin"));
    let core = Core::launch_with_executable(home, name, server, true);
    let (code, stdout) = doctor(&core.home, &core.name);
    assert_eq!(
        (code, stdout.as_str()),
        (
            1,
            "server and this program are different builds\n\
             fix: trailboss server live-handoff\n\
             agent reporters: ok\n\
             plugins: ok\n"
        )
    );
    assert_living("DifferentServerBuildIsReportedWithItsFix");
}

#[test]
#[ignore = "requires TRAILBOSS_TEST_RETAINED_BASELINE, a retained older Trailboss executable"]
fn server_without_build_identity_falls_back_to_version() {
    let retained =
        PathBuf::from(std::env::var_os("TRAILBOSS_TEST_RETAINED_BASELINE").expect(
            "set TRAILBOSS_TEST_RETAINED_BASELINE to a retained older Trailboss executable",
        ));
    let (home, name) = owned_home("no-identity");
    let bin = home.join("retained");
    std::fs::create_dir_all(&bin).unwrap();
    let server = bin.join("trailboss");
    std::fs::copy(&retained, &server).unwrap();
    let core = Core::launch_with_executable(home, name, server, true);
    let (code, stdout) = doctor(&core.home, &core.name);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines.first().copied(),
        Some("server build could not be identified; compared version strings only"),
        "doctor printed {stdout:?}"
    );
    assert!(
        matches!(
            lines.get(1).copied(),
            Some("client and server: ok" | "server and this program are different versions")
        ),
        "doctor printed {stdout:?}"
    );
    assert!(matches!(code, 0 | 1), "doctor exited {code}: {stdout:?}");
    assert_living("ServerWithoutBuildIdentityFallsBackToVersion");
}

#[test]
fn outdated_plugin_is_named_with_its_fix() {
    use std::os::unix::fs::PermissionsExt;
    let core = Core::new();
    let directory = core.home.join("plugins").join("sidebar-menus");
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("trailboss-plugin.toml"),
        "id = \"tommymorgan.sidebar-menus\"\nname = \"Sidebar Menus\"\nversion = \"0.1.0\"\n\
         min_herdr_version = \"0.9.0\"\nplatforms = [\"linux\", \"macos\"]\n\n\
         [[ui]]\nid = \"menus\"\nsurface = \"sidebar\"\ncommand = [\"./sidebar-menus\"]\nstream = true\n",
    )
    .unwrap();
    let program = directory.join("sidebar-menus");
    std::fs::write(&program, "#!/bin/sh\necho 'unknown mode' >&2\nexit 1\n").unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    core.request("plugin.link", json!({"path":directory, "enabled":true}));
    let listed = core.request("plugin.list", json!({}));
    let root = listed["plugins"][0]["plugin_root"]
        .as_str()
        .unwrap_or_else(|| panic!("{listed}"))
        .to_owned();
    let (code, stdout) = doctor(&core.home, &core.name);
    let lines: Vec<&str> = stdout.lines().collect();
    let named = lines
        .iter()
        .position(|line| *line == "Sidebar Menus plugin is outdated")
        .unwrap_or_else(|| panic!("doctor printed {stdout:?}"));
    let fix = lines.get(named + 1).copied().unwrap_or_default();
    assert!(
        fix.starts_with("fix: ") && fix.contains(&root) && fix.contains("scripts/build-plugins"),
        "doctor printed {stdout:?}"
    );
    assert_eq!(code, 1, "doctor printed {stdout:?}");
    assert_living("OutdatedPluginIsNamedWithItsFix");
}

#[test]
fn doctor_without_a_server_still_checks_reporters() {
    let (home, name) = owned_home("no-server");
    install_pi_reporter_one_version_behind(&home);
    let (code, stdout) = doctor(&home, &name);
    let _ = std::fs::remove_dir_all(&home);
    assert_eq!(
        (code, stdout.as_str()),
        (
            1,
            "server is not running; plugins were not checked\n\
             Pi reporter is outdated\n\
             fix: trailboss integration install pi\n\
             running Pi agents load the new reporter only after they restart\n"
        )
    );
    assert_living("DoctorWithoutAServerStillChecksReporters");
}
