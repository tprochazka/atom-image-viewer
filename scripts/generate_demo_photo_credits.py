#!/usr/bin/env python3
"""Generate deterministic attribution sidecars from the demo photo manifest."""

from __future__ import annotations

import csv
import html
import json
import re
from pathlib import Path
from urllib.parse import urlsplit


ROOT = Path(__file__).resolve().parents[1]
MANIFEST = ROOT / "web" / "data" / "demo-photos.json"
OUTPUT = ROOT / "web" / "data"
HEADERS = [
    "Category",
    "Pack status",
    "Display title",
    "Original file title",
    "Creator",
    "License",
    "License URL",
    "Source page",
    "Image URL",
    "Transformation",
    "SHA-256",
    "License note",
    "Exclusion reason",
]


def image_note(photo: dict[str, object]) -> str:
    image_url = str(photo.get("imageUrl", ""))
    size = re.search(r"/(\d+)px-", urlsplit(image_url).path)
    if size:
        return f"Commons-provided {size.group(1)} px resized rendition; no local pixel edits."
    return "Original Commons upload; no local pixel edits."


def main() -> int:
    manifest = json.loads(MANIFEST.read_text(encoding="utf-8"))
    rows: list[tuple[str, ...]] = []
    markdown = [
        "# Demo photo credits",
        "",
        "Active and excluded source records are listed. Status `excluded` entries remain only to prevent restoring the same source photo or rendition. Excluded files are not included in the active D: demo tree or active web gallery.",
        "",
        "CC BY requires attribution; CC BY-SA also requires applicable share-alike terms for adaptations or redistribution. Public-domain status is recorded per source page. Wikimedia Commons is the repository, not an endorsement of this application.",
        "",
        "Every local copy is the Commons-provided resized rendition or original upload; there are no local pixel edits. Website previews may resize or crop for display; the source license still applies.",
        "",
    ]
    for category in manifest["categories"]:
        markdown.extend((f"## {category['name']}", ""))
        for photo in category["photos"]:
            status = photo.get("status", "active")
            transform = image_note(photo)
            license_note = photo.get("sourceLicenseNote", "")
            rows.append(
                (
                    category["name"],
                    status,
                    photo["title"],
                    photo.get("originalFilename", ""),
                    photo["creator"],
                    photo["license"],
                    photo["licenseUrl"],
                    photo["sourcePage"],
                    photo["imageUrl"],
                    transform,
                    photo.get("sha256", ""),
                    license_note,
                    photo.get("exclusionReason", ""),
                )
            )
            line = (
                f"- **{photo['title']}** — {photo['creator']} "
                f"[{photo['license']}]({photo['licenseUrl']}); "
                f"[source page]({photo['sourcePage']}); "
                f"[image URL]({photo['imageUrl']}). Status: {status}. {transform}"
            )
            if license_note:
                line += f" License note: {license_note}"
            if photo.get("sha256"):
                line += f" SHA-256: `{photo['sha256']}`."
            if photo.get("exclusionReason"):
                line += f" Exclusion: {photo['exclusionReason']}"
            markdown.extend((line, ""))

    with (OUTPUT / "photo-credits.csv").open("w", encoding="utf-8-sig", newline="") as stream:
        writer = csv.writer(stream)
        writer.writerow(HEADERS)
        writer.writerows(rows)
    (OUTPUT / "photo-credits.md").write_text("\n".join(markdown), encoding="utf-8")

    html_parts = [
        '<!doctype html><html lang="en"><meta charset="utf-8">',
        "<title>Demo photo credits</title>",
        "<style>body{font:16px/1.5 system-ui,sans-serif;max-width:1100px;margin:2rem auto;padding:0 1rem}table{border-collapse:collapse;width:100%;font-size:.9rem}th,td{border:1px solid #ccc;padding:.4rem;text-align:left;vertical-align:top}th{position:sticky;top:0;background:#eee}</style>",
        "<h1>Demo photo credits</h1>",
        "<p>Active and excluded source records are listed. Excluded entries remain only to prevent restoring the same source photo or rendition. CC BY requires attribution; CC BY-SA may require share-alike for adaptations or redistribution. Public-domain status is recorded on each source page. Wikimedia Commons is not an endorsement of this application.</p>",
        "<p>Local copies are Commons-provided resized renditions or original uploads; no local pixel edits. Website previews may resize or crop for display. Source licenses still apply.</p>",
        "<table><thead><tr>",
    ]
    html_parts.extend(f"<th>{html.escape(header)}</th>" for header in HEADERS)
    html_parts.append("</tr></thead><tbody>")
    for row in rows:
        cells = []
        for index, value in enumerate(row):
            safe = html.escape(str(value), quote=True)
            if index in (6, 7, 8) and value:
                safe = f'<a href="{safe}">{html.escape(str(value))}</a>'
            cells.append(f"<td>{safe}</td>")
        html_parts.append("<tr>" + "".join(cells) + "</tr>")
    html_parts.append("</tbody></table></html>")
    (OUTPUT / "photo-credits.html").write_text("\n".join(html_parts), encoding="utf-8")
    print(f"Generated credits for {len(rows)} manifest entries")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
