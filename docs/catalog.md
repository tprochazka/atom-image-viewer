# Slideshow catalog

The catalog stores relative native path bytes in `.atomviewer-slideshow.sqlite` under the chosen root. Paths round-trip losslessly on the platform where the catalog was created, so the catalog can move with the photos on the same platform. Windows and Unix use different native path encodings. The scan skips symbolic links.

A rebuild writes `.atomviewer-slideshow.sqlite.tmp` and publishes it only after a successful database commit. Close an open catalog before rebuilding it. The catalog reads EXIF dates on scans that request them and retains cached values where applicable. Missing dates sort as SQLite NULL. The Random sort uses per-photo keys already stored in the catalog and retains their order across reopen. **Shuffle** in the source menu explicitly replaces those keys. Rescans preserve keys for photos already in the catalog and assign a key to each new photo. The catalog position API is zero-based. The app also persists per-root playback cursors in the [user profile](configuration.md#files-inside-the-profile).

## Migrating legacy companions

Close the viewer before migrating names on disk. From the project root, run the
following commands for each photo tree. The first command previews the migration.

```powershell
./scripts/Rename-PhotoCompanions.ps1 -Root 'D:\Photos'
./scripts/Rename-PhotoCompanions.ps1 -Root 'D:\Photos' -Apply
```

The script recognizes `.lumenview.sqlite`, `.atomviewer.sqlite`, and
`.atomviewer.slideshow.sqlite` and renames them to
`.atomviewer-slideshow.sqlite`. It also migrates `photo.ext.atomimage.json`
crop files to `photo.ext.atomviewer.json`. It preserves existing destinations
and skips catalogs with SQLite recovery files. Pending delete and move artifacts
retain their original paths for recovery.

## Which photos enter the index

A scan predicate can exclude protected subtrees before traversal. Favorites can be synchronized from the application's favorites store and placed first with stable ordering. Before displaying an existing catalog entry, the viewer checks the current privacy policy again.

## Benchmark tool

`catalog-bench ROOT [--exif] [--db PATH]` reads the image tree and prints aggregate JSON timings and counts. Use `--exif` to include image metadata reads. With no `--db`, it creates its database in an isolated temporary directory and cleans it up on exit. Use `--db PATH` to retain the database at a new path. Existing databases are protected from overwrite.

