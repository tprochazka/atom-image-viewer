# Application updates

ATom Image Viewer uses GitHub Releases. Automatic checking starts after the viewer
has opened, is enabled by default, and repeats daily while the viewer is open.
The Stable channel considers full releases. Including prereleases also
considers beta tags. The newest compatible release is selected for the running
OS and CPU, and the dialog shows release notes since the installed version.
The viewer normally downloads a package only after confirmation. Windows also has
an opt-in setting to download updates and install them at normal shutdown.

## Release signing

For in-app installation on Windows and Linux, configure the GitHub Actions
repository variable `ATOM_UPDATE_PUBLIC_KEY` with the Minisign public key (the
base64 line) and the secret `ATOM_UPDATE_PRIVATE_KEY` with the compatible
non-interactive Ed25519 private key file. Keep a separately encrypted, tested
backup of the private key outside Git and GitHub. GitHub Actions only provides
the secret to the workflow and cannot export its value for recovery. Keep the
same signing key for future updates because installed versions trust the embedded
public key. The tagged release workflow requires both credentials. It signs
the Windows EXE, Linux DEB, and all four optional codec archives after packaging.
It verifies the signatures against the public key embedded in the viewer. The signatures bind the bytes to the version and filename. Existing
unsigned releases and local builds without the key link to the GitHub release.

On Windows, the viewer closes normally and the updater installs the verified EXE,
then starts it again for a manually requested update. Automatic updates leave
it closed. The standard
all-users installation asks for Windows consent when it needs administrator
rights. On Linux the viewer opens the verified DEB in the desktop package
installer. The desktop's DEB file association determines which installer opens.
No additional APT repository is required.

## macOS

The same architecture-specific ZIP serves as a manual download and a Sparkle
update. A release using Sparkle needs the following GitHub configuration:

- `ATOM_SPARKLE_TOOLS_URL` and `ATOM_SPARKLE_TOOLS_SHA256` identify a pinned HTTPS
  ZIP containing a signed, universal `AtomViewerUpdate.app`, the matching
  `sign_update` tool, and the Sparkle `LICENSE` at its root.
- Build the helper from [Sparkle's CLI source and instructions](https://sparkle-project.org/documentation/sparkle-cli/),
  under a bundle identifier controlled by ATomSoft. Keep the executable name
  `sparkle` in its Contents/MacOS directory.
- Set `ATOM_SPARKLE_PUBLIC_KEY` to the public key for the app's Info.plist and
  `ATOM_SPARKLE_PRIVATE_KEY` to the matching exported key as an Actions secret.

The packaging job checks the helper, embeds it in the app, and signs the
resulting ZIP for Sparkle. It publishes a small version-specific appcast
alongside the ZIP. Sparkle fetches it only after the user confirms the update.
Install the first enabled release manually, then verify an upgrade to a second
signed release on both architectures. Test the Apple Developer ID and
notarization path with the embedded helper before relying on it in production.
Without the helper or appcast, the viewer links to the GitHub release that contains the ZIP.


### Optional codec packs

If the built-in and system decoders cannot open a photo and an optional codec
supports its format, the viewer offers the pack for the current platform.
The release metadata supplies the download size. The installation button shows
progress, downloads the archive to a temporary directory, verifies its publisher
signature, and adds missing modules to the normal codec directory. Existing modules
are left in place during this operation because they might already be loaded.
The viewer clears failed thumbnail requests and retries the active image without
restarting. Folder scans include these formats before the optional codecs are installed.

While updating the application, the viewer checks whether an optional codec
pack is installed. Releases publish a revision of the codec sources, build
script, locked dependencies and target. The updater skips the ZIP when the
installed pack already has that revision and contains every module. It
downloads and verifies changed or previously unmarked packs when the
release provides a publisher signature. The target application version
applies a verified pack before loading codecs. On Windows and Linux, the download
button counts the application and codec bytes together when both are needed.
On macOS, Sparkle reports the application download separately. An older release
without signatures still supports a manual download.

On macOS, the installed modules live in the per-user Application Support
directory outside the application bundle. The tagged workflow can sign the app
and both codec architectures with the same Developer ID Application identity.
Set the repository variable `ATOM_MACOS_DEVELOPER_ID` and provide the
`ATOM_MACOS_SIGNING_CERTIFICATE` (base64 PKCS#12), `ATOM_MACOS_SIGNING_PASSWORD`,
and `ATOM_MACOS_NOTARY_CREDENTIALS` (JSON fields `apple_id`, `team_id`, and
`password`) secrets. The Apple signature controls whether macOS loads the
library. The separate Minisign signature authenticates the codec ZIP before
the viewer extracts it.

The [optional codec installation smoke workflow](../.github/workflows/codec-install-smoke.yml)
uses an isolated user directory on Linux x64 and both macOS architectures.
It starts with a failed decode, downloads a digest-pinned public test bundle,
installs it, and checks that the same viewer displays the image. This test
covers native module loading and same-process reload. It does not replace
acceptance of the Developer ID-signed, notarized package under Gatekeeper.
