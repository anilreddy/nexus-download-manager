# Local zbus 5.19.0 security backport

This directory vendors the `zbus` library from the official zbus `zbus-5.19.0`
tag (commit `7518d73db4dbf830ec1c9c43865bf8aeae9a8ffd`). It is used only through
the root `[patch.crates-io]` entry; the other zbus 5 support crates remain
registry dependencies.

The patch addresses RUSTSEC-2026-0724, for which the maintained GPUI and
AccessKit releases still require zbus 5 while their zbus 6 migrations are not
released. The focused changes are:

- distinguish invalid field code zero from field codes unknown to zbus 5;
- skip values of unknown header fields and continue decoding later fields;
- ignore unknown primary-header flag bits while preserving known flags.

Regression tests in `zbus/src/message/mod.rs` exercise received-message decoding
for unknown fields, invalid code zero, and unknown flags. The upstream fix and
its discussion are available at https://github.com/z-galaxy/zbus/pull/2251 and
https://github.com/z-galaxy/zbus/issues/2264.

`cargo-audit` 0.23.0 queries only crates.io registry sources. Consequently the
local path package is not silently treated as an audited registry release; CI
checks the lockfile source explicitly and runs these regression tests. No
advisory is ignored.
