# Private folders

While locked, the viewer hides images inside protected folders. In the folder tree, a protected root can still appear with a lock icon. The viewer can unlock it with a PIN of 4 to 128 digits. The configuration stores protected paths and a salted Argon2id PIN hash.

By default, unlock lasts for the current app session. You can optionally remember it after the viewer closes. The app protects that grant using Windows DPAPI, macOS Keychain, or a Linux Secret Service when available. Choose **Lock now** to revoke remembered access.

System authentication is optional. Windows Hello requires Windows 11 (build 22000 or newer) and a configured device. On macOS, availability depends on the system authentication configuration. You can use the PIN on all platforms.

The viewer records a protected folder's canonical location when you add it. Once verified, an unrelated network folder does not need to be reachable to open a local photo. A symlink pointing into the protected location is covered by the same rule. On Linux and macOS, older profiles verify existing locations in the background. Until a location can be verified and saved, a slow or unavailable network folder can still delay access checks.

The viewer's privacy controls apply inside this app. Use filesystem permissions and disk encryption to protect the files from other programs or accounts.
