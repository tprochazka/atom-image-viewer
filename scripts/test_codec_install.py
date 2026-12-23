"""Build and run the native codec install smoke without changing user directories."""
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tempfile


ROOT = Path(__file__).resolve().parents[1]
# Published digests for the historical release used only by the 0.8.99 smoke.
PINS = {
    ("Linux", "x86_64"): "3bae43ed0a08f4e81aca31d7639b229917ade240a696ef7e18d71c173aa57166",
    ("Darwin", "arm64"): "7c604e7a23bc296c7332879b347608973a11075c1912b7a9354987320c60ab67",
    ("Darwin", "x86_64"): "8bc1921eea85dc5c54e8963ccde2f68725506076e368d50c19c5346310e3aaac",
}
TEST = "viewer::missing_codec::install_codec_and_retry_photo_in_the_same_viewer"


def main():
    key = (platform.system(), platform.machine())
    env = dict(os.environ, ATOM_BUILD_VERSION="0.8.99", ATOM_CODEC_TRIAL_090_SHA256=PINS[key])
    build = subprocess.run(
        ["cargo", "test", "--locked", "--lib", "--no-run", "--message-format=json"],
        cwd=ROOT, env=env, text=True, stdout=subprocess.PIPE,
    )
    messages = [json.loads(line) for line in build.stdout.splitlines()]
    for item in messages:
        if item.get("reason") == "compiler-message":
            print(item["message"].get("rendered") or item["message"]["message"], file=sys.stderr)
    build.check_returncode()
    binaries = [
        item["executable"] for item in messages
        if item.get("reason") == "compiler-artifact" and item["target"]["name"] == "atom_image_viewer"
        and item.get("executable") and item["profile"]["test"]
    ]
    if len(binaries) != 1:
        raise RuntimeError(f"Expected one test binary, found {len(binaries)}")
    root = ROOT / ".local" / "updates-codecs"
    root.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="platform-smoke-", dir=root) as work_dir:
        work = Path(work_dir)
        home = work / "home"
        home.mkdir()
        scratch = work / "tmp"
        scratch.mkdir()
        binary = work / "codec-install-smoke"
        shutil.copy2(binaries[0], binary)
        test_env = dict(
            os.environ,
            HOME=str(home), XDG_DATA_HOME=str(home / "data"), XDG_CONFIG_HOME=str(home / "config"),
            TMPDIR=str(scratch),
            ATOM_CODEC_INSTALL_SMOKE_IMAGE=str(ROOT / "codecs/tests/fixtures/synthetic.jxr"),
        )
        subprocess.run(
            [binary, "--ignored", "--exact", TEST, "--nocapture"],
            cwd=ROOT, env=test_env, check=True,
        )
        if list(scratch.glob("atomviewer-codecs-*")):
            raise RuntimeError("The installer left a temporary codec download behind")


if __name__ == "__main__":
    main()
