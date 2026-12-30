## What and why

<!-- What this changes and the problem it solves. Link the issue or RFC. -->

## Checklist

- [ ] Tests: headless (`ripplet::testing`) for UI, unit tests for the reactive core
- [ ] Doc comments for new public items; book chapter updated if behaviour changed
- [ ] `CHANGELOG.md` entry under *Unreleased*
- [ ] No breaking change to the API (CI's semver check passes), or this is for the next major version
- [ ] `cargo fmt`, `cargo clippy -- -D warnings`, `cargo test --workspace` pass
