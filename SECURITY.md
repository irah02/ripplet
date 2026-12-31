# Security policy

## Supported versions

Security fixes go into the latest release of Ripplet. Upgrading
within a major version is never breaking (see the book's *Stability and versioning*
chapter), so the fix for an older release is to upgrade.

## Reporting a vulnerability

Please report vulnerabilities privately, through
[GitHub's private vulnerability reporting](https://github.com/irah02/ripplet/security/advisories/new),
not in a public issue.

Include what an attacker can do, the affected versions, and steps or code to
reproduce it. You'll get a reply within a week. Once a fix is released, the
advisory is published with credit to you, unless you'd rather not be named.

## Scope

Ripplet is a UI framework, so the most relevant issues are in code that
handles untrusted input: image decoding, persisted state, deep links and
routing, clipboard contents, and the automation server (`ripplet::automation`),
which apps should only expose to trusted local clients. Vulnerabilities in
GPUI itself should go to the [GPUI project](https://github.com/zed-industries/gpui/security).
