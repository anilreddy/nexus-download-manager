# Browser integration — Phase 4

> **ARCHIVED — describes the retired Rust implementation.**
>
> Active development of BloodFlow is the Blood workspace in [`blood/`](../../blood/workspace.blood).
> This document is kept as a historical record: it is not maintained, and it describes no shipped
> feature. See [`LEGACY-RUST.md`](../../LEGACY-RUST.md) for what was archived and where it lives.

## Implemented

- The `nexus-browser` transport crate provides authenticated, IPv4
  loopback-only HTTP endpoints for health, navigation capture and explicit
  download submission.
- The desktop `DesktopBrowserHandler` connects validated submissions to the
  existing HTTP/HTTPS engine. It persists queue membership, category and tags
  through the additive Phase 4 repositories, and publishes new tasks to the
  native UI without submitting them to the engine a second time.
- `0005_browser_submissions.sql` adds a separate `browser_submissions` table.
  A stable duplicate key maps to the owning task and survives database reopen;
  existing download-task rows are not rewritten.
- The worker starts or stops the listener from `browser_integration_enabled`
  and rebinds when `browser_bridge_port` changes. Port zero asks the OS for an
  available loopback port.
- The extension packages remain available for Chrome, Edge and Firefox. The
  build script concatenates the shared transport into Chrome's service worker
  and uses ordered scripts for Firefox.

See [the extension guide](../../browser-extensions/README.md) for installation,
permissions and the wire protocol.

## Connection details and secret handling

The desktop worker keeps the bridge token in `browser-token` below the BloodFlow
application data directory. When the listener starts, it writes
`browser-connection.json` in the same directory with this shape:

```json
{
  "token": "replace-with-the-generated-token",
  "port": 8765
}
```

Copy those two values into the extension popup. The connection file is a
secret, is not Phase 4 settings JSON, and is removed when the listener stops.
Unix connection and token files are created with owner-only permissions. Do
not put the token in logs, source code, screenshots or shared configuration.
The actual OS-assigned port is written to the connection file, so Automatic
mode does not require the user to guess a port.

## Security boundaries

The bridge is not a public HTTP service. It must only be started by the
desktop worker and must never be bound to `0.0.0.0` or a non-loopback address.
The token is compared in constant time; JSON bodies are bounded to 16 KiB,
unknown fields are rejected, and URLs with embedded credentials are rejected.

The extension observes navigation metadata only. It does not capture request
headers. The transport validator rejects credential and cookie headers even
when a caller sets an approval flag. The desktop handler currently rejects
all non-empty forwarded header maps because the HTTP engine does not persist
and apply arbitrary browser headers. Browser submissions therefore use the
URL's public HTTP/HTTPS transfer path, not browser cookies or authorization
headers.

## Validation boundary

Cross-platform compilation, repository tests and extension static validation
are run by CI. A real desktop/browser submission, authenticated-download
behavior, native notification delivery and graphical acceptance still require
manual testing on the target operating systems. Native installation signing
and release sign-off remain separate.
