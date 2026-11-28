Feature: trailboss doctor reports everything that is out of date

  Scenario: HealthyInstallReportsNothingToFix
    Given a running session whose client and server are the same build
    And every installed agent reporter is the current version
    And all four shipped plugins print the current revision
    When I run "trailboss doctor"
    Then it prints one "ok" line each for "client and server", "agent reporters" and "plugins"
    And it exits 0

  Scenario: OutdatedReporterIsNamedWithItsFix
    Given the installed Pi reporter is one version behind
    When I run "trailboss doctor"
    Then it prints "Pi reporter is outdated" followed by "fix: trailboss integration install pi"
    And it prints that running Pi agents load the new reporter only after they restart
    And it exits 1

  Scenario: DifferentServerBuildIsReportedWithItsFix
    Given a running server whose build identity differs from this program's and whose version string is the same
    When I run "trailboss doctor"
    Then it prints "server and this program are different builds" without saying which is newer
    And it prints a "fix:" line naming "trailboss server live-handoff"
    And it exits 1

  Scenario: ServerWithoutBuildIdentityFallsBackToVersion
    Given a running retained baseline server, which reports a version and no build identity
    When I run "trailboss doctor"
    Then it prints that the server's build could not be identified and compares version strings only
    And it does not crash

  Scenario: OutdatedPluginIsNamedWithItsFix
    Given a Core whose Sidebar Menus plugin program exits with an error when run with "--revision"
    When I run "trailboss doctor"
    Then it prints "Sidebar Menus plugin is outdated" followed by a "fix:" line naming the plugin's install path and "scripts/build-plugins"
    And it exits 1

  Scenario: DoctorWithoutAServerStillChecksReporters
    Given no server is running for the session
    When I run "trailboss doctor"
    Then it prints that the server is not running and that plugins were not checked
    And it prints the agent reporter result
    And it exits 1
