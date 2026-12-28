#!/usr/bin/env python3
"""Writes THIRD-PARTY.txt: the licenses of everything the released programs contain.
Run it again after a dependency changed, on a branch that has the programs of all
three systems. It needs cargo and the network."""

import json
import pathlib
import re
import subprocess

TARGETS = {
    "Windows": "x86_64-pc-windows-gnu",
    "Mac": "aarch64-apple-darwin",
    "Linux": "x86_64-unknown-linux-gnu",
}


def packages(target):
    """The packages that end up in the program, without those only used to build it."""
    command = ["cargo", "metadata", "--format-version", "1", "--filter-platform", target]
    data = json.loads(subprocess.run(command, check=True, capture_output=True).stdout)
    nodes = {n["id"]: n for n in data["resolve"]["nodes"]}
    found, queue = set(), list(data["workspace_members"])
    while queue:
        package = queue.pop()
        if package not in found:
            found.add(package)
            for d in nodes[package]["deps"]:
                if any(k["kind"] is None for k in d["dep_kinds"]):
                    queue.append(d["pkg"])
    return [p for p in data["packages"] if p["id"] in found and p["source"]]


def texts(package):
    """Its license files. Of a choice that includes MIT, only that one."""
    folder = pathlib.Path(package["manifest_path"]).parent
    starts = ("license", "licence", "copying", "notice", "copyright", "unlicense")
    files = sorted(f for f in folder.iterdir() if f.is_file() and f.name.lower().startswith(starts))
    name = package["license"] or ""
    if "MIT" in name and " AND " not in name:
        files = [f for f in files if "mit" in f.name.lower()] or files
    return ["\n".join(l.rstrip() for l in f.read_text(errors="replace").strip().splitlines()) for f in files]


def main():
    users, about = {}, {}
    for system, target in TARGETS.items():
        for p in packages(target):
            key = (p["name"], p["version"])
            about[key] = p
            users.setdefault(key, []).append(system)
    groups, bare = {}, []
    out = [
        "Jazeera Notch contains the packages below, each under its own license.",
        "Beside each one are the systems it is used on. It also contains parts of the Rust",
        "standard library (MIT or Apache-2.0, https://github.com/rust-lang/rust).",
        "The Linux program contains musl (MIT, Copyright 2005-2020 Rich Felker, et al.,",
        "https://musl.libc.org), and the Windows program the runtime of mingw-w64",
        "(https://www.mingw-w64.org).",
        "",
    ]
    for key in sorted(about):
        p = about[key]
        out.append(f"{key[0]} {key[1]}: {p['license']} ({', '.join(users[key])})")
        if p["repository"]:
            out.append(f"    {p['repository']}")
        found = texts(p)
        for text in found:
            groups.setdefault(text, []).append(f"{key[0]} {key[1]}")
        if not found:
            bare.append(key)
    if bare:
        out += ["", "These came without a license file. Their licenses and authors, as they state them:", ""]
        for key in bare:
            authors = re.sub(r" ?<[^>]*>", "", ", ".join(about[key]["authors"])) or "not stated"
            out.append(f"{key[0]} {key[1]}: {about[key]['license']}, {authors}")
    for text, names in groups.items():
        out += ["", "=" * 80, ", ".join(names), "-" * 80, "", text]
    pathlib.Path("THIRD-PARTY.txt").write_text("\n".join(out) + "\n")
    print(f"{len(about)} packages, {len(groups)} texts, without a file: {bare}")


main()
