# ATomImageViewer product website

Static, buildless Czech/English product site. Run `web/Serve.ps1` for a localhost preview, or open `index.html` directly. The page uses ordinary script manifests so gallery data also works with `file://`.

Use `scripts/Update-ProductWeb.ps1` to refresh generated screenshots and the local development ZIP. Generated downloads are local artifacts, not published releases. `data/screenshots.js` supplies `window.ATOM_SCREENSHOTS`, an array of objects with `src`, optional `thumbnail`, `category`, and localized `title`, `description`, and `alt` fields (`cs` and `en`). Paths are relative to this directory. `data/demo-photos-flat.js` supplies `window.ATOM_DEMO_PHOTOS` with the same image fields and optional `creator`, `license`, and `sourcePage` attribution. The site remains usable when either manifest is absent.

Language and appearance choices are stored in browser local storage. Appearance cycles through system, light, and dark. The website's English translation does not imply an English application interface.

`data/release.js` supplies `window.ATOM_RELEASE` with `available`, `version`, `filename`, `bytes` and `sha256`. The ignored `data/release.js` and `data/release.json` are generated from the current local `dist` ZIP. They are deliberately excluded from source packages to avoid a cyclic hash when the ZIP contains `SOURCE.zip`. The site currently keeps all download controls disabled regardless of this local metadata; no release manifest is loaded by the page.

For repeatable headless QA, start the local server and a dedicated Edge instance with remote debugging on `127.0.0.1:8782`, then run `node web/test-browser.mjs` from the repository root. The script opens and closes its own target, writes results and previews to `.local/product-web-qa`, and leaves the browser running. Pass `--close` only when that dedicated browser should also close.

Run `node web/test-explorer.mjs` against the same dedicated Edge instance to verify the current feature explorer, including complete images, keyboard focus, mobile activation and both languages. This check opens the local site directly and supports `--close` for the dedicated browser.

## Refresh prerequisites

Až jsou podklady hotové, příkaz `python scripts/publish_product_site.py` připraví úplnou statickou verzi v `.local/product-site`. U volitelného `--output` zvolte samostatnou složku, ze které server skutečně čte. Příkaz ověří média podle manifestů, uloží snímky, videa a ostatní soubory do `releases/<id>/` a nakonec jediným přejmenováním nahradí `index.html` v kořeni. Adresa stránky a odkazy s `#` zůstávají stejné. Starší verze se uchovávají kvůli otevřeným stránkám. Vývojový ZIP se nekopíruje. Pokud se hotový strom kopíruje jiným nástrojem, přeneste nejprve novou složku verze a v cíli samostatně přejmenujte připravený `index.html` až po ověření souborů.

The page itself needs only a browser. Regeneration uses Python with Pillow, the locked Rust toolchain/dependencies, and a Windows GPU with DirectX 12 for the offscreen capture fixtures. Run `powershell -NoProfile -File scripts/Update-ProductWeb.ps1`; use `-CheckOnly` for offline validation of generated images, current Rust source identity and active licensed photographs. Published screenshots share a 1440 × 900 window size. The capture script rejects mixed sizes so feature previews show the entire window without coloured side margins. Captures use an isolated profile and do not launch or control the installed viewer. They exercise the production UI with a prepared demo collection; they are not native-window observations or startup measurements.

The full photo collection stays in `D:\FotoDemo`; only the curated web subset is committed. The downloader records source/licence/checksum metadata, preserves unknown files, and keeps user-deleted sources excluded. Do not remove the exclusion history to make a later refresh restore deleted photographs. When `scripts/prepare_demo_photos.py` runs against its default `web/data/demo-photos.json` manifest, it regenerates the CSV, Markdown and HTML credits from the saved manifest before syncing D: sidecars. Custom manifests used by offline tests do not modify the web credits. The sidecar updater replaces only content matching a known prior generated hash and keeps a verified backup; user-edited or unknown sidecars are left untouched.

## Video demos

`data/videos.js` supplies `window.ATOM_VIDEOS`, an array of `{id, src, poster, width, height, durationSeconds, fps, title, description, captureMethod, provenance}`. `title` and `description` contain `cs` and `en` strings; asset paths are relative to `web/`. The capture pipeline may also provide `data/videos.json` for server-side use. Video assets are H.264 MP4 with poster images. The page works from `file://` and shows an unavailable message when the manifest is absent or empty. Selecting a poster opens an enlarged player and starts playback. Closing it pauses playback and unloads the video; the player provides controls and previous/next buttons.

Regenerate the captures, encoded videos, posters and manifests with `powershell -NoProfile -File scripts/Update-ProductVideos.ps1 -Jobs 1`. Outputs are written to `web/assets/videos` and `web/data/videos.js` / `web/data/videos.json`. Use `-RawDir .local/product-video-raw-2026-11-16-sidebar-launch` to preserve earlier raw capture evidence in a separate directory. Use `-CheckOnly` to validate existing outputs, or `-SkipCapture` to encode existing captures; `-SkipCapture` fails when the source identity is stale.

The encoder can be installed locally with `python -m pip install --target .local/video-tools imageio-ffmpeg==0.8.1`. This is a build tool only, is not included in the viewer bundle, and does not require a global or system installation.
