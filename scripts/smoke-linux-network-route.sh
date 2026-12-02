#!/usr/bin/env bash
# Optional Linux integration test. Requires /dev/fuse, libfuse3-dev and
# permission to create a private user/mount namespace.
set -euo pipefail
cd "$(dirname "$0")/.."
scratch="$(mktemp -d)"
trap 'rm -rf -- "$scratch"' EXIT

cat > "$scratch/blocked.c" <<'C'
#define FUSE_USE_VERSION 31
#include <errno.h>
#include <fcntl.h>
#include <fuse.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static int attributes(const char *path, struct stat *info, struct fuse_file_info *file) {
    (void)file;
    memset(info, 0, sizeof(*info));
    if (strcmp(path, "/") == 0) {
        info->st_mode = S_IFDIR | 0700;
        info->st_nlink = 2;
        return 0;
    }
    const char *entered = getenv("ATOMVIEWER_FUSE_ENTERED");
    const char *release = getenv("ATOMVIEWER_FUSE_RELEASE");
    if (!entered || !release) return -EIO;
    int marker = open(entered, O_CREAT | O_WRONLY, 0600);
    if (marker < 0) return -errno;
    close(marker);

    // Stay pending longer than the Rust assertions, with a bound if cleanup fails.
    for (int i = 0; i < 500 && access(release, F_OK) != 0; ++i) usleep(20000);
    return -ENOENT;
}

int main(int argc, char **argv) {
    static const struct fuse_operations ops = { .getattr = attributes };
    return fuse_main(argc, argv, &ops, NULL);
}
C

read -r -a fuse_flags <<< "$(pkg-config --cflags --libs fuse3)"
cc -Wall -Wextra -Werror "$scratch/blocked.c" -o "$scratch/blocked" "${fuse_flags[@]}"

for test in native_stalled_mount_does_not_delay_local_thumbnail \
            native_stalled_mount_preserves_cached_favorite_and_refreshes_local_metadata; do
    run="$(mktemp -d "$scratch/run.XXXXXX")"
    mkdir "$run/mount"
    ATOMVIEWER_FUSE_MOUNT="$run/mount" \
    ATOMVIEWER_FUSE_ENTERED="$run/entered" \
    ATOMVIEWER_FUSE_RELEASE="$run/release" \
    ATOMIMAGEVIEWER_CONFIG_DIR="$run/profile" \
    unshare -Ur -m --propagation private bash -euo pipefail -c '
        "$1" -o subtype=atomviewer-test -f "$ATOMVIEWER_FUSE_MOUNT" &
        helper=$!
        cleanup() {
            touch "$ATOMVIEWER_FUSE_RELEASE"
            if mountpoint -q "$ATOMVIEWER_FUSE_MOUNT"; then
                fusermount3 -u "$ATOMVIEWER_FUSE_MOUNT"
            fi
            wait "$helper"
        }
        trap cleanup EXIT

        for i in {1..100}; do
            mountpoint -q "$ATOMVIEWER_FUSE_MOUNT" && break
            kill -0 "$helper"
            sleep 0.05
        done
        mountpoint -q "$ATOMVIEWER_FUSE_MOUNT"
        cargo test --locked --lib "$2" -- --ignored --nocapture
    ' atomviewer-fuse-test "$scratch/blocked" "$test"
done
