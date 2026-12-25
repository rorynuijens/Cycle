# Security policy

## Supported versions

Only the latest release of Tour du Salon gets security fixes. Run `flatpak update`
to get it. If you installed a single `.flatpak` file, download the newest one from
the [releases page](https://github.com/rorynuijens/Cycle/releases).

## Reporting a vulnerability

Please don't open a public issue. Use
[private vulnerability reporting](https://github.com/rorynuijens/Cycle/security/advisories/new)
instead. Only the maintainer can see your report.

Please include the app version, how you installed it, the steps to reproduce the
problem, and what an attacker could do with it. Remove API keys and personal ride
data from logs and files first.

One person maintains this project in their spare time, so replies are best effort.
There is no bug bounty. Once a fix is released, the advisory is published, with
credit to you if you want it.

## Scope

Especially useful:

- API keys leaking from the keyring, into logs or to the wrong server
- Harmful workout, route, ride or database files
- Bluetooth or ANT+ devices that crash the app or make it send unsafe trainer commands
- Ways out of the Flatpak sandbox, or problems with the update repository or its signing

Please report problems in Garmin Connect, Intervals.icu, Anthropic or trainer
firmware to their makers.
