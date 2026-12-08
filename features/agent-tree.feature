Feature: Agent-tree declarations

  Scenario: Port the agent tree as the first widget-tree consumer
    Given no plugin has yet consumed the new widget-tree API, and the fork’s agent-tree producer and TanStack DB store are ported without replacing the store or stdin-envelope transport
    When I enable agent-tree as the first real plugin for a session with named workspaces and tabs
    Then the first real widget-declaration stream is emitted by agent-tree, its sidebar shows those workspaces and tabs with the fork’s status glyphs, roles and elastic leaders, and its focus-tab action focuses the selected tab

  Scenario: Expand and collapse workspace declarations
    Given a workspace in the agent tree contains three tabs
    When I collapse the workspace and expand it again
    Then its tabs disappear and reappear under that workspace and the collapsed header shows the hidden-tab count

  Scenario Outline: Refresh the tree from session events
    Given the agent-tree producer has subscribed through the carried-over TanStack DB store and the tree shows the current session
    When the session emits <event> with the corresponding updated topology or status
    Then the visible widget tree reflects <change> without restarting the producer or client

    Examples:
      | event | change |
      | workspace.created | new workspace |
      | workspace.renamed | changed workspace name |
      | workspace.closed | removed workspace |
      | tab.created | new tab |
      | tab.closed | removed tab |
      | tab.focused | selected tab |
      | pane.agent_detected | detected agent |
      | pane.updated | changed agent status |

  Scenario Outline: WaitReasonIsReportedOnThePane
    Given a Pi pane whose reporter has reported state "waiting" with message "<message>"
    When I run "trailboss pane get" for that pane
    Then the pane's agent_status is "waiting"
    And the pane's waiting_for is <waiting_for>

    Examples:
      | message                    | waiting_for  |
      | awaiting background work   | "background" |
      | awaiting condition monitor | "monitor"    |
      | question                   | "question"   |
      | approval                   | absent       |

  Scenario: WaitReasonFollowsALiveChange
    Given a Pi pane whose waiting_for is "background"
    When its reporter reports state "waiting" with message "question"
    Then a pane.updated event is emitted
    And the pane's agent_status is still "waiting"
    And the pane's waiting_for is "question"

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

  Scenario: CommandInputWaitIsViolet
    Given an instrumented Bash tab "prompt" on Linux running "read -r answer"
    When the sidebar is rendered
    Then the "prompt" row starts with "●" in violet

  Scenario: DotFollowsBackgroundTurningIntoAQuestion
    Given a tab "probe" showing a blue "●" for a background wait
    When its reporter reports state "waiting" with message "question"
    Then the "probe" row starts with "●" in violet

  Scenario: NeedsYouWinsOverBackgroundInOneTab
    Given a tab "split" with two panes
    And one pane is waiting with message "awaiting background work"
    And the other pane is waiting with message "question"
    When the sidebar is rendered
    Then the "split" row starts with "●" in violet

  Scenario: SpaceHeaderShowsBlueAndVioletSeparately
    Given a space "work" with a tab waiting with message "awaiting background work"
    And a tab in "work" waiting with message "approval"
    When the sidebar is rendered
    Then the "work" header shows one blue "●" and one violet "●"

  Scenario: NoRowShowsAQuestionMark
    Given a tab "probe" waiting with message "question"
    When the sidebar is rendered
    Then no status position in the sidebar shows "?"

  Scenario: MonitorOnlyWaitIsABlueRing
    Given a tab "watch" waiting with message "awaiting condition monitor"
    When the sidebar is rendered
    Then the "watch" row starts with a one-cell "○" in blue
    And the "work" header shows one blue "○"

  Scenario: BackgroundWorkWinsOverAMonitorInOneTab
    Given a tab "split" with two panes
    And one pane is waiting with message "awaiting condition monitor"
    And the other pane is waiting with message "awaiting background work"
    When the sidebar is rendered
    Then the "split" row starts with "●" in blue

  Scenario: SpaceHeaderShowsAMonitorRingBesideOtherDots
    Given a space "work" with a tab waiting with message "awaiting condition monitor"
    And a tab in "work" waiting with message "awaiting background work"
    And a tab in "work" waiting with message "approval"
    When the sidebar is rendered
    Then the "work" header shows a blue "○", a blue "●" and a violet "●"
