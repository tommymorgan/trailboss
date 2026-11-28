//! Shipped plugins answer `--revision`; an outdated one keeps working and the
//! sidebar's last line tells the user to run `trailboss doctor`.
mod support;
use serde_json::json;
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
#[path = "support/console.rs"]
mod console;
use console::Console;
use support::{Core, HOMES};
use trailboss::{core::Core as NativeCore, terminal, Client};
use trailboss_runtime::plugin_revision::{expected_revision, OUTDATED_NOTICE};
use trailboss_runtime::protocol::widgets::Node;

const REPOSITORY: &str = env!("CARGO_MANIFEST_DIR");
/// What `trailboss doctor` prints when it finds nothing to fix.
const HEALTHY: &str = "client and server: ok\nagent reporters: ok\nplugins: ok\n";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Answer {
    Current,
    Error,
    Lower,
}

struct Shipped {
    directory: &'static str,
    plugin_id: &'static str,
    name: &'static str,
    program: &'static str,
}

const SHIPPED: [Shipped; 4] = [
    Shipped {
        directory: "agent-tree",
        plugin_id: "tommymorgan.agent-tree",
        name: "Agent Tree",
        program: "agent-tree",
    },
    Shipped {
        directory: "stock-ui",
        plugin_id: "tommymorgan.stock-ui",
        name: "Stock UI",
        program: "stock-ui",
    },
    Shipped {
        directory: "sidebar-menus",
        plugin_id: "tommymorgan.sidebar-menus",
        name: "Sidebar Menus",
        program: "sidebar-menus",
    },
    Shipped {
        directory: "command-palette",
        plugin_id: "tommymorgan.command-palette",
        name: "Command Palette",
        program: "command-palette",
    },
];

/// The source program each shipped plugin runs, launched without its manifest.
fn source_program(plugin: &Shipped) -> String {
    match plugin.directory {
        "agent-tree" => format!("bun {REPOSITORY}/plugins/agent-tree/agent_tree.ts"),
        "stock-ui" => format!("bun {REPOSITORY}/plugins/agent-tree/stock.ts"),
        "sidebar-menus" => format!("bun {REPOSITORY}/plugins/sidebar-menus/menus.ts"),
        _ => env!("CARGO_BIN_EXE_trailboss-command-palette").to_owned(),
    }
}

/// Writes the program a plugin's manifest launches. A current program is the
/// real source program; a stale one answers `--revision` like an older build
/// and otherwise still runs the real program.
fn write_program(directory: &Path, plugin: &Shipped, answer: Answer) {
    use std::os::unix::fs::PermissionsExt;
    let revision = match answer {
        Answer::Current => String::new(),
        Answer::Error => {
            "for arg; do [ \"$arg\" = --revision ] && { echo 'unknown mode' >&2; exit 1; }; done\n"
                .to_owned()
        }
        Answer::Lower => format!(
            "for arg; do [ \"$arg\" = --revision ] && {{ echo {}; exit 0; }}; done\n",
            expected_revision(plugin.plugin_id).unwrap() - 1
        ),
    };
    let path = directory.join(plugin.program);
    std::fs::write(
        &path,
        format!(
            "#!/bin/sh\n{revision}exec {} \"$@\"\n",
            source_program(plugin)
        ),
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// An install laid out like the package: one directory per shipped plugin,
/// each with a manifest that launches the program beside it.
fn install(root: &Path, answer: impl Fn(&str) -> Answer) -> PathBuf {
    let plugins = root.join("plugins");
    for plugin in &SHIPPED {
        let directory = plugins.join(plugin.directory);
        std::fs::create_dir_all(&directory).unwrap();
        let manifest = std::fs::read_to_string(format!(
            "{REPOSITORY}/plugins/{}/trailboss-plugin.toml",
            plugin.directory
        ))
        .unwrap()
        .replace("\"bun\", \"agent_tree.ts\"", "\"./agent-tree\"")
        .replace("\"bun\", \"../agent-tree/stock.ts\"", "\"./stock-ui\"")
        .replace("\"bun\", \"menus.ts\"", "\"./sidebar-menus\"")
        .replace(
            "\"../../target/debug/trailboss-command-palette\"",
            "\"./command-palette\"",
        );
        std::fs::write(directory.join("trailboss-plugin.toml"), manifest).unwrap();
        write_program(&directory, plugin, answer(plugin.name));
    }
    plugins
}

struct Session {
    core: Core,
    plugins: PathBuf,
    workspace_id: String,
    tab_id: String,
}

impl Session {
    fn start(answer: impl Fn(&str) -> Answer) -> Self {
        Self::start_with(answer, |_| true)
    }
    fn start_with(answer: impl Fn(&str) -> Answer, enabled: impl Fn(&str) -> bool) -> Self {
        let core = Core::new();
        let plugins = install(&core.home, answer);
        Self::link(core, &plugins, enabled)
    }
    /// Links the shipped plugins in `plugins` into `core` after creating the
    /// "work" space with its "build" tab.
    fn link(core: Core, plugins: &Path, enabled: impl Fn(&str) -> bool) -> Self {
        let work = core.request(
            "workspace.create",
            json!({"label":"work", "cwd":core.home, "focus":true}),
        );
        let workspace_id = work["workspace"]["workspace_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let tab_id = work["tab"]["tab_id"].as_str().unwrap().to_owned();
        core.request("tab.rename", json!({"tab_id":tab_id, "label":"build"}));
        for plugin in &SHIPPED {
            core.request(
                "plugin.link",
                json!({"path":plugins.join(plugin.directory), "enabled":enabled(plugin.name)}),
            );
        }
        Self {
            core,
            plugins: plugins.to_owned(),
            workspace_id,
            tab_id,
        }
    }

    /// A freshly attached client's view of the application, once the sidebar
    /// shows the "work" header and the "build" row and `ready` holds.
    /// The sidebar once every shipped plugin's revision probe has had time to answer.
    fn settled_frame(&self) -> Frame {
        self.frame(|_| true);
        std::thread::sleep(Duration::from_secs(4));
        self.frame(|_| true)
    }

    fn frame(&self, ready: impl Fn(&Frame) -> bool) -> Frame {
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut client = self.core.attach();
        loop {
            // The client's read timeout lets an unchanged view be re-checked.
            if let Err(error) = client.receive() {
                assert!(
                    error.to_string().contains("temporarily unavailable"),
                    "{error}"
                );
            }
            let frame = Frame::render(&client, &self.workspace_id, &self.tab_id);
            if frame.shows_work_and_build() && ready(&frame) {
                return frame;
            }
            assert!(
                Instant::now() < deadline,
                "sidebar did not reach the expected state: {:#?}",
                frame.rows
            );
        }
    }

    /// A client that has received the declarations `ready` accepts.
    fn client(&self, ready: impl Fn(&Client) -> bool) -> Client {
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut client = self.core.attach();
        while !ready(&client) {
            if let Err(error) = client.receive() {
                assert!(
                    error.to_string().contains("temporarily unavailable"),
                    "{error}"
                );
            }
            assert!(
                Instant::now() < deadline,
                "client did not receive the expected declarations"
            );
        }
        client
    }

    fn cli(&self, args: &[&str]) -> (i32, String) {
        let mut command = Command::new(support::executable());
        command.args(["--session", &self.core.name]).args(args);
        for key in HOMES {
            command.env(key, &self.core.home);
        }
        for (key, _) in std::env::vars_os().filter(|(key, _)| {
            let name = key.to_string_lossy();
            name.starts_with("TRAILBOSS_") || name.starts_with("HERDR_")
        }) {
            command.env_remove(key);
        }
        command.env("TRAILBOSS_CONFIG_PATH", self.core.home.join("config.toml"));
        let output = command.output().unwrap();
        (
            output.status.code().unwrap(),
            String::from_utf8(output.stdout).unwrap(),
        )
    }
}

const WIDTH: u16 = 80;
const HEIGHT: u16 = 24;
/// The stock composition gives the sidebar one quarter of the width.
const SIDEBAR_WIDTH: usize = WIDTH as usize / 4;
/// The palette's color for the "muted" role.
const MUTED: (u8, u8, u8) = (111, 104, 117);

struct Frame {
    rows: Vec<String>,
    screen: ghostty_vt::Terminal,
}

impl Frame {
    fn render(client: &Client, workspace_id: &str, tab_id: &str) -> Self {
        Self::render_with(client, workspace_id, tab_id, false)
    }
    /// Renders the view, optionally with the command palette opened first.
    fn render_with(client: &Client, workspace_id: &str, tab_id: &str, palette: bool) -> Self {
        let mut screen = ghostty_vt::Terminal::new(WIDTH, HEIGHT, 0).unwrap();
        if let Some(declarations) = client.declarations.as_ref() {
            let mut native = NativeCore::default();
            native.update_session(
                Some(workspace_id.to_owned()),
                Some(tab_id.to_owned()),
                client.primary.is_some(),
            );
            let mut renderer = terminal::FrameRenderer::default();
            if palette {
                assert!(
                    renderer.controls.open_palette(&native, declarations, None),
                    "the command palette did not open"
                );
            }
            let mut bytes = Vec::new();
            renderer
                .draw_frame(
                    &mut bytes,
                    client.primary.as_ref(),
                    declarations,
                    &native,
                    terminal::Rect::viewport(WIDTH, HEIGHT),
                )
                .unwrap();
            screen.write(&bytes);
        }
        let rows = screen
            .screen_text_rows()
            .unwrap()
            .iter()
            .map(|row| {
                row.cells
                    .iter()
                    .map(|cell| {
                        cell.graphemes
                            .first()
                            .and_then(|ch| char::from_u32(*ch))
                            .unwrap_or(' ')
                    })
                    .collect()
            })
            .collect();
        Self { rows, screen }
    }
    fn sidebar(&self) -> Vec<String> {
        self.rows
            .iter()
            .map(|row| row.chars().take(SIDEBAR_WIDTH).collect())
            .collect()
    }
    fn shows_work_and_build(&self) -> bool {
        let sidebar = self.sidebar();
        sidebar.iter().any(|row| row.contains("work"))
            && sidebar.iter().any(|row| row.contains("build"))
    }
    fn last_sidebar_line(&self) -> String {
        self.sidebar().last().unwrap().trim().to_owned()
    }
    fn notice_lines(&self) -> usize {
        self.sidebar()
            .iter()
            .filter(|row| row.trim() == OUTDATED_NOTICE)
            .count()
    }
    fn last_line_color(&self) -> Option<(u8, u8, u8)> {
        let y = usize::from(HEIGHT) - 1;
        let x = self.rows[y].chars().position(|ch| ch == 'r')?;
        let mut state = ghostty_vt::RenderState::new().unwrap();
        state.update(&self.screen).unwrap();
        let mut storage = ghostty_vt::RowIterator::new().unwrap();
        let mut rows = state.populate_row_iterator(&mut storage).unwrap();
        for _ in 0..=y {
            assert!(rows.next());
        }
        let mut cell_storage = ghostty_vt::RowCells::new().unwrap();
        let mut cells = rows.populate_cells(&mut cell_storage).unwrap();
        cells.select(x as u16).unwrap();
        cells
            .fg_color()
            .unwrap()
            .map(|color| (color.r, color.g, color.b))
    }
}

/// The living scenario in features/declarations.feature matches the plan's text.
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
    let living = block(include_str!("../features/declarations.feature"), title);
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

fn assert_flagged(session: &Session, outdated: &[&str]) {
    crossterm::style::force_color_output(true);
    let frame = session.frame(|frame| frame.last_sidebar_line() == OUTDATED_NOTICE);
    assert_eq!(frame.notice_lines(), 1, "{:#?}", frame.rows);
    assert_eq!(frame.last_line_color(), Some(MUTED), "{:#?}", frame.rows);
    let (code, stdout) = session.cli(&["doctor"]);
    let expected: Vec<String> = outdated
        .iter()
        .map(|name| format!("{name} plugin is outdated"))
        .collect();
    let printed: Vec<&str> = stdout.lines().collect();
    for line in &expected {
        assert!(
            printed.contains(&line.as_str()),
            "doctor printed {stdout:?}"
        );
    }
    // Each outdated plugin adds a fix line; the client/server and reporter
    // checks each add their "ok" line.
    assert_eq!(
        printed.len(),
        expected.len() * 2 + 2,
        "doctor printed {stdout:?}"
    );
    assert_eq!(code, 1, "doctor printed {stdout:?}");
    let (code, stdout) = session.cli(&["plugin", "list"]);
    assert_eq!(code, 0, "{stdout}");
    for plugin in &SHIPPED {
        let line = stdout
            .lines()
            .find(|line| line.contains(&format!("{} ({})", plugin.plugin_id, plugin.name)))
            .unwrap_or_else(|| panic!("plugin list omitted {}: {stdout}", plugin.name));
        assert_eq!(
            line.contains("outdated"),
            outdated.contains(&plugin.name),
            "{line}"
        );
    }
}

#[test]
fn outdated_shipped_plugin_still_works_and_is_flagged() {
    for (outdated, answer) in [
        ("Agent Tree", Answer::Error),
        ("Agent Tree", Answer::Lower),
        ("Stock UI", Answer::Error),
        ("Sidebar Menus", Answer::Error),
        ("Command Palette", Answer::Error),
    ] {
        let session = Session::start(|name| {
            if name == outdated {
                answer
            } else {
                Answer::Current
            }
        });
        assert_flagged(&session, &[outdated]);
    }
    assert_living("OutdatedShippedPluginStillWorksAndIsFlagged");
}

#[test]
fn outdated_command_palette_still_opens() {
    let session = Session::start(|name| {
        if name == "Command Palette" {
            Answer::Error
        } else {
            Answer::Current
        }
    });
    session.frame(|frame| frame.last_sidebar_line() == OUTDATED_NOTICE);
    let client = session.client(|client| {
        client.declarations.as_ref().is_some_and(|declarations| {
            declarations.iter().any(|(owner, declaration)| {
                owner == "tommymorgan.command-palette"
                    && declaration
                        .fragments
                        .iter()
                        .any(|fragment| fragment.name == "command-palette")
            })
        })
    });
    let frame = Frame::render_with(&client, &session.workspace_id, &session.tab_id, true);
    for command in ["New space", "New tab"] {
        assert!(
            frame.rows.iter().any(|row| row.contains(command)),
            "the palette did not list {command}: {:#?}",
            frame.rows
        );
    }
    assert_living("OutdatedCommandPaletteStillOpens");
}

#[test]
fn several_outdated_plugins_are_each_named() {
    let session = Session::start(|name| {
        if matches!(name, "Agent Tree" | "Sidebar Menus") {
            Answer::Error
        } else {
            Answer::Current
        }
    });
    assert_flagged(&session, &["Agent Tree", "Sidebar Menus"]);
    let client = session.client(|client| client.declarations.is_some());
    let notices = trailboss::sidebar::rows(client.declarations.as_ref().unwrap())
        .filter(|(_, row)| {
            matches!(row, Node::Row { children, .. } if children.iter().any(|child| {
                matches!(child, Node::Label { text, .. } if text == OUTDATED_NOTICE)
            }))
        })
        .count();
    assert_eq!(notices, 1, "Core declared the notice {notices} times");
    assert_living("SeveralOutdatedPluginsAreEachNamed");
}

/// A copy, in `root/plugins`, of the shipped plugins scripts/build-plugins
/// assembles. The script runs once per test binary because it also installs
/// into the plugin source directories and builds into target/.
fn build_plugins(root: &Path) -> PathBuf {
    static BUILT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    let built = BUILT.get_or_init(|| {
        let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join("built-plugins");
        let _ = std::fs::remove_dir_all(&out);
        let status = Command::new(format!("{REPOSITORY}/scripts/build-plugins"))
            .arg("--out")
            .arg(&out)
            .stdout(Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "scripts/build-plugins failed: {status}");
        out
    });
    let out = root.join("plugins");
    copy_tree(built, &out);
    out
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

fn without_core_notice(client: &Client) -> trailboss::sidebar::Declarations {
    client
        .declarations
        .clone()
        .unwrap()
        .into_iter()
        .filter(|(owner, declaration)| owner != "trailboss.core" || declaration.zones.is_empty())
        .collect()
}

#[test]
fn current_shipped_plugins_show_no_warning() {
    let core = Core::new();
    let plugins = build_plugins(&core.home);
    let session = Session::link(core, &plugins, |_| true);
    let frame = session.settled_frame();
    assert_eq!(frame.notice_lines(), 0, "{:#?}", frame.rows);
    assert_ne!(frame.last_sidebar_line(), OUTDATED_NOTICE);
    let client = session.client(|client| client.declarations.is_some());
    let footer = client
        .declarations
        .as_ref()
        .unwrap()
        .iter()
        .find(|(owner, _)| owner == "tommymorgan.agent-tree")
        .and_then(|(_, declaration)| {
            declaration.zones.iter().find(|placement| {
                placement.zone == trailboss_runtime::protocol::widgets::Zone::Footer
            })
        })
        .expect("the agent tree's footer controls are missing");
    assert!(
        format!("{:?}", footer.tree).contains("sidebar.session-menu"),
        "the footer lost its session menu: {footer:?}"
    );
    let mut declarations = without_core_notice(&client);
    declarations.sort_by(|a, b| a.0.cmp(&b.0));
    let mut published = client.declarations.clone().unwrap();
    published.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(published, declarations, "Core added sidebar content");
    assert_living("CurrentShippedPluginsShowNoWarning");
}

#[test]
fn disabled_plugin_is_not_called_outdated() {
    let stale_menus = |name: &str| {
        if name == "Sidebar Menus" {
            Answer::Error
        } else {
            Answer::Current
        }
    };
    let session = Session::start_with(stale_menus, |name| name != "Sidebar Menus");
    let frame = session.settled_frame();
    assert_eq!(frame.notice_lines(), 0, "{:#?}", frame.rows);
    // A plugin disabled while it is flagged stops being called outdated.
    let session = Session::start(stale_menus);
    session.frame(|frame| frame.last_sidebar_line() == OUTDATED_NOTICE);
    session.core.request(
        "plugin.disable",
        json!({"plugin_id":"tommymorgan.sidebar-menus"}),
    );
    session.frame(|frame| frame.notice_lines() == 0);
    assert_living("DisabledPluginIsNotCalledOutdated");
}

#[test]
fn warning_clears_when_the_only_stale_plugin_is_replaced() {
    let mut session = Session::start(|name| {
        if name == "Agent Tree" {
            Answer::Error
        } else {
            Answer::Current
        }
    });
    session.frame(|frame| frame.last_sidebar_line() == OUTDATED_NOTICE);
    let panes = |session: &Session| {
        session.core.request("session.snapshot", json!({}))["snapshot"]["panes"].clone()
    };
    let boot = session.client(|client| !client.boot_id.is_empty()).boot_id;
    assert!(!boot.is_empty());
    let before = panes(&session);
    let agent_tree = session.plugins.join("agent-tree");
    write_program(&agent_tree, &SHIPPED[0], Answer::Current);
    // Linking the same directory again restarts its declaration stream.
    session
        .core
        .request("plugin.link", json!({"path":agent_tree, "enabled":true}));
    session.frame(|frame| frame.notice_lines() == 0);
    assert!(
        session.core.child.try_wait().unwrap().is_none(),
        "Core exited"
    );
    assert_eq!(
        session.client(|client| !client.boot_id.is_empty()).boot_id,
        boot,
        "Core restarted"
    );
    assert_eq!(panes(&session), before, "panes changed");
    assert_living("WarningClearsWhenTheOnlyStalePluginIsReplaced");
}

/// A copy of the retained older Trailboss executable named by
/// TRAILBOSS_TEST_RETAINED_BASELINE, placed in `directory`.
fn retained_baseline(directory: &Path) -> PathBuf {
    let retained =
        PathBuf::from(std::env::var_os("TRAILBOSS_TEST_RETAINED_BASELINE").expect(
            "set TRAILBOSS_TEST_RETAINED_BASELINE to a retained older Trailboss executable",
        ));
    assert!(
        retained.is_absolute(),
        "the retained executable must be an absolute path"
    );
    std::fs::create_dir_all(directory).unwrap();
    let copy = directory.join("trailboss");
    std::fs::copy(&retained, &copy).unwrap();
    copy
}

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

#[test]
#[ignore = "requires TRAILBOSS_TEST_RETAINED_BASELINE, a retained older Trailboss executable"]
fn new_plugin_runs_under_an_older_core() {
    let (home, name) = owned_home("older-core");
    let older = retained_baseline(&home.join("retained"));
    let core = Core::launch_with_executable(home, name, older, true);
    let plugins = build_plugins(&core.home);
    let session = Session::link(core, &plugins, |name| name == "Agent Tree");
    let frame = session.frame(|_| true);
    assert!(frame.shows_work_and_build(), "{:#?}", frame.rows);
    assert_living("NewPluginRunsUnderAnOlderCore");
}

#[test]
#[ignore = "requires TRAILBOSS_TEST_RETAINED_BASELINE, a retained older Trailboss executable"]
fn older_remote_client_still_draws_the_sidebar() {
    let core = Core::new();
    // The older client links the shipped plugins beside its executable, so
    // they are the ones this Core already runs.
    let retained = core.home.join("retained");
    let plugins = install(&retained, |name| {
        if name == "Agent Tree" {
            Answer::Error
        } else {
            Answer::Current
        }
    });
    let older = retained_baseline(&retained);
    let session = Session::link(core, &plugins, |_| true);
    let (code, stdout) = session.cli(&["doctor"]);
    assert_eq!(
        (code, stdout.lines().take(3).collect::<Vec<_>>()),
        (
            1,
            vec![
                "client and server: ok",
                "agent reporters: ok",
                "Agent Tree plugin is outdated"
            ]
        ),
        "doctor printed {stdout:?}"
    );
    let mut command = portable_pty::CommandBuilder::new(older);
    command.args(["--session", &session.core.name]);
    for key in HOMES {
        command.env(key, &session.core.home);
    }
    for (key, _) in std::env::vars_os().filter(|(key, _)| {
        let name = key.to_string_lossy();
        name.starts_with("TRAILBOSS_") || name.starts_with("HERDR_")
    }) {
        command.env_remove(key);
    }
    command.env(
        "TRAILBOSS_CONFIG_PATH",
        session.core.home.join("config.toml"),
    );
    command.env("TERM", "xterm-256color");
    command.env("SHELL", "/bin/sh");
    for key in ["NO_COLOR", "DISPLAY", "WAYLAND_DISPLAY", "XAUTHORITY"] {
        command.env_remove(key);
    }
    let mut console = Console::from_command(command);
    let rows = console.wait(|rows| {
        let sidebar: Vec<String> = rows
            .iter()
            .map(|row| row.chars().take(SIDEBAR_WIDTH).collect())
            .collect();
        sidebar.iter().any(|row| row.contains("work"))
            && sidebar.iter().any(|row| row.contains("build"))
    });
    eprintln!(
        "older client last line: {:?}",
        rows.last().map(|row| row.trim())
    );
    // The older client still drives the focused pane.
    console.text("echo older-client-input\r");
    console.wait(|rows| {
        rows.iter()
            .filter(|row| row.contains("older-client-input"))
            .count()
            >= 2
    });
    assert_living("OlderRemoteClientStillDrawsTheSidebar");
}

/// An installed executable with the plugins from scripts/build-plugins
/// beside it, run with Bun removed from PATH. Dropping it stops its Core.
struct Installed {
    home: PathBuf,
    name: String,
    executable: PathBuf,
    path: std::ffi::OsString,
}

impl Installed {
    fn command(&self) -> portable_pty::CommandBuilder {
        let mut command = portable_pty::CommandBuilder::new(&self.executable);
        command.args(["--session", &self.name]);
        for key in HOMES {
            command.env(key, &self.home);
        }
        for (key, _) in std::env::vars_os().filter(|(key, _)| {
            let name = key.to_string_lossy();
            name.starts_with("TRAILBOSS_") || name.starts_with("HERDR_")
        }) {
            command.env_remove(key);
        }
        command.env("TRAILBOSS_CONFIG_PATH", self.home.join("config.toml"));
        command.env("TRAILBOSS_STARTUP_CWD", &self.home);
        command.env("PATH", &self.path);
        command.env("TERM", "xterm-256color");
        command.env("SHELL", "/bin/sh");
        for key in ["NO_COLOR", "DISPLAY", "WAYLAND_DISPLAY", "XAUTHORITY"] {
            command.env_remove(key);
        }
        command
    }
    fn cli(&self, args: &[&str]) -> (i32, String) {
        let mut command = Command::new(&self.executable);
        command.args(["--session", &self.name]).args(args);
        for key in HOMES {
            command.env(key, &self.home);
        }
        for (key, _) in std::env::vars_os().filter(|(key, _)| {
            let name = key.to_string_lossy();
            name.starts_with("TRAILBOSS_") || name.starts_with("HERDR_")
        }) {
            command.env_remove(key);
        }
        command
            .env("TRAILBOSS_CONFIG_PATH", self.home.join("config.toml"))
            .env("PATH", &self.path);
        let output = command.output().unwrap();
        (
            output.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&output.stdout).into_owned(),
        )
    }
}

impl Drop for Installed {
    fn drop(&mut self) {
        let _ = self.cli(&["server", "stop"]);
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

#[test]
fn build_plugins_assembles_a_usable_install() {
    let (home, name) = owned_home("built-install");
    let bin = home.join("install");
    let plugins = build_plugins(&bin);
    let path = std::env::join_paths(
        std::env::split_paths(&std::env::var_os("PATH").unwrap())
            .filter(|directory| !directory.join("bun").exists()),
    )
    .unwrap();
    for plugin in &SHIPPED {
        let directory = plugins.join(plugin.directory);
        let manifest = std::fs::read_to_string(directory.join("trailboss-plugin.toml")).unwrap();
        // The UI command's program: the first quoted word after `[[ui]]`.
        let program = manifest
            .split("[[ui]]")
            .nth(1)
            .and_then(|ui| ui.split("command = [\"").nth(1))
            .and_then(|command| command.split('"').next())
            .unwrap_or_else(|| panic!("{} has no UI command", plugin.name));
        assert_ne!(program, "bun", "{} launches Bun", plugin.name);
        let program = directory.join(program).canonicalize().unwrap();
        assert!(
            program.starts_with(plugins.canonicalize().unwrap()),
            "{} launches {program:?} outside the install",
            plugin.name
        );
        let output = Command::new(&program)
            .arg("--revision")
            .env("PATH", &path)
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).trim(),
            expected_revision(plugin.plugin_id).unwrap().to_string(),
            "{} program {program:?}",
            plugin.name
        );
    }
    let executable = bin.join("trailboss");
    std::fs::copy(support::executable(), &executable).unwrap();
    let installed = Installed {
        home,
        name,
        executable,
        path,
    };
    let mut console = Console::from_command(installed.command());
    console.wait(|rows| {
        rows.iter().any(|row| {
            row.chars()
                .take(SIDEBAR_WIDTH)
                .collect::<String>()
                .contains('○')
        })
    });
    console.text("\x1bOP");
    console.wait(|rows| rows.iter().any(|row| row.contains("New space")));
    let (code, stdout) = installed.cli(&["plugin", "list", "--json"]);
    assert_eq!(code, 0, "{stdout}");
    let listed: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    let roots: Vec<_> = listed["result"]["plugins"]
        .as_array()
        .unwrap()
        .iter()
        .map(|plugin| plugin["plugin_root"].as_str().unwrap().to_owned())
        .collect();
    // The client links Agent Tree only once it is registered, as in the package.
    assert_eq!(roots.len(), 3, "{roots:?}");
    for root in &roots {
        assert!(
            Path::new(root).starts_with(plugins.canonicalize().unwrap()),
            "{root} is not from the built install"
        );
    }
    let agent_tree = plugins.join("agent-tree");
    let (code, stdout) = installed.cli(&["plugin", "link", agent_tree.to_str().unwrap()]);
    assert_eq!(code, 0, "{stdout}");
    // Every linked program answers its revision with Bun off PATH.
    let (code, stdout) = installed.cli(&["doctor"]);
    assert_eq!((code, stdout.as_str()), (0, HEALTHY));
    drop(console);
    assert_living("BuildPluginsAssemblesAUsableInstall");
}

/// Links a stand-in for the Stock UI plugin into `core`: `ui` holds its
/// `[[ui]]` tables and `programs` the shell scripts they launch.
fn link_stand_in(core: &Core, ui: &str, programs: &[(&str, &str)]) {
    use std::os::unix::fs::PermissionsExt;
    let directory = core.home.join("stand-in");
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("trailboss-plugin.toml"),
        format!(
            "id = \"tommymorgan.stock-ui\"\nname = \"Stock UI\"\nversion = \"0.1.0\"\n\
             min_herdr_version = \"0.9.0\"\nplatforms = [\"linux\", \"macos\"]\n\n{ui}"
        ),
    )
    .unwrap();
    for (program, script) in programs {
        let path = directory.join(program);
        std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    core.request("plugin.link", json!({"path":directory, "enabled":true}));
}

/// Runs `trailboss doctor` against `core` and reports its exit code, stdout
/// and how long it took.
fn doctor(core: &Core) -> (i32, String, Duration) {
    let mut command = Command::new(support::executable());
    command.args(["--session", &core.name, "doctor"]);
    for key in HOMES {
        command.env(key, &core.home);
    }
    for (key, _) in std::env::vars_os().filter(|(key, _)| {
        let name = key.to_string_lossy();
        name.starts_with("TRAILBOSS_") || name.starts_with("HERDR_")
    }) {
        command.env_remove(key);
    }
    command.env("TRAILBOSS_CONFIG_PATH", core.home.join("config.toml"));
    let started = Instant::now();
    let output = command.output().unwrap();
    (
        output.status.code().unwrap(),
        String::from_utf8(output.stdout).unwrap(),
        started.elapsed(),
    )
}

#[test]
fn revision_probe_stops_waiting_when_a_descendant_holds_stdout() {
    let core = Core::new();
    link_stand_in(
        &core,
        "[[ui]]\nid = \"application\"\nsurface = \"sidebar\"\ncommand = [\"./held\"]\nstream = true\n",
        &[(
            "held",
            "[ \"$1\" = --revision ] && { sleep 20 & exit 0; }\nexec sleep 600",
        )],
    );
    let (code, stdout, took) = doctor(&core);
    assert_eq!(
        (code, stdout.lines().take(3).collect::<Vec<_>>()),
        (
            1,
            vec![
                "client and server: ok",
                "agent reporters: ok",
                "Stock UI plugin is outdated"
            ]
        ),
        "doctor printed {stdout:?}"
    );
    assert!(took < Duration::from_secs(8), "doctor took {took:?}");
}

#[test]
fn revision_probe_uses_the_stream_entry_core_starts() {
    let current = (
        "current",
        "[ \"$1\" = --revision ] && { echo 1; exit 0; }\nexec sleep 600",
    );
    let failing = ("failing", "exit 1");
    let stream = "[[ui]]\nid = \"application\"\nsurface = \"sidebar\"\ncommand = [\"./current\"]\nstream = true\n";
    for first in [
        "[[ui]]\nid = \"a-excluded\"\nsurface = \"sidebar\"\ncommand = [\"./failing\"]\nstream = true\nplatforms = [\"macos\"]\n",
        "[[ui]]\nid = \"a-refreshed\"\nsurface = \"sidebar\"\ncommand = [\"./failing\"]\n",
    ] {
        let core = Core::new();
        link_stand_in(&core, &format!("{first}\n{stream}"), &[current, failing]);
        let (code, stdout, _) = doctor(&core);
        assert_eq!((code, stdout.as_str()), (0, HEALTHY), "first entry: {first}");
    }
}
