"""Replay only the pinned GPU deltas in temporary trees, never in a supplied checkout."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
PATCHES = ROOT / "patches"


def check(path, sha):
    if path.is_symlink() or hashlib.sha256(path.read_bytes()).hexdigest() != sha:
        raise ValueError(f"SHA-256 mismatch: {path.name}")


def replay(work, name, repo, record):
    dest = work / name
    dest.mkdir()
    files = record["replayed_sha256"]
    if any(Path(p).is_absolute() or ".." in Path(p).parts for p in files):
        raise ValueError("invalid replay input")
    git = ["git", "-C", str(repo)]
    rows = subprocess.check_output([*git, "ls-tree", "-rz", record["base"], "--", *files])
    for row in rows.split(b"\0"):
        if not row:
            continue
        meta, path = row.decode().split("\t", 1)
        mode, kind, blob = meta.split()
        if path not in files or kind != "blob" or mode not in ("100644", "100755"):
            raise ValueError(path)
        target = dest / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(subprocess.check_output([*git, "cat-file", "blob", blob]))
        target.chmod(int(mode, 8) & 0o777)
    subprocess.run(["git", "apply", "--no-index", "--whitespace=nowarn",
                    PATCHES / f"{name}.patch"], cwd=dest, check=True)
    found = {str(p.relative_to(dest)) for p in dest.rglob("*") if p.is_file() or p.is_symlink()}
    if found != set(files):
        raise ValueError(f"unexpected {name} paths")
    for path, sha in files.items():
        check(dest / path, sha)
        if name == "NativeMetal" and not path.endswith(".md"):
            check(ROOT / "Sources" / path, sha)
    print(name, len(files), "files verified")


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("native", type=Path)
    ap.add_argument("mesa", type=Path)
    args = ap.parse_args()
    inv = json.loads((PATCHES / "inventory.json").read_text())
    for path, sha in inv["files_sha256"].items():
        check(PATCHES / path, sha)
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        replay(work, "NativeMetal", args.native, inv["NativeMetal"])
        replay(work, "Mesa", args.mesa, inv["Mesa"])
        subprocess.run([sys.executable, "-B", PATCHES / "shaders/build_headers.py",
                        work / "headers"], check=True)
        for path, sha in inv["NativeMetal"]["regenerate_sha256"].items():
            check(work / "headers" / Path(path).name, sha)
        print("Shader headers verified")
        test = work / "NativeMetal/objc/NativeAdrenoMetalV2/test_bb_async_policy_host.cpp"
        subprocess.run(["clang++", "-std=c++17", "-Wall", "-Wextra", "-Werror",
                        "-fsanitize=address,undefined", test, "-o", work / "policy"], check=True)
        subprocess.run([work / "policy"], check=True)


if __name__ == "__main__":
    main()
