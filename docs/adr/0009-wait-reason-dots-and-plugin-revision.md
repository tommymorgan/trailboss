# 0009: Sidebar dots follow the wait reason; shipped plugins report a revision

**Status**: Proposed 2026-11-28

## Context

`waiting` covers two different situations: the agent needs Tommy (a question, an approval, command input), or it is only waiting for its own background work. Until 2026-11-02 every wait was drawn blue. Commit 7dcbcc0 meant to draw command-input waits violet but changed the `status-waiting` role color, so background waits turned violet too. No test pinned a dot's meaning to its color.

The question status (cb98066e) added a `status-question` role and an orange `?`. The Trailboss program and the reporters were installed, but the compiled sidebar producers in the install directory dated from 2026-10-27, so the `?` was never drawn. Core had no way to tell that a running producer was older than itself.

## Decision

- Reporters keep reporting background work as `waiting` / `awaiting background work` (ADR 0008 stands).
- Core exposes the reason on the pane: `waiting_for` gains `background` beside `question`. Any other wait has no `waiting_for`.
- The sidebar draws six dots: yellow working, blue background wait, violet needs-you, green done, red blocked, hollow idle. A question is a needs-you wait and is drawn violet; the orange `?` and the `status-question` role are no longer produced.
- Role names are chosen so a mixed install degrades toward "needs you": `status-waiting` stays violet, and the new role `status-background` is blue. A new producer on an old client shows background waits as an uncolored filled dot. An old producer on a new client shows every wait violet, as it did before. Clients keep their existing `status-question` color; no shipped plugin emits that role.
- When a tab has several waiting panes, needs-you wins over background.
- Trailboss ships four plugins: Agent Tree, Stock UI, Sidebar Menus (compiled Bun programs) and Command Palette (a Rust program). Each prints a revision integer when its program is run with `--revision`. The number increases whenever that plugin's output changes in a way a user can see. Core holds the revision it was built with for each, runs the probe with a short time limit, and treats any other answer (an error, a timeout, a lower number) as outdated. An outdated plugin keeps working. A disabled plugin is not probed. Stock UI builds its list fallback from Agent Tree's projection, so when the dots change both revisions rise together.
- The revision is not carried in the `widget_tree` declaration. Core rejects unknown declaration fields and older remote clients deserialize forwarded declarations, so a new field there would blank the sidebar under an older Core or client.
- While any shipped plugin is outdated, the sidebar shows one muted line at its bottom: `run trailboss doctor`. Core supplies it; no plugin does. The existing footer controls stay. `trailboss plugin list` marks each outdated plugin.
- `trailboss doctor` is a read-only command that reports, with a fix for each finding: a server that is a different build from the client program (by build identity, falling back to version strings, without guessing which is newer), outdated installed agent reporters, and outdated shipped plugins. It exits 0 when nothing is found and 1 otherwise. It cannot tell whether a running agent still uses an old reporter, because reporters do not send their version to Core.
- Build identity is a hash of the running executable's image, which the server adds to its status reply. Dev and local builds all share one version string and have no compile-time build id, so neither can tell two builds apart. A server that cannot read its image, or an older server, reports no identity, and doctor compares version strings only.
- Third-party plugins are never marked outdated by this check.
- `scripts/build-plugins` assembles the four shipped plugins with manifests that launch the built programs. It is the one supported way to build them for an install.
- The Pi reporter reports `waiting` with message `prompt` while a blocking Pi prompt is open, using Pi's `ui_prompt_start` and `ui_prompt_end` events for the kinds select, confirm, input and editor. It also reports `herdr:blocked` as `waiting` with the event's label; in Trailboss, blocked means a failure. Before this, a Pi tab stopped on an extension's approval dialog stayed yellow. As of 2026-11-28 nothing installed raises `herdr:blocked`.
- `waiting_for` is carried only on the pane JSON API. The bincode client protocol and `AgentStatus` are unchanged.
- Six dots are promised for the plugin-drawn sidebar in the native client. The built-in fallback sidebar, Symbols style, phone view and navigator filters keep one waiting state.
- The shipped `trailboss` binary draws the sidebar through src/sidebar.rs. The runtime client shell renderer in client/shell/sidebar.rs has no caller in a shipped binary and does not draw widget_tree declarations (found 2026-11-28), so the six dots are verified on the native client only; the runtime shell keeps only its role-color unit test.

## Accepted gaps in knowing when a Pi agent needs Tommy

Tommy accepted these on 2026-11-28, knowing he may want to revisit them after using the result. Each is a case where a Pi tab will not be violet although he is needed, or the reason a case was left out.

1. **A reply that needs him but does not end with "?".** Example: "Log in to the browser and I'll continue." The reporter only checks whether the final reply ends with a question mark, so the tab shows done (green) or idle. Not addressed: judging whether prose asks for action needs a model or a convention agents follow, and neither is in scope. Possible later change: a tool or marker an agent uses to say it is waiting on the user.
2. **A tool that waits on him without opening a Pi prompt.** Example: a shell command inside the agent's bash tool waiting for typed input, or an agent polling until he finishes a browser login. Pi reports a running tool, so the tab stays yellow. Not addressed: Pi gives no signal for it. Possible later change: have such tools raise `herdr:blocked`, which this plan already turns violet.
3. **Custom screens are ignored.** Pi's prompt events also fire for `ctx.ui.custom()` screens, including views Tommy opens himself, such as the subagent fleet view. Counting them would turn a tab violet while he is only browsing. They are left out, so an extension that asks a real question through a custom screen is missed. Chosen because a false violet here is expected to be more common than a missed one. Possible later change: an allow-list of custom prompt titles. A dialog opened while a custom screen is already open is also missed, because Pi reports only the outer prompt of a nested set.
4. **A prompt event that arrives out of order.** Pi does not await prompt handlers, so another extension's slow handler can deliver the end of a prompt before its start. The tab then shows violet with no prompt open until the agent's turn settles or the session restarts, when the reporter clears it. Not addressed further: Pi's events carry no identifier to pair a start with its end.

Also accepted: the evidence for the prompt events is Pi's documentation (releases 1.6.1 and 1.7.0) and the reporter source, not a run. Task 2.3's boundary verification is the first real observation. Running Pi agents load a new reporter only when they restart.

## Consequences

Violet always means Tommy is needed. Blue returns for background work. A stale plugin keeps working and is named as stale. Plugins and Core can be installed in either order. The `producer_revision` must be raised by hand; the dot test in `tests/agent_tree.rs` fails when the producer's dots change without it.
