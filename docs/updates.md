# Application updates

ATomImageViewer uses GitHub Releases. Automatic checking starts after the viewer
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
non-interactive private key file. Keep the private key in the release secret
store. Do not commit it. The release workflow signs the exact EXE and DEB after
packaging and verifies both signatures against the key that was embedded in the
viewer. The signatures bind the bytes to the version and filename. Existing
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
