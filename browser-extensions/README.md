# NEXUS browser extensions

The extension packages capture HTTP/HTTPS URL and request metadata and submit
links to NEXUS after an explicit context-menu action. Chrome and Edge use the
same Manifest V3 package; Firefox uses a separate Manifest V2 package.

## Build and validate

From the repository root, with Python 3 installed:

```sh
python3 browser-extensions/build.py --output /tmp/nexus-browser-extensions
```

The script writes `chrome`, `edge`, and `firefox` directories. It also checks
the manifests and rejects header-capture APIs and console logging in the
extension sources. JavaScript can additionally be checked with `node --check`.
The generated `browser-extensions/dist/` directory is ignored by Git.

## Install

- **Chrome / Edge:** open the browser's extension developer mode and choose
  **Load unpacked**, then select `chrome` or `edge` from the build output.
- **Firefox:** open `about:debugging#/runtime/this-firefox`, choose **Load
  Temporary Add-on**, and select `firefox/manifest.json`. A permanently
  installed Firefox add-on requires the normal Firefox signing process.

The desktop application must provide the bridge's loopback port and a token
once. Enter both in the extension popup. The token is stored in the extension's
local settings, not in source code and not in the Phase 4 settings JSON.

## Permissions and data flow

- `webRequest` observes `onBeforeRequest` for HTTP/HTTPS navigation captures.
  The extension does **not** register `onBeforeSendHeaders` or
  `onHeadersReceived`, and does not read cookies or authorization headers.
- `contextMenus` provides the explicit **Send link to NEXUS** action.
- `storage` stores bridge settings in the extension only.
- Host permissions allow capture of HTTP/HTTPS pages and requests to the
  loopback bridge. The native bridge binds only to `127.0.0.1`; it is never
  exposed on a LAN or public interface.

Navigation capture is optional and bounded. A context-menu submission is a
separate user action. The extension sends an empty header map and never sets
`approve_sensitive_headers`.

## Native bridge protocol

The Rust `nexus-browser` crate provides authenticated JSON endpoints:

- `GET /v1/health`
- `POST /v1/capture`
- `POST /v1/download`

Requests use the `X-Nexus-Auth` header. Bodies are limited to 16 KiB, unknown
JSON fields are rejected, and only HTTP/HTTPS URLs without embedded credentials
are accepted. CORS responses are limited to Chrome/Edge extension origins and
Firefox extension origins.

Only `accept`, `accept-language`, `content-type`, and `user-agent` headers are
forwarded without an additional approval assertion. Other non-credential
headers require an explicit approval assertion from the caller. `cookie`,
`authorization`, `proxy-authorization`, and `set-cookie` are always rejected,
even when that assertion is present. Header values are never logged.

## Current integration boundary

The bridge transport and extension packages are implemented. The desktop
worker still needs to provide a `BrowserHandler` that creates or queues tasks;
until that wiring is complete, the bridge is a transport library rather than a
claim of end-to-end desktop downloads. URLs containing userinfo credentials
are rejected, and this integration does not claim reliable transfer of
authenticated downloads or browser cookies. Those require a separately
designed, explicitly approved flow.
