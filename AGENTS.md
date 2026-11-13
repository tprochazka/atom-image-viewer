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

## Automated quality checks

- Run `scripts/Test.ps1` for the shared automated pipeline: rustfmt check, strict Clippy, Rust tests and offline PowerShell/Python tool tests. Failures must block packaging and deployment, including `Build-Release.ps1 -SkipBuild`.
- Keep native GUI observations, optional ignored tests, security dependency audits and real performance measurements distinct from this offline pipeline. Do not claim those checks passed merely because the pipeline passed.

## Performance monitoring

- Before editing performance-sensitive code, freeze the last known-good executable and its dependencies and metadata; never overwrite the original baseline or silently replace it to hide a failure.
- Use the existing Measure-Startup Pilot and randomized Measure workflow on a quiet machine under matched conditions. Avoid surprise native viewer launches while the user is busy. Record renderer, fixture hashes, monitor and DPI, animations and cache regime; compare cold attempts and warm runs separately.
- Distinguish CPU-ready, GPU upload, and onscreen observation. Functional diagnostics are not performance measurements. Record unmeasured metrics as unmeasured, never as a performance pass.
- Compare complete paired reports with scripts/Compare-Performance.ps1; by default the result is written to .local/performance/latest-comparison.json. A matching report with regression, inconclusive, or incomparable status blocks release; no report for the current executable means performance is unmeasured, not passed. A known regression blocks release; investigate an inconclusive comparison. A statistical pass is not proof that no regression exists. Preserve the automatic release workflow above after relevant checks; documentation-only edits do not require code benchmarks.
- New measurement runs record the actual renderer and profile, monitor identity and per-window DPI, and animation state for both roles in metadata.comparison_context; missing or mismatched evidence makes a run incomparable. Existing reports are evidence and must not be retroactively supplemented with invented or unverified conditions. Older reports without these conditions are incomparable; no performance baseline is calibrated merely by functional GUI trials.
