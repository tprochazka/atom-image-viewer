# ATomImageViewer product website

Static, buildless Czech/English product site. Run `web/Serve.ps1` for a localhost preview, or open `index.html` directly. The page uses ordinary script manifests so gallery data also works with `file://`.

Use `scripts/Update-ProductWeb.ps1` to refresh generated screenshots and the local development ZIP. Generated downloads are local artifacts, not published releases. `data/screenshots.js` supplies `window.ATOM_SCREENSHOTS`, an array of objects with `src`, optional `thumbnail`, `category`, and localized `title`, `description`, and `alt` fields (`cs` and `en`). Paths are relative to this directory. `data/demo-photos-flat.js` supplies `window.ATOM_DEMO_PHOTOS` with the same image fields and optional `creator`, `license`, and `sourcePage` attribution. The site remains usable when either manifest is absent.

Language and appearance choices are stored in browser local storage. Appearance cycles through system, light, and dark. The website and the application use Czech and English.

`data/release.js` and `data/release.json` describe the local development ZIP. They are ignored by Git and excluded from source packages to avoid a cyclic hash when the ZIP contains `SOURCE.zip`. Public downloads are configured in [index.html](index.html).

## Public downloads

The download section puts the detected desktop platform first and shows every platform. While the `data-release-assets` attribute is empty, the page offers the existing Windows EXE and links macOS and Linux users to the main-branch workflow runs. The artifacts attached to those runs require a GitHub sign-in.

Pushing a version tag runs the [release workflow](../.github/workflows/release.yml), which publishes `ATomImageViewer.exe`, `ATomImageViewer-macos-arm64.zip`, `ATomImageViewer-macos-x64.zip` and `ATomImageViewer-linux-amd64.deb` after verification. Set `data-release-assets` to `https://github.com/tprochazka/atom-image-viewer/releases/download/<tag>/` to make the page use that release. The alias `https://github.com/tprochazka/atom-image-viewer/releases/latest/download/` targets full releases. Both forms require the trailing slash. Each `data-asset` value must match the published filename.

Verify all four download URLs before switching the page. Update the header version and replace the old Windows-only build details with the exact version and build timestamp for the release. Use a tag-specific URL when the page shows build metadata so that the download and displayed version advance together. If the public package format changes, update the filenames and labels together.

For repeatable headless QA, start the local server and a dedicated Edge instance with remote debugging on `127.0.0.1:8782`, then run `node web/test-browser.mjs` from the repository root. The script opens and closes its own target, writes results and previews to `.local/product-web-qa`, and leaves the browser running. Pass `--close` only when that dedicated browser should also close.

Run `node web/test-explorer.mjs` against the same dedicated Edge instance to verify the current feature explorer, including complete images, keyboard focus, mobile activation and both languages. This check opens the local site directly and supports `--close` for the dedicated browser.

## Refresh prerequisites

Run `python scripts/publish_product_site.py` to stage the static site in `.local/product-site`. Pass `--output` to use a different publishing directory. The script validates media against the manifests, puts assets into a versioned `releases/<id>/` directory, and replaces the root `index.html` last. Previous asset directories remain available for open pages. The local development ZIP is excluded. If deploying the staged tree with another tool, copy and verify the versioned assets before replacing the root page.

The page itself needs only a browser. Regeneration uses Python with Pillow, the locked Rust toolchain/dependencies, and a Windows GPU with DirectX 12 for the offscreen capture fixtures. Run `powershell -NoProfile -File scripts/Update-ProductWeb.ps1`; use `-CheckOnly` for offline validation of generated images, current Rust source identity and active licensed photographs. Published screenshots share a 1440 × 900 window size. The capture script rejects mixed sizes so feature previews show the entire window without coloured side margins. Captures use an isolated profile and do not launch or control the installed viewer. They exercise the production UI with a prepared demo collection; they are not native-window observations or startup measurements.

The full photo collection stays in `D:\FotoDemo` by default. Git tracks the source and license manifest (`data/demo-photos.json`) and prepared screenshots, and ignores original photo copies under `assets/photos/`. To populate those assets from an existing demo collection without capturing screenshots or publishing, run `python scripts/update_product_web.py --demo-root D:\FotoDemo --prepare-web-photos` from the repository root. Captures skip missing demo files and use other available photos in the same categories. They report an error if a scene cannot be filled. Run the downloader explicitly with `-PrepareDemoPhotos` or `scripts/prepare_demo_photos.py` when you want to maintain the demo collection. The downloader records source/licence/checksum metadata, preserves unknown files, and keeps user-deleted sources excluded. Do not remove the exclusion history to make a later refresh restore deleted photographs. When `scripts/prepare_demo_photos.py` runs against its default `web/data/demo-photos.json` manifest, it regenerates the CSV, Markdown and HTML credits from the saved manifest before syncing D: sidecars. Custom manifests used by offline tests do not modify the web credits. The sidecar updater replaces only content matching a known prior generated hash and keeps a verified backup; user-edited or unknown sidecars are left untouched.

## Video demos

`data/videos.js` supplies `window.ATOM_VIDEOS`, an array of `{id, src, poster, width, height, durationSeconds, fps, title, description, captureMethod, provenance}`. `title` and `description` contain `cs` and `en` strings; asset paths are relative to `web/`. The capture pipeline may also provide `data/videos.json` for server-side use. Video assets are H.264 MP4 with poster images. The page works from `file://` and shows an unavailable message when the manifest is absent or empty. Selecting a poster opens an enlarged player and starts playback. Closing it pauses playback and unloads the video; the player provides controls and previous/next buttons.

Regenerate the captures, encoded videos, posters and manifests with `powershell -NoProfile -File scripts/Update-ProductVideos.ps1 -Jobs 1`. Outputs are written to `web/assets/videos` and `web/data/videos.js` / `web/data/videos.json`. Use `-RawDir` to put raw captures in a separate directory. Use `-CheckOnly` to validate existing outputs, or `-SkipCapture` to encode existing captures; `-SkipCapture` fails when the source identity is stale.

The encoder can be installed locally with `python -m pip install --target .local/video-tools imageio-ffmpeg==0.8.1`. This is a build tool only, is not included in the viewer bundle, and does not require a global or system installation.
