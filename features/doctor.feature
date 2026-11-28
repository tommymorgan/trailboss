Feature: trailboss doctor reports everything that is out of date

  Scenario: HealthyInstallReportsNothingToFix
    Given a running session whose client and server are the same build
    And every installed agent reporter is the current version
    And all four shipped plugins print the current revision
    When I run "trailboss doctor"
    Then it prints one "ok" line each for "client and server", "agent reporters" and "plugins"
    And it exits 0
