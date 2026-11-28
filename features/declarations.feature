Feature: Public declarations determine application composition

  Scenario Outline: Stock UI uses the public widget declaration path
    Given the stock UI plugin is enabled in the <state> state
    When the client displays the application using the plugin’s public widget declarations
    Then all visible UI composition, including placements of pane Surfaces, sidebar, tab strip and menus when present, is determined solely by those public declarations, with no privileged stock-UI rendering path

    Examples:
      | state |
      | no pane yet |
      | live session |
      | new-tab interaction open |
      | menu open |

  Scenario Outline: Compose each supported widget node
    Given a producer declares a <node> inside a nested widget tree
    When the client applies that declaration
    Then the client displays the <observable> using its renderer under core-defined semantics

    Examples:
      | node | observable |
      | row | children arranged horizontally |
      | column | children arranged vertically |
      | label | declared text |
      | leader | elastic leader between neighboring labels |
      | spacer | declared empty spacing |
      | list | declared ordered entries |

  Scenario: Pin styled declarations into zones
    Given a plugin declares label, muted, leader and status-role segments with named tones in the list, footer and footer-right zones
    When the client projects those declarations into the terminal
    Then each declaration stays in its client-renderer-defined zone geometry and the client palette styles its roles and tones without plugin-supplied pixels

  Scenario: Hot-apply a new widget declaration
    Given the running client displays a producer’s widget tree
    When the producer emits new widget declarations by replacing its widget tree with changed text and nesting
    Then the visible UI changes to the replacement tree without rebuilding or restarting the client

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

  Scenario: OutdatedCommandPaletteStillOpens
    Given a Core whose Command Palette plugin program exits with an error when run with "--revision"
    When I open the command palette
    Then it lists commands

  Scenario: SeveralOutdatedPluginsAreEachNamed
    Given a Core whose Agent Tree and Sidebar Menus plugin programs exit with an error when run with "--revision"
    When the sidebar is rendered
    Then the sidebar shows exactly one line reading "run trailboss doctor"
    And "trailboss doctor" prints "Agent Tree plugin is outdated" and "Sidebar Menus plugin is outdated"

  Scenario: CurrentShippedPluginsShowNoWarning
    Given an install assembled by "scripts/build-plugins" from the same source as the Core
    When the sidebar is rendered
    Then no sidebar line reads "run trailboss doctor"
    And the footer's existing controls are unchanged

  Scenario: DisabledPluginIsNotCalledOutdated
    Given a Core whose Sidebar Menus plugin is disabled
    And whose other three shipped plugins print the current revision
    When the sidebar is rendered
    Then no sidebar line reads "run trailboss doctor"

  Scenario: WarningClearsWhenTheOnlyStalePluginIsReplaced
    Given a running Core whose only outdated plugin is Agent Tree
    And whose sidebar shows "run trailboss doctor"
    When the Agent Tree program is replaced by one printing the current revision and its declaration stream restarts
    Then no sidebar line reads "run trailboss doctor"
    And the Core process and its panes are the same as before

  Scenario: NewPluginRunsUnderAnOlderCore
    Given the retained baseline Core
    And an Agent Tree plugin built from this source
    And a space "work" with a tab "build"
    When the sidebar is rendered
    Then the sidebar shows the "work" header and the "build" row

  Scenario: OlderRemoteClientStillDrawsTheSidebar
    Given a Core built from this source whose Agent Tree plugin is outdated
    And a space "work" with a tab "build"
    When the retained baseline client attaches
    Then its sidebar shows the "work" header and the "build" row

  Scenario: BuildPluginsAssemblesAUsableInstall
    Given a clean checkout with Bun and Cargo installed
    When I run "scripts/build-plugins --out /tmp/plugins"
    Then it exits 0
    And "/tmp/plugins" holds the four shipped plugins, each with its program and a manifest that launches that program
    And a Core started with "/tmp/plugins" as its shipped-plugin directory draws the sidebar and opens the command palette with Bun removed from PATH
