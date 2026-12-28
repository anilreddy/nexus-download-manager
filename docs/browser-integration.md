# Browser integration — Phase 4

## Implemented in this change

- A new `nexus-browser` transport crate with an application-supplied async
  handler.
- IPv4 loopback-only listeners, including OS-assigned ports when configured
  with port zero.
- High-entropy bridge tokens generated in memory; tokens are not written to
  the Phase 4 settings JSON.
- Constant-time token comparison, bounded JSON bodies (16 KiB), strict JSON
  fields, HTTP/HTTPS validation, safe filenames, lexical destination checks,
  and bounded header metadata.
- Extension-origin CORS handling for Chrome, Edge, and Firefox.
- Chrome/Edge Manifest V3 and Firefox Manifest V2 source packages with a
  reproducible Python build/validation script.
- Tests for authentication, valid submissions, credential/cookie rejection,
  body limits, loopback binding, and redacted debug output.

See [the extension guide](../browser-extensions/README.md) for installation,
permissions, and the wire protocol.

## Security boundaries

The bridge is not a public HTTP service. It must only be started by the
desktop worker and must never be bound to `0.0.0.0` or a non-loopback address.
The token is a secret and must not appear in logs, screenshots, extension
source, or persisted settings JSON.

The extension observes navigation metadata only. It does not capture request
headers. The native validator rejects credential and cookie headers even if a
caller sets an approval flag. Other sensitive headers require an explicit
caller approval assertion; the extension never sets that assertion.

## Planned / not yet claimed

- Desktop worker `BrowserHandler` wiring to the existing HTTP and BitTorrent
  engines is not complete in this change.
- Persistent queue/scheduling integration with browser submissions is not
  complete in this change.
- Reliable authenticated-download transfer is not implemented. URLs with
  embedded credentials are rejected and browser cookies/authorization headers
  are not transferred. A future implementation needs an explicit, reviewed
  design rather than an unsupported claim.
- Native installation signing and manual browser/desktop acceptance remain
  required before release.
