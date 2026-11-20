# Slideshow catalog

The catalog stores relative native path bytes in `.atomviewer.sqlite` under the chosen root. Paths round-trip losslessly on the platform where the catalog was created; catalogs are portable between locations on the same platform, not between Windows and Unix. Symbolic links are not followed. A complete scan is written to a temporary database and replaces the old one only after a successful commit. Close an open catalog before rebuilding it. EXIF dates are read only when explicitly requested; missing values sort as SQLite NULL. Shuffle generates fresh random keys on each invocation and retains the resulting order across reopen. Position is zero-based and can be saved with `set_position`.

`catalog-bench ROOT [--exif] [--db PATH]` reads the image tree and stores its temporary database outside the tree. It prints aggregate JSON timings and counts only. EXIF mode reads image metadata; otherwise image content is not read. The benchmark does not modify the source tree.

A scan predicate can exclude protected subtrees before traversal. Favorites can be synchronized from application settings and stably placed first. The application must also check privacy before displaying an existing catalog entry.

