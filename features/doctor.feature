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
