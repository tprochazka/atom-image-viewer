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
    if [[ -f "$scratch/original-files.rs" ]]; then cp "$scratch/original-files.rs" src/files.rs; fi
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

cargo test --locked --lib review_probe_rename_and_deletion_on_macos -- --ignored --nocapture | tee "$scratch/original-results"
probe_move() {
    local variant=$1 status=0
    ATOMIMAGEVIEWER_TEST_MOVE_VOLUME="$mount_dir" ATOMIMAGEVIEWER_TEST_NETWORK_VOLUME=1 \
        cargo test --locked --lib mounted_volume_move_and_undo_preserve_both_photos -- --ignored --nocapture || status=$?
    echo "ATOM_PROBE move_and_undo_variant=$variant exit=$status"
}
if $mounted; then probe_move original; fi

if grep -Eq 'volume=nfs .*raw_rename_errno=45 hard_link_errno=0 wrapper_errno=45' "$scratch/original-results"; then
    echo 'ATOM_PROBE variant=include_darwin_enotsup_in_hard_link_fallback'
    cp src/files.rs "$scratch/original-files.rs"
    python3 - <<'PY'
from pathlib import Path
path = Path('src/files.rs')
source = path.read_text()
old = 'Some(libc::EINVAL | libc::ENOSYS | libc::EOPNOTSUPP)'
assert source.count(old) == 1
path.write_text(source.replace(old, 'Some(libc::EINVAL | libc::ENOSYS | libc::EOPNOTSUPP | libc::ENOTSUP)'))
PY
    ATOM_PROBE_VERIFY_FALLBACK=1 \
        cargo test --locked --lib review_probe_rename_and_deletion_on_macos -- --ignored --nocapture
    probe_move fallback
    echo 'ATOM_PROBE variant=also_use_same_no_replace_path_for_publishing_move_copies'
    python3 - <<'PY'
from pathlib import Path
path = Path('src/files.rs')
source = path.read_text()
old = '''    if portable {
        persist_staged_file(staged, destination)
    } else {
        staged
            .persist_noclobber(destination)
            .map_err(|error| error.error)
    }
'''
new = '''    #[cfg(target_os = "macos")]
    if !portable {
        let mut staged = staged;
        rename_no_replace(&staged, destination)?;
        staged.disable_cleanup(true);
        return Ok(());
    }
''' + old
assert source.count(old) == 1
path.write_text(source.replace(old, new))
PY
    probe_move fallback_and_publication
fi
