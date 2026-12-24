# ATomImageViewer project workflow

## Release after testing

- After completing a code change and its relevant successful checks, automatically build and deploy the release with `Build-Release.ps1` to `%LOCALAPPDATA%\Programs\ATomSoft\ImageViewer\ATomImageViewer.exe`. The user explicitly requested this as the normal workflow; do not ask for routine release approval again.
- The user has authorized gracefully closing this viewer when required for an update. Preserve its settings, close it normally, and update the stable installation and Start menu shortcut. Do not force-kill the viewer or touch unrelated applications as part of this rule.
- Verify that the installed executable matches the built/package executable. Report the actual deployment status and any remaining runtime limitations; a successful build alone is not a deployment.
- If a real blocker prevents safe deployment, finish the package and report the blocker clearly instead of claiming that the installed application is current.
- Documentation-only changes do not require rebuilding an unchanged executable.

## Website releases

- Whenever publishing a new beta executable on the product website, update the version next to the app name in the header and the version and build timestamp below the download button in `web/index.html`. Use the version and timestamp of the exact executable being published. Keep the timestamp formatted according to the browser's locale. Publish the updated page with the executable and verify that both version labels match the downloadable build.

## Project records

- Keep `specification.html`, `analysys.html`, and `tasks.html` current locally through `.internal-docs/documents.py`. The internal documents and evidence are intentionally outside Git.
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

## Design contract for new and updated UI

Detailed requirements and the history of design decisions are kept locally in `.internal-docs/`, in `specification.html`, `ux-proposal.html`, and `analysys.html`. This contract applies to every new component, even when the user does not repeat it. Newer explicit user requirements take precedence over historical mockups.

### Shared visual language

- Use the existing `theme` palette, shared widgets, icons, and typography. Style egui forms with the shared components. Keep checkbox, close-button, button, and surface styles consistent across features.
- Respect light and dark themes, the default, system and custom palettes, font size, UI zoom, and Windows DPI. Use logical points for dimensions so they follow the active scale.
- Body and explanatory text share a readable base size of 14 points by default and respect the user's font setting. Use the secondary text color for explanations. Give headings a clear hierarchy.
- Equal controls share dimensions, padding, and spacing. Center text and controls vertically using their actual rectangles. Align both edges of cards, fields, and dividers. Fit backgrounds to the content and keep the content within them.
- Align checkbox explanations with the start of the label. Use a consistent checkbox size, a darker or otherwise distinct fill, and a subdued border. The checkmark uses the theme accent and has clearance from the border.
- Group related actions and leave visible space around separators. Show each action once across concurrently visible panels.
- Leave at least 8 logical points between standalone buttons. Reserve zero spacing for the interior of a joined segmented control. Keep that spacing local to the segment group so column layouts and forms retain their normal gaps. Verify actual response rectangles in regression UI tests at normal and larger font sizes and DPI.
- Present segmented controls as one control with several states. Round the top corners of tabs, keep the bottom edge straight, and extend the accent underline or rule across the panel width.

### Dialogs and secondary panels

- Use the shared `widgets` components for new confirmation and input dialogs and align existing dialogs when editing them. Dialogs normally have 20 logical points of inner padding and a radius of 12. Compact tooltips and bubbles use their own shared style.
- Separate the header, body, and footer. Always put a subtle horizontal divider above the footer buttons with vertical spacing around it, normally 12 points. Align the buttons on the right with a consistent gap, normally 8 points. The default order is the primary action followed by Cancel or Close. Honor any explicit order agreed for a specific dialog.
- Give the primary action clear emphasis. Label a permanent overwrite explicitly and require deliberate activation. Use the shared close icon, aligned in the upper-right corner.
- Floating confirmation and input dialogs use `widgets::dialog_header`, `dialog_frame`, and `dialog_footer`, including unlock, rename, and confirmations. The glass-backed settings, photo info, and slideshow panels share the header and dragging behavior and retain stable geometry, scrolling, and navigation groups. Use the shared header in place of the default gray `egui::Window` title. Dragging starts in the header area outside the close button and content. Preserve a manually chosen position while the dialog is open and keep its header and close control reachable after resizing. Discard the temporary position when the dialog closes.
- Escape closes one active layer per press, starting with the topmost menu or confirmation, then the current mode or panel, and finally the viewer. For example, close crop confirmation, then crop mode, then the viewer. Escape works while a text field has focus.
- Settings, photo info, and slideshow panels size themselves from the window. Keep their geometry stable across categories, photo names, and source counts. In a normal window, leave equal gaps from the upper UI or info bubble and the lower filmstrip. In a small window, extend the panel toward the usable edges, scroll the body vertically, and keep the footer accessible.
- Keep the filmstrip, active folder, and active photo stable when opening a secondary dialog unless the action itself requires a change. Blur only the rectangle beneath the panel and only when transparency is enabled. Keep the toolbar backdrop stable during transitions.
- Inputs have stable width, vertically centered text, visible focus, and the correct cursor. Use the pointer over the clear icon. Focus the proposed filename and accept it with Enter. Shorten long paths in the middle based on measured width and show the full path in a tooltip. Omit the technical `\\?\` and `\\?\UNC\` prefixes from user-facing paths.

- The compact contextual crop help is an exception. Put the close icon at the upper left without reserving a separate row. Size the box to its longest current content. Leave room for the close icon on the first row and use the full width on later rows. Keep the help text and shortcut chips right-aligned.

- Show form validation at the affected field or group. Use a readable, specific error and a red outline on the invalid input. Clear stale validation when the value changes. Changing existing data requires a valid explicit confirmation.

### Mouse, keyboard, and menus

- Give every control distinguishable hover, active, disabled, and keyboard focus states. Use a continuous white keyboard focus outline that stays fully visible even in light themes. Use a dark backing where needed for contrast. Keep hover visually distinct from selection.
- Focus never triggers an action or switches modes. Enter, Space, and clicking activate the control. F6 and Shift+F6 cycle through large visible regions and restore their last valid focus, skipping hidden and disabled regions. See the [Windows F6 convention](https://learn.microsoft.com/en-us/windows/apps/develop/input/keyboard-interactions#f6-key). Tab and Shift+Tab traverse individual form controls. A photo grid, tree, toolbar, or segmented control is a composite with one tab stop. Tab from a text input goes to the next control in its group. Arrow keys move to the closest control in the requested direction, including across region boundaries. In text fields, horizontal arrows remain available for editing. F6 stays inside a modal dialog and triggers no other command.
- The white focus outline also applies to search and all other text fields. Use `widgets::text_input` for native editing, clipboard handling, and accessibility. An invalid field's red outline takes precedence. Text selection may still use the palette accent.
- Control spacing and typography centrally through egui `Style::spacing` and `TextStyle::{Body, Button, Heading}`. Reuse these values as the source for base spacing and fonts. Use `item_spacing` between related controls and the shared `window_margin` for frames. The helpers in `ui_design` derive larger group and section gaps from the base spacing. Use the secondary color for explanatory text. Keep icon, image, and border dimensions independent of spacing tokens. Put the primary footer action on the right and its status on the left of the same row.
- All menus share keyboard behavior. Up and Down move through items. Enter or Space activates. Escape closes the menu. Left and Right close it and move focus to the appropriate adjacent control. Right-align menu shortcuts in the secondary color.
- For a button with visible text, show the shortcut or genuinely additional information in its tooltip. An icon-only button shows the action name and the current shortcut. Read shortcuts from configuration for all help.
- Use native system dialogs where appropriate, such as for choosing a folder. Keep the standard window controls consistent with Windows behavior. Show the title and app icon in windowed mode only.
- The top toolbar switches among Active Folder, Favorites, and Slideshow. Gallery is a separate toggle, followed by Full Screen, Settings, and the overflow menu. Keep the filmstrip and overflow free of controls already visible on the toolbar. Group photo operations in the bottom toolbar and preserve their order and grouping in the card context menu.
- Align Open With icons in one column and use a shared fallback icon. List recently used apps first, followed by a divider and other handlers. Offer relevant handlers for the actual format. Classify apps as editors or viewers only when supported by reliable information.
- A fresh profile opens in a maximized window with pinned controls. Restore the user's window mode and pinned visibility on subsequent launches. In a Windows window, the whole title bar reveals the toolbar and the photo info bubble has its own area below it. Where the toolbar floats, split its reveal region from photo info halfway between their facing edges. Keep the bottom hover regions for the toolbar and filmstrip. Pinned visibility and automatic reveal are distinct states. The first-use hint reads the configured shortcut and stops appearing once the user has learned how to reveal the controls.

### Gallery, filmstrip, and photos

- Use the same gallery margins in Active Folder, Favorites, and Slideshow. Keep the header outside the scrolling grid and align the file count with the cards' right edge. Hold checkbox positions steady as the count changes. Format numbers and dates using the locale, including digit grouping.
- Resize thumbnails in whole-column steps to preserve equal side margins. Remember filename-label visibility and the last thumbnail size. Filter as the user types and highlight matching text in filenames. Preserve keyboard focus when switching between gallery and detail.
- Fit the gallery header and toolbar to measured content. Collapse the checkboxes into a menu first, then collapse search to an icon as space requires. On the toolbar, hide labels first and retain icons. Keep the overflow menu reachable. Add a row only when requested. Shorten the path after using available space and collapsing lower-priority controls.
- Search, overflow, the sort selector, and the sort direction button share one height, including when collapsed. Check the actual control dimensions at normal and larger font sizes.
- Round card corners slightly. Distinguish keyboard focus, hover, and the photo open in detail. Show the tooltip on mouse hover as well. Center it below the card, or place it above when needed. Use equal padding, at most three lines, and the ellipsis character.
- While locked, the folder tree may display the root of a protected branch with a lock. Keep it collapsed and prompt for unlock on activation. A parent gallery shows accessible photos. Center the secondary-color Private Content message in Favorites only after confirming that all saved photos are locked.
- Indicate a favorite with a yellow star. On other cards, reveal the star on hover. Give it a contrasting outline and transparent or light fill without a circular background. Changes are visible immediately under the pointer. Animate the color and the short appearance and disappearance. The active Favorites button in the photo toolbar also uses yellow.
- Use a soft white selection glow that fades evenly around corners, meets the outline without a dark gap, and has no hard outer edge. It fades quickly near the outline and tapers more gradually outward. Bring it in after focus settles, with a quicker response to the mouse. Apply the same effect in the gallery and filmstrip.
- When opening the sidebar, keep the grid column count and resize the columns so photos stay in place. The sidebar is for Active Folder only. Align its top with the grid and use underlined tabs, the shared right-aligned close control, and a tree without vertical rules. Leaves without subfolders have no disclosure arrow.
- Keep photos clear of the sidebar handle and activate it only within its own area. Drag it to resize and collapse it by reducing the width to zero. Reopening uses the default width. When opened by keyboard, focus the active folder. Enter opens it and restores grid focus. Backspace in the gallery opens the parent folder.
- Let mouse scrolling move the grid freely. After a manual scroll, keyboard navigation begins from the visible region. Home and End go to the ends, and Page Up and Page Down move by a page. Hide the keyboard focus outline when focus leaves the grid.
- Keep the filmstrip still while the pointer is over it. Wait two seconds after the pointer leaves before returning to the active photo and cancel that return if it re-enters. Start at the correct position on first reveal. Synchronize the scroll and selection outline and center short filmstrips. Leave a gap above the scrollbar and show it persistently when the strip can scroll.
- Preserve image aspect ratio. When thumbnails are cropped, keep the top of portraits and the center of landscape images. Fit Between Panels reserves space only for pinned UI. Temporary mouse reveal keeps the image size and position stable. Manual zoom and pan can use the whole canvas.
- The photo info bubble shows the full path once. The second row is right-aligned and contains the capture date or last modification date, then resolution, then position and total. Use readable labels without repeating filenames or exposing technical EXIF identifiers.
- The slideshow uses a single list of sources. Each source card shows an enable control, the full path shortened to fit, position, progress, weight, and sort order. Use consistent card dimensions and padding, a visible edge marker for the active source, and a subdued state for an unavailable source. Put secondary actions in overflow and give Start a prominent play icon. Use one segmented control for Manual and Automatic. Manual mode disables the interval. Show local progress for long scans or shuffles.
- Display positions starting at 1 and distinguish the position from the number of items remaining. Keep technical scheduler and index details out of the regular UI unless they help with a decision. Show actual playback order in the slideshow filmstrip and grid.
- Move Photo allows a typed path, a native folder picker, and Recent and Favorite Folders tabs. Recent is the default. Underline the tabs and put each numeric shortcut inside its destination button before the folder icon. Provide a separate trash icon for removing recent destinations. Keep height stable when switching tabs and scroll long lists. After a move, stay in the original album. On collision, show both photos with resolution, date, and synchronized zoom. Overwriting requires explicit action.

### Animation, loading, and visual acceptance

- Use a quick ease-in with a damped finish. Avoid jumps, flicker, the reappearance of the preceding photo, or layers moving out of sync. Use symmetrical fades. Keep the UI animation preference independent of photo transitions.
- Keep button availability stable during normal photo navigation. Clearly disable actions that a file genuinely does not support, such as cropping an animated GIF.
- At launch, prioritize the photo before UI, scans, and decorations. Delay progress and placeholders long enough to show them only for meaningful waits. Reserve the empty welcome screen for a launch without a photo to load.
- Keep animated progress indicators active as functional feedback even when UI state transitions are disabled.
- Enter the gallery immediately via G, Backspace, or its button, including during collection loading. Show the current root, the actual subfolder setting, and loading progress in the gallery. Never show stale photos from another collection or change saved recursion because a drive is slow. Closing the waiting gallery cancels its open request. A late result must respect that cancellation.
- A snackbar is an independent, readable layer. It stays available when controls are hidden and allows continued interaction. Vertically center text and buttons and reuse the shared feedback component and animation.
- On delete or move, animate the photo being removed and remove its thumbnail. Select the next item according to the last navigation direction. Favorites and Play/Pause use the same prominent animated feedback in the center. Prefer a white icon and use black only over very light image areas. Make the end of the list and wraparound recognizable while controls are hidden.
- Crop uses the same toolbar background and grouping as the viewer and occupies the title area in windowed mode. Allow panning under the UI. Visibly mark the active corner or edge and support the arrow keys. Help is concise, contextual, right-aligned, and dismissible, with mouse icons for buttons. Saving defaults to non-destructive crop metadata. Permanent overwrite has its own confirmation.
- Before completing a design change, inspect captures of the actual Rust UI in light and dark themes, at normal and small sizes, and at higher DPI or zoom. Check focus, hover, scroll, and footer access. Verify the small layout in the small window. Inspect the visual result in addition to build results and rectangle assertions.
- Label offscreen captures as such and report native visual acceptance and performance separately. Use isolated profiles and a licensed demo collection to keep personal paths and photos out of published material. Stop temporary test servers and computer control after use.
