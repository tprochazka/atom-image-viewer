# ATomImageViewer product website

Static, buildless Czech/English product site. Run `web/Serve.ps1` for a localhost preview, or open `index.html` directly. The page uses ordinary script manifests so gallery data also works with `file://`.

Use `scripts/Update-ProductWeb.ps1` to refresh generated screenshots and the local development ZIP. Generated downloads are local artifacts, not published releases. `data/screenshots.js` supplies `window.ATOM_SCREENSHOTS`, an array of objects with `src`, optional `thumbnail`, `category`, and localized `title`, `description`, and `alt` fields (`cs` and `en`). Paths are relative to this directory. `data/demo-photos-flat.js` supplies `window.ATOM_DEMO_PHOTOS` with the same image fields and optional `creator`, `license`, and `sourcePage` attribution. The site remains usable when either manifest is absent.

Language and appearance choices are stored in browser local storage. Appearance cycles through system, light, and dark. The website's English translation does not imply an English application interface.

`data/release.js` supplies `window.ATOM_RELEASE` with `available`, `version`, `filename`, `bytes` and `sha256`. The ignored `data/release.js` and `data/release.json` are generated from the current local `dist` ZIP. They are deliberately excluded from source packages to avoid a cyclic hash when the ZIP contains `SOURCE.zip`. If the manifest or package is unavailable, the download button is disabled. A fresh checkout without the generated script may show a missing-resource message in browser developer tools; run the update script to create the local metadata.

For repeatable headless QA, start the local server and a dedicated Edge instance with remote debugging on `127.0.0.1:8782`, then run `node web/test-browser.mjs` from the repository root. The script opens and closes its own target, writes results and previews to `.local/product-web-qa`, and leaves the browser running. Pass `--close` only when that dedicated browser should also close.

## Refresh prerequisites

The page itself needs only a browser. Regeneration uses Python with Pillow, the locked Rust toolchain/dependencies, and a Windows GPU with DirectX 12 for the offscreen capture fixtures. Run `powershell -NoProfile -File scripts/Update-ProductWeb.ps1`; use `-CheckOnly` for offline validation of generated images, current Rust source identity and active licensed photographs. Captures use an isolated profile and do not launch or control the installed viewer. They exercise the production UI with a prepared demo collection; they are not native-window observations or startup measurements.

The full photo collection stays in `D:\FotoDemo`; only the curated web subset is committed. The downloader records source/licence/checksum metadata, preserves unknown files, and keeps user-deleted sources excluded. Do not remove the exclusion history to make a later refresh restore deleted photographs. When `scripts/prepare_demo_photos.py` runs against its default `web/data/demo-photos.json` manifest, it regenerates the CSV, Markdown and HTML credits from the saved manifest before syncing D: sidecars. Custom manifests used by offline tests do not modify the web credits. The sidecar updater replaces only content matching a known prior generated hash and keeps a verified backup; user-edited or unknown sidecars are left untouched.
