#!/usr/bin/env bash
set -euo pipefail

# The server exists only on a fresh macOS Actions VM and exports one synthetic fixture to localhost.
[[ ${RUNNER_ENVIRONMENT:-} == github-hosted && ${RUNNER_OS:-} == macOS ]]
scratch=$(mktemp -d "${RUNNER_TEMP}/atom-nfs.XXXXXX")
scratch=$(cd "$scratch" && pwd -P)
mkdir "$scratch/export" "$scratch/mount"
export TMPDIR="$scratch"
export_dir="$scratch/export"
mount_dir="$scratch/mount"
exports_created=false
server_touched=false
mounted=false
cleanup() {
    if $mounted; then sudo /sbin/umount "$mount_dir" || true; fi
    if $server_touched; then sudo /sbin/nfsd stop || true; fi
    if $exports_created; then sudo rm -f /etc/exports; fi
}
trap cleanup EXIT

if [[ ! -e /etc/exports ]]; then
    printf '%s -mapall=%s 127.0.0.1\n' "$export_dir" "$(id -u):$(id -g)" > "$scratch/exports"
    sudo install -m 0644 "$scratch/exports" /etc/exports
    exports_created=true
    sudo /sbin/nfsd checkexports
    server_touched=true
    sudo /sbin/nfsd start || true
    if python3 - "$export_dir" "$mount_dir" <<'PY'
import subprocess, sys, time
source, target = sys.argv[1:]
for attempt in range(3):
    try:
        result = subprocess.run(['sudo', '/sbin/mount_nfs', '-o', 'vers=3,tcp,resvport,nolocks,soft,retrycnt=1,timeo=10,retrans=2', f'127.0.0.1:{source}', target], timeout=15)
        if result.returncode == 0:
            sys.exit(0)
    except subprocess.TimeoutExpired:
        print('NFS mount timed out', flush=True)
    time.sleep(2)
sys.exit(1)
PY
    then
        mounted=true
        mount | grep -F " on $mount_dir "
        printf 'synthetic write check\n' > "$mount_dir/check.txt"
        cmp "$mount_dir/check.txt" "$export_dir/check.txt"
        export ATOM_PROBE_NFS_MOUNT="$mount_dir"
    else
        sudo /sbin/nfsd status || true
        echo 'ATOM_PROBE nfs_setup=mount_failed; running local control only'
    fi
else
    echo 'ATOM_PROBE nfs_setup=existing_exports; running local control only'
fi

if ! $mounted; then
    echo 'NFS is required for the fixed build regression test' >&2
    exit 1
fi
ATOM_PROBE_VERIFY_FALLBACK=1 \
    cargo test --locked --lib review_probe_rename_and_deletion_on_macos -- --ignored --nocapture
ATOMIMAGEVIEWER_TEST_MOVE_VOLUME="$mount_dir" ATOMIMAGEVIEWER_TEST_NETWORK_VOLUME=1 \
    cargo test --locked --lib mounted_volume_move_and_undo_preserve_both_photos -- --ignored --nocapture
