# ATomImageViewer project workflow

## Release after testing

- After completing a code change and its relevant successful checks, automatically build and deploy the release with `Build-Release.ps1` to `%LOCALAPPDATA%\Programs\ATomSoft\ImageViewer\ATomImageViewer.exe`. The user explicitly requested this as the normal workflow; do not ask for routine release approval again.
- The user has authorized gracefully closing this viewer when required for an update. Preserve its settings, close it normally, and update the stable installation and Start menu shortcut. Do not force-kill the viewer or touch unrelated applications as part of this rule.
- Verify that the installed executable matches the built/package executable. Report the actual deployment status and any remaining runtime limitations; a successful build alone is not a deployment.
- If a real blocker prevents safe deployment, finish the package and report the blocker clearly instead of claiming that the installed application is current.
- Documentation-only changes do not require rebuilding an unchanged executable.

## Project records

- Keep `specification.html`, `analysys.html`, and `tasks.html` current through `docs/documents.py`.
- Distinguish automated checks, native GUI observations, and performance measurements.
- Stop and reset computer use immediately once it is no longer needed.
