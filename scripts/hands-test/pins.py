#!/usr/bin/env python3
"""What `crates/zack-cli/src/agent.rs` pins of a new Pi: for each archive in a folder its digest and the one of the
tree that Zack makes of it, as `door::tree_digest` counts it. Take the archives from the release and compare them with
its SHA256SUMS first.

    pins.py <folder with the archives>
"""

import hashlib
import json
import pathlib
import sys
import tarfile
import zipfile

OURS = (b'"configDir": ".pi"', b'"name": "zack",\n\t\t"configDir": ".zack"')


def content(archive):
    """Every file of an archive by its path below `pi/`."""
    if archive.suffix == ".zip":
        with zipfile.ZipFile(archive) as packed:
            return {("pi/" + one.filename): packed.read(one) for one in packed.infolist() if not one.is_dir()}
    with tarfile.open(archive) as packed:
        members = packed.getmembers()
        assert all(one.isfile() or one.isdir() for one in members), "a link or something stranger"
        return {one.name.removeprefix("./"): packed.extractfile(one).read() for one in members if one.isfile()}


def tree(archive):
    files = content(archive)
    package = files["pi/package.json"]
    assert package.count(OURS[0]) == 1
    files["pi/package.json"] = package.replace(*OURS)
    found = {}
    for name, body in files.items():
        parts = tuple(name.split("/"))
        found[parts] = hashlib.sha256(body).hexdigest()
        for end in range(1, len(parts)):
            found[parts[:end]] = "folder"
    between = "\\" if archive.suffix == ".zip" else "/"
    entries = (f"{json.dumps(between.join(parts))}: {json.dumps(what)}" for parts, what in sorted(found.items()))
    return hashlib.sha256(("{" + ", ".join(entries) + "}").encode()).hexdigest()


for archive in sorted(pathlib.Path(sys.argv[1]).glob("pi-*")):
    print(archive.name, hashlib.sha256(archive.read_bytes()).hexdigest(), tree(archive))
