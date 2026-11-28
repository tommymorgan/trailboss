//! Revision check for the plugins Trailboss ships.
//!
//! Each shipped plugin prints a revision integer when its program is run with
//! `--revision`. Core compares that answer with the revision it was built
//! with. The revision travels outside the `widget_tree` declaration so that
//! older Cores and clients keep accepting newer plugins.
use std::io::Read;
use std::process::Stdio;
use std::time::{Duration, Instant};

use crate::api::schema::InstalledPluginInfo;

/// Revision each shipped plugin answers. Raise a plugin's number whenever its
/// output changes in a way a user can see.
pub const SHIPPED_PLUGIN_REVISIONS: [(&str, u32); 4] = [
    ("tommymorgan.agent-tree", 1),
    ("tommymorgan.stock-ui", 1),
    ("tommymorgan.sidebar-menus", 1),
    ("tommymorgan.command-palette", 1),
];

/// Text Core shows at the bottom of the sidebar while a shipped plugin is outdated.
pub const OUTDATED_NOTICE: &str = "run trailboss doctor";

const PROBE_TIME_LIMIT: Duration = Duration::from_secs(3);
const PROBE_OUTPUT_MAX_BYTES: u64 = 64;

pub fn expected_revision(plugin_id: &str) -> Option<u32> {
    SHIPPED_PLUGIN_REVISIONS
        .iter()
        .find(|(id, _)| *id == plugin_id)
        .map(|(_, revision)| *revision)
}

/// Whether an enabled shipped plugin answers `--revision` with less than the
/// expected revision. An error exit, a timeout or a non-integer answer counts
/// as outdated. Disabled and third-party plugins are never probed.
pub(crate) fn is_outdated(plugin: &InstalledPluginInfo) -> bool {
    if !plugin.enabled {
        return false;
    }
    let Some(expected) = expected_revision(&plugin.plugin_id) else {
        return false;
    };
    probe(plugin).is_none_or(|revision| revision < expected)
}

/// The program of the plugin's first sidebar UI command, with its trailing
/// mode flags (such as `--watch`) replaced by `--revision`.
fn probe_command(plugin: &InstalledPluginInfo) -> Option<std::process::Command> {
    let command = plugin.ui.iter().find_map(|entry| entry.command.as_ref())?;
    let (program, args) = command.split_first()?;
    let mut args: Vec<String> = args.to_vec();
    while args.last().is_some_and(|arg| arg.starts_with("--")) {
        args.pop();
    }
    args.push("--revision".to_owned());
    let mut probe = crate::plugin_command::command_for_argv_in_dir(
        program,
        &args,
        std::path::Path::new(&plugin.plugin_root),
    );
    // An older plugin ignores `--revision` and may start streaming. Give it
    // no session to reach, so it fails quickly instead of attaching to one.
    probe.env_clear();
    for key in ["PATH", "HOME", "TMPDIR", "LANG"] {
        if let Some(value) = std::env::var_os(key) {
            probe.env(key, value);
        }
    }
    probe
        .env("XDG_RUNTIME_DIR", "/nonexistent/trailboss-revision-probe")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    Some(probe)
}

fn probe(plugin: &InstalledPluginInfo) -> Option<u32> {
    let mut child = probe_command(plugin)?.spawn().ok()?;
    let deadline = Instant::now() + PROBE_TIME_LIMIT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    let mut output = String::new();
    child
        .stdout
        .take()?
        .take(PROBE_OUTPUT_MAX_BYTES)
        .read_to_string(&mut output)
        .ok()?;
    if !status.success() {
        return None;
    }
    output.trim().parse().ok()
}
