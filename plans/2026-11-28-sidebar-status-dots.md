# Feature: Sidebar status dots that mean one thing each

**Created**: 2026-11-28
**Goal**: Tommy can read each sidebar dot as exactly one state, and sees when a shipped plugin is older than Trailboss.
> Plan home: repository
> Target repository: git@github.com:tommymorgan/trailboss.git
> Source PRD: none; direct request from Tommy (2026-11-25 and 2026-11-28). No coverage ledger: no PRD acceptance criteria exist.
> Context: docs/adr/0009-wait-reason-dots-and-plugin-revision.md; docs/adr/0008-pi-background-run-wait-state.md; README.md "Ordinary CLI command status"
> Source base: b21860e469ccf50ec33944806d004dd73a1d6011
> Review: independent plan review 2026-11-28 (oracle) found one blocking and five important issues; this revision addresses all of them.

Decisions Tommy made in the planning conversation:
- Background waits show blue again. Violet means he is needed: question, approval or command input.
- The orange `?` is removed; a question is a violet dot.
- An older plugin keeps working and Trailboss warns that it needs an update. Nothing blocks an install.
- The warning is one muted line at the bottom of the sidebar. It covers all four shipped plugins.
- Trailboss gets a read-only `doctor` command.

Non-goals:
- Detecting running agents that still use an old reporter (reporters do not send their version to Trailboss).
- The built-in fallback sidebar drawn when no plugin supplies rows, the Symbols indicator style, the phone view, navigator filters, aggregation order, `trailboss wait` and restart-idle. They keep today's behavior, in which every wait is one state.
- Reporters other than Pi. OMP approvals already report waiting.
- Stalled-background-job detection, toast notifications, Repeater.

## Slice 1: A stale shipped plugin keeps working and Trailboss says so

**Tracer bullet**: A Core started with the 2026-10-27 compiled Agent Tree plugin still shows its tabs, the sidebar's last line reads `run trailboss doctor`, and `trailboss doctor` names Agent Tree as outdated.
**Touches**: a `--revision` mode in plugins/agent-tree (agent_tree.ts, stock.ts), plugins/sidebar-menus and src/bin/command-palette.rs; a revision probe and per-plugin expected revisions in app/api/plugins; the existing footer rows sent to clients; `trailboss plugin list`; a new `doctor` CLI command; the server status response (build identity); scripts/build-plugins (new); tests/agent_tree.rs; docs/runtime-provenance.md; features/declarations.feature; features/doctor.feature (new).
**Off-limits**: the `widget_tree` declaration format and its `version`, the bincode client protocol, third-party plugin manifests, blocking or refusing any plugin, packaging/PKGBUILD, CI configuration, the running daily session.

### Task 1.1: Outdated shipped plugins keep working and the sidebar says to run doctor
<!-- estimate: ~180 source lines + ~300 test lines, medium confidence (retained old-plugin and old-client fixtures) | feature-files: features/declarations.feature | demoable: yes -->
> Depends on: none
> Shippable state: plugins built from this head answer `--revision` with the current number and show no warning. A plugin that answers anything else works as before, and the sidebar shows the muted line. Declaration bytes are unchanged, so an older Core accepts a new plugin and an older remote client accepts what a new Core forwards. This task ships a minimal `trailboss doctor` that lists outdated shipped plugins, so the line never names a missing command.
> Boundary verification: tests/agent_tree.rs runs a real Core against (a) an install assembled by scripts/build-plugins at this head and (b) the retained compatibility-baseline plugins, and reads the rendered sidebar and `trailboss doctor` output in both. The retained baseline client attached to the new Core with a stale plugin still draws the plugin's rows. A manual run on a throwaway session pointed at `~/.local/lib/trailboss-question-cb98066e/plugins` shows the line.

<!-- DONE -->
# Living: features/declarations.feature::OutdatedShippedPluginStillWorksAndIsFlagged
# Action: creates
# Status: DONE
# Living updated: YES
Scenario Outline: OutdatedShippedPluginStillWorksAndIsFlagged
  Given a Core whose <plugin> plugin program <answer> when run with "--revision"
  And whose other three shipped plugins print the current revision
  And a space "work" with a tab "build"
  When the sidebar is rendered
  Then the sidebar shows the "work" header and the "build" row
  And the last sidebar line reads "run trailboss doctor" in the muted color
  And "trailboss doctor" prints "<plugin> plugin is outdated" and exits 1
  And "trailboss plugin list" marks "<plugin>" as outdated and no other plugin

  Examples:
    | plugin          | answer                                   |
    | Agent Tree      | exits with an error (a 2026-10-27 build) |
    | Agent Tree      | prints a revision one lower than current |
    | Stock UI        | exits with an error                      |
    | Sidebar Menus   | exits with an error                      |
    | Command Palette | exits with an error                      |

<!-- DONE -->
# Living: features/declarations.feature::OutdatedCommandPaletteStillOpens
# Action: creates
# Status: DONE
# Living updated: YES
Scenario: OutdatedCommandPaletteStillOpens
  Given a Core whose Command Palette plugin program exits with an error when run with "--revision"
  When I open the command palette
  Then it lists commands

<!-- DONE -->
# Living: features/declarations.feature::SeveralOutdatedPluginsAreEachNamed
# Action: creates
# Status: DONE
# Living updated: YES
Scenario: SeveralOutdatedPluginsAreEachNamed
  Given a Core whose Agent Tree and Sidebar Menus plugin programs exit with an error when run with "--revision"
  When the sidebar is rendered
  Then the sidebar shows exactly one line reading "run trailboss doctor"
  And "trailboss doctor" prints "Agent Tree plugin is outdated" and "Sidebar Menus plugin is outdated"

<!-- DONE -->
# Living: features/declarations.feature::CurrentShippedPluginsShowNoWarning
# Action: creates
# Status: DONE
# Living updated: YES
Scenario: CurrentShippedPluginsShowNoWarning
  Given an install assembled by "scripts/build-plugins" from the same source as the Core
  When the sidebar is rendered
  Then no sidebar line reads "run trailboss doctor"
  And the footer's existing controls are unchanged

<!-- DONE -->
# Living: features/declarations.feature::DisabledPluginIsNotCalledOutdated
# Action: creates
# Status: DONE
# Living updated: YES
Scenario: DisabledPluginIsNotCalledOutdated
  Given a Core whose Sidebar Menus plugin is disabled
  And whose other three shipped plugins print the current revision
  When the sidebar is rendered
  Then no sidebar line reads "run trailboss doctor"

<!-- DONE -->
# Living: features/declarations.feature::WarningClearsWhenTheOnlyStalePluginIsReplaced
# Action: creates
# Status: DONE
# Living updated: YES
Scenario: WarningClearsWhenTheOnlyStalePluginIsReplaced
  Given a running Core whose only outdated plugin is Agent Tree
  And whose sidebar shows "run trailboss doctor"
  When the Agent Tree program is replaced by one printing the current revision and its declaration stream restarts
  Then no sidebar line reads "run trailboss doctor"
  And the Core process and its panes are the same as before

<!-- DONE -->
# Living: features/declarations.feature::NewPluginRunsUnderAnOlderCore
# Action: creates
# Status: DONE
# Living updated: YES
Scenario: NewPluginRunsUnderAnOlderCore
  Given the retained baseline Core
  And an Agent Tree plugin built from this source
  And a space "work" with a tab "build"
  When the sidebar is rendered
  Then the sidebar shows the "work" header and the "build" row

<!-- DONE -->
# Living: features/declarations.feature::OlderRemoteClientStillDrawsTheSidebar
# Action: creates
# Status: DONE
# Living updated: YES
Scenario: OlderRemoteClientStillDrawsTheSidebar
  Given a Core built from this source whose Agent Tree plugin is outdated
  And a space "work" with a tab "build"
  When the retained baseline client attaches
  Then its sidebar shows the "work" header and the "build" row

<!-- DONE -->
# Living: features/declarations.feature::BuildPluginsAssemblesAUsableInstall
# Action: creates
# Status: DONE
# Living updated: YES
Scenario: BuildPluginsAssemblesAUsableInstall
  Given a clean checkout with Bun and Cargo installed
  When I run "scripts/build-plugins --out /tmp/plugins"
  Then it exits 0
  And "/tmp/plugins" holds the four shipped plugins, each with its program and a manifest that launches that program
  And a Core started with "/tmp/plugins" as its shipped-plugin directory draws the sidebar and opens the command palette with Bun removed from PATH

### Task 1.2: `trailboss doctor` reports everything that is out of date
<!-- estimate: ~150 source lines + ~200 test lines, medium confidence | feature-files: features/doctor.feature | demoable: yes -->
> Depends on: Task 1.1 (the minimal doctor and the plugin check)
> Shippable state: `trailboss doctor` adds the client/server and reporter checks to the plugin check. It only reads; it changes nothing.
> Boundary verification: on a throwaway session and a temporary home directory, run `trailboss doctor` in each scenario's state and compare its printed lines and exit code.

<!-- DONE -->
# Living: features/doctor.feature::HealthyInstallReportsNothingToFix
# Action: creates
# Status: DONE
# Living updated: YES
Scenario: HealthyInstallReportsNothingToFix
  Given a running session whose client and server are the same build
  And every installed agent reporter is the current version
  And all four shipped plugins print the current revision
  When I run "trailboss doctor"
  Then it prints one "ok" line each for "client and server", "agent reporters" and "plugins"
  And it exits 0

<!-- DONE -->
# Living: features/doctor.feature::OutdatedReporterIsNamedWithItsFix
# Action: creates
# Status: DONE
# Living updated: YES
Scenario: OutdatedReporterIsNamedWithItsFix
  Given the installed Pi reporter is one version behind
  When I run "trailboss doctor"
  Then it prints "Pi reporter is outdated" followed by "fix: trailboss integration install pi"
  And it prints that running Pi agents load the new reporter only after they restart
  And it exits 1

<!-- DONE -->
# Living: features/doctor.feature::DifferentServerBuildIsReportedWithItsFix
# Action: creates
# Status: DONE
# Living updated: YES
Scenario: DifferentServerBuildIsReportedWithItsFix
  Given a running server whose build identity differs from this program's and whose version string is the same
  When I run "trailboss doctor"
  Then it prints "server and this program are different builds" without saying which is newer
  And it prints a "fix:" line naming "trailboss server live-handoff"
  And it exits 1

<!-- DONE -->
# Living: features/doctor.feature::ServerWithoutBuildIdentityFallsBackToVersion
# Action: creates
# Status: DONE
# Living updated: YES
Scenario: ServerWithoutBuildIdentityFallsBackToVersion
  Given a running retained baseline server, which reports a version and no build identity
  When I run "trailboss doctor"
  Then it prints that the server's build could not be identified and compares version strings only
  And it does not crash

<!-- DONE -->
# Living: features/doctor.feature::OutdatedPluginIsNamedWithItsFix
# Action: creates
# Status: DONE
# Living updated: YES
Scenario: OutdatedPluginIsNamedWithItsFix
  Given a Core whose Sidebar Menus plugin program exits with an error when run with "--revision"
  When I run "trailboss doctor"
  Then it prints "Sidebar Menus plugin is outdated" followed by a "fix:" line naming the plugin's install path and "scripts/build-plugins"
  And it exits 1

<!-- DONE -->
# Living: features/doctor.feature::DoctorWithoutAServerStillChecksReporters
# Action: creates
# Status: DONE
# Living updated: YES
Scenario: DoctorWithoutAServerStillChecksReporters
  Given no server is running for the session
  When I run "trailboss doctor"
  Then it prints that the server is not running and that plugins were not checked
  And it prints the agent reporter result
  And it exits 1

## Slice 2: Six dots, one meaning each

**Tracer bullet**: A Pi tab whose reporter says `waiting` / `awaiting background work` shows a blue dot in the plugin-drawn sidebar, produced by the compiled Agent Tree plugin.
**Touches**: `WaitingFor` in api/schema/common.rs; `terminal_waiting_for` in app/creation.rs; generated API schema; plugins/agent-tree/project.ts and stock.ts and the Agent Tree revision; plugin role colors in crates/trailboss-runtime/src/client/shell/sidebar.rs and src/sidebar.rs (themed and plain); the Pi reporter asset and PI_INTEGRATION_VERSION; tests/agent_tree.rs; README.md status section; features/agent-tree.feature; features/pi-agent-status.feature.
**Off-limits**: `AgentStatus` variants and their wire order, the bincode client protocol, `status_color` and the built-in fallback sidebar, aggregation precedence, OMP and other reporters, the `status-question` role's client color, the running daily session.

### Task 2.1: Core reports the background wait reason and clients know the blue role
<!-- estimate: ~50 source lines + ~120 test lines, high confidence | feature-files: features/agent-tree.feature | demoable: no -->
> Depends on: none (ordered after Slice 1 so the plugin change in Task 2.2 raises a revision that is already checked)
> Shippable state: the pane JSON API reports `waiting_for: "background"` for a background wait. Both renderers draw the new `status-background` role blue; every other role keeps its color, including `status-question`. No shipped plugin emits `status-background` yet, so the plugin-drawn sidebar is unchanged. `waiting_for` travels only on the JSON API; the bincode protocol is untouched.
> Boundary verification: `trailboss pane get` on a throwaway session shows the reason for each row of the outline below; the session's sidebar is unchanged with the plugin from Task 1.1.

<!-- DONE -->
# Living: features/agent-tree.feature::WaitReasonIsReportedOnThePane
# Action: creates
# Status: DONE
# Living updated: YES
Scenario Outline: WaitReasonIsReportedOnThePane
  Given a Pi pane whose reporter has reported state "waiting" with message "<message>"
  When I run "trailboss pane get" for that pane
  Then the pane's agent_status is "waiting"
  And the pane's waiting_for is <waiting_for>

  Examples:
    | message                  | waiting_for  |
    | awaiting background work | "background" |
    | question                 | "question"   |
    | approval                 | absent       |

<!-- DONE -->
# Living: features/agent-tree.feature::WaitReasonFollowsALiveChange
# Action: creates
# Status: DONE
# Living updated: YES
Scenario: WaitReasonFollowsALiveChange
  Given a Pi pane whose waiting_for is "background"
  When its reporter reports state "waiting" with message "question"
  Then a pane.updated event is emitted
  And the pane's agent_status is still "waiting"
  And the pane's waiting_for is "question"

### Task 2.2: The plugin-drawn sidebar shows six dots
<!-- estimate: ~50 source lines + ~220 test lines, medium confidence (real-sidebar harness reuse) | feature-files: features/agent-tree.feature | demoable: yes -->
> Depends on: Task 2.1, Task 1.1
> Shippable state: in the plugin-drawn sidebar, background waits are blue and every other wait is violet; the `?` is gone. Agent Tree's revision is raised, so a Core from this head with an older Agent Tree shows the doctor line. With a client older than Task 2.1 the background dot is an uncolored filled dot and needs-you stays violet. With a Core older than Task 2.1 no reason is supplied and every wait is violet.
> Boundary verification: tests/agent_tree.rs starts a real Core with the install assembled by scripts/build-plugins, drives one tab into each state through the public API, hook reports and a real Bash pane, and reads glyph and color from the native client. A manual run on a throwaway session shows the same rows.
> Renderer note: the shipped `trailboss` binary draws the sidebar through src/sidebar.rs. The runtime client shell renderer in client/shell/sidebar.rs has no caller in a shipped binary and does not draw widget_tree declarations (found 2026-11-28), so the six dots are verified on the native client only; the runtime shell keeps only its role-color unit test.

<!-- DONE -->
# Living: features/agent-tree.feature::EachStateHasItsOwnDot
# Action: creates
# Status: DONE
# Living updated: YES
Scenario Outline: EachStateHasItsOwnDot
  Given a session whose sidebar is drawn by the compiled Agent Tree plugin
  And a tab "probe" whose agent is <state>
  When the sidebar is rendered
  Then the "probe" row starts with "<glyph>" in <color>

  Examples:
    | state                                           | glyph | color                                  |
    | working                                         | ●     | yellow                                 |
    | waiting with message "awaiting background work" | ●     | blue                                   |
    | waiting with message "question"                 | ●     | violet                                 |
    | waiting with message "approval"                 | ●     | violet                                 |
    | done and not yet focused                        | ●     | green                                  |
    | blocked                                         | ●     | red                                    |
    | idle                                            | ○     | the idle color, unchanged by this plan |

<!-- DONE -->
# Living: features/agent-tree.feature::CommandInputWaitIsViolet
# Action: creates
# Status: DONE
# Living updated: YES
Scenario: CommandInputWaitIsViolet
  Given an instrumented Bash tab "prompt" on Linux running "read -r answer"
  When the sidebar is rendered
  Then the "prompt" row starts with "●" in violet

<!-- DONE -->
# Living: features/agent-tree.feature::DotFollowsBackgroundTurningIntoAQuestion
# Action: creates
# Status: DONE
# Living updated: YES
Scenario: DotFollowsBackgroundTurningIntoAQuestion
  Given a tab "probe" showing a blue "●" for a background wait
  When its reporter reports state "waiting" with message "question"
  Then the "probe" row starts with "●" in violet

<!-- DONE -->
# Living: features/agent-tree.feature::NeedsYouWinsOverBackgroundInOneTab
# Action: creates
# Status: DONE
# Living updated: YES
Scenario: NeedsYouWinsOverBackgroundInOneTab
  Given a tab "split" with two panes
  And one pane is waiting with message "awaiting background work"
  And the other pane is waiting with message "question"
  When the sidebar is rendered
  Then the "split" row starts with "●" in violet

<!-- DONE -->
# Living: features/agent-tree.feature::SpaceHeaderShowsBlueAndVioletSeparately
# Action: creates
# Status: DONE
# Living updated: YES
Scenario: SpaceHeaderShowsBlueAndVioletSeparately
  Given a space "work" with a tab waiting with message "awaiting background work"
  And a tab in "work" waiting with message "approval"
  When the sidebar is rendered
  Then the "work" header shows one blue "●" and one violet "●"

<!-- DONE -->
# Living: features/agent-tree.feature::NoRowShowsAQuestionMark
# Action: creates
# Status: DONE
# Living updated: YES
Scenario: NoRowShowsAQuestionMark
  Given a tab "probe" waiting with message "question"
  When the sidebar is rendered
  Then no status position in the sidebar shows "?"

### Task 2.3: A Pi agent waiting on a prompt shows violet
<!-- estimate: ~40 source lines + ~160 test lines, high confidence | feature-files: features/pi-agent-status.feature | demoable: yes -->
> Depends on: none for safety; ordered last so the dot it produces is already drawn violet
> Shippable state: the Pi reporter reports `waiting` while a blocking Pi prompt is open (`ui_prompt_start` to `ui_prompt_end`, kinds select, confirm, input and editor) and while `herdr:blocked` is raised. It draws violet under any Agent Tree revision. When the prompt closes the reporter returns to working, the background wait or idle. Custom screens (kind `custom`) are ignored. PI_INTEGRATION_VERSION rises, so installed copies show as outdated in `trailboss doctor` until reinstalled; running Pi agents load it when they restart.
> Boundary verification: the Bun asset suite's recording socket observes the requests below; a throwaway session with the reinstalled reporter and a real Pi shows a violet dot while an extension's confirm dialog is open, and yellow again after it is answered.
> Accepted gaps: see ADR 0009 "Accepted gaps in knowing when a Pi agent needs Tommy".

<!-- DONE -->
# Living: features/pi-agent-status.feature::PiPromptReportsWaitingUntilAnswered
# Action: creates
# Status: DONE
# Living updated: YES
Scenario Outline: PiPromptReportsWaitingUntilAnswered
  Given a Pi TUI root session has reported working
  When Pi emits ui_prompt_start with kind "<kind>" and title "Claude hook approval"
  Then Trailboss receives state "waiting" with message "prompt"
  When Pi emits ui_prompt_end
  Then Trailboss receives state "working"

  Examples:
    | kind    |
    | confirm |
    | select  |
    | input   |
    | editor  |

<!-- DONE -->
# Living: features/pi-agent-status.feature::PiCustomScreenIsNotAPrompt
# Action: creates
# Status: DONE
# Living updated: YES
Scenario: PiCustomScreenIsNotAPrompt
  Given a Pi TUI root session has reported idle
  When Pi emits ui_prompt_start with kind "custom"
  Then Trailboss receives no new state

<!-- DONE -->
# Living: features/pi-agent-status.feature::PiPromptOutranksBackgroundWait
# Action: creates
# Status: DONE
# Living updated: YES
Scenario: PiPromptOutranksBackgroundWait
  Given a Pi TUI root session is waiting on background runs
  When Pi emits ui_prompt_start with kind "confirm"
  Then Trailboss receives state "waiting" with message "prompt"
  When Pi emits ui_prompt_end while the background runs remain
  Then Trailboss receives state "waiting" with message "awaiting background work"

<!-- DONE -->
# Living: features/pi-agent-status.feature::PiPromptWhileIdleReturnsToIdle
# Action: creates
# Status: DONE
# Living updated: YES
Scenario: PiPromptWhileIdleReturnsToIdle
  Given a Pi TUI root session has reported idle
  When Pi emits ui_prompt_start with kind "select"
  Then Trailboss receives state "waiting" with message "prompt"
  When Pi emits ui_prompt_end
  Then Trailboss receives state "idle"

<!-- DONE -->
# Living: features/pi-agent-status.feature::PiBlockedEventReportsWaiting
# Action: replaces
# Replaces: PiBlockedOutranksBackgroundWait
# Status: DONE
# Living updated: YES
Scenario: PiBlockedEventReportsWaiting
  Given a Pi TUI root session is waiting on background runs
  When herdr:blocked is raised with label "approval"
  Then Trailboss receives state "waiting" with message "approval"
  When herdr:blocked is cleared while the background runs remain
  Then Trailboss receives state "waiting" with message "awaiting background work"

## Delivery notes (not scenarios)

- Installing into the daily session needs Tommy's OK. The Trailboss program changes in Tasks 1.1, 1.2 and 2.1, so the server is switched over once at the end with the plugins from `scripts/build-plugins`; Task 2.3 needs the Pi reporter reinstalled and idle Pi agents restarted. After that, confirm with a real `claude-hooks` approval dialog that the tab turns violet and returns to yellow.
- Install procedure from now on: assemble plugins with `scripts/build-plugins` into the new install directory instead of copying the previous directory's plugins.
- After install, confirm in the daily sidebar: a background-waiting tab is blue, a question is violet, no doctor line shows, and `trailboss doctor` exits 0.
- Open point for the build to confirm: whether the footer line can be sent to older clients as an ordinary footer row. If it cannot, older clients show no line; they must still draw the sidebar (scenario OlderRemoteClientStillDrawsTheSidebar).
