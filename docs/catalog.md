# Slideshow catalog

The catalog stores relative native path bytes in `.atomviewer-slideshow.sqlite` under the chosen root. Paths round-trip losslessly on the platform where the catalog was created; catalogs are portable between locations on the same platform, not between Windows and Unix. Symbolic links are not followed. A complete scan is written to a temporary database and replaces the old one only after a successful commit. Close an open catalog before rebuilding it. EXIF dates are read only when explicitly requested; missing values sort as SQLite NULL. Shuffle generates fresh random keys on each invocation and retains the resulting order across reopen. Position is zero-based and can be saved with `set_position`.

Close the viewer before migrating names on disk. From the project root, run the
following commands for each photo tree. The first command previews the migration.

```powershell
./scripts/Rename-PhotoCompanions.ps1 -Root 'D:\Photos'
./scripts/Rename-PhotoCompanions.ps1 -Root 'D:\Photos' -Apply
```

The script renames recognized `.lumenview.sqlite` and `.atomviewer.sqlite` catalogs to
`.atomviewer-slideshow.sqlite` and migrates
`photo.ext.atomimage.json` crop files. It preserves existing destinations,
skips catalogs with SQLite recovery files, and leaves pending delete and move
artifacts alone because recovery still depends on their original paths.

`catalog-bench ROOT [--exif] [--db PATH]` reads the image tree and stores its temporary database outside the tree. It prints aggregate JSON timings and counts only. EXIF mode reads image metadata; otherwise image content is not read. The benchmark does not modify the source tree.

A scan predicate can exclude protected subtrees before traversal. Favorites can be synchronized from application settings and stably placed first. The application must also check privacy before displaying an existing catalog entry.

