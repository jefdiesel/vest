# Vest 0.11.2 (app): published under the LNS name `vest`

## What changes

- **The app's publisher is now `lns:vest`** (was `lns:names`). The LNS name `vest` vouches for this
  release (`app.vesting_ui` on `vest`), and the LEZ Program Registry listing of the app claims it,
  so the Registry app can check the name, this repository's `metadata.json` and the release files
  against each other.
- A root `metadata.json` names the publisher for the registry's repository check; the app's own
  metadata stays in `miniapp/metadata.json`.
- No code changes. The core module stays `vesting` 0.10.2.
