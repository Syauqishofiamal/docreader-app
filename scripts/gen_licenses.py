#!/usr/bin/env python3
"""Writes ui/licenses.txt: the open-source software inside the Android app and
the full text of each licence. The app shows it in Settings > Open-source
licences, and the download page carries the same file.

It lists the Rust libraries compiled into the Android app (from
`cargo metadata` for aarch64-linux-android, normal dependencies only: build
tools and test-only libraries are not shipped), with the licence files each one
publishes, plus the parts that are not Rust (pdf.js, fonts, Android libraries).

    python3 scripts/gen_licenses.py           # rewrite ui/licenses.txt
    python3 scripts/gen_licenses.py --check   # fail if it is out of date (CI)
"""

import json
import os
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "ui", "licenses.txt")
TARGET = "aarch64-linux-android"
RULE = "-" * 30  # short enough for a phone screen
LICENSE_PREFIXES = ("license", "licence", "copying", "copyright", "notice", "unlicense")

# Parts of the app that are not Rust libraries: name, licence, licence file.
OTHER = [
    ("pdf.js (Mozilla), shows PDF files", "Apache-2.0", "ui/pdfjs/LICENSE"),
    ("Liberation Sans fonts, used by pdf.js", "OFL-1.1", "ui/pdfjs/standard_fonts/LICENSE_LIBERATION"),
    ("Foxit standard fonts, used by pdf.js", "BSD-style", "ui/pdfjs/standard_fonts/LICENSE_FOXIT"),
    ("Chakra Petch font (Cadson Demak)", "OFL-1.1", "ui/fonts/OFL.txt"),
    ("AndroidX libraries and Material Components for Android (Google), "
     "the Kotlin standard library (JetBrains) and Jackson (FasterXML), "
     "used by the Android part of the app", "Apache-2.0", "ui/pdfjs/LICENSE"),
]


def clean(text):
    lines = [ln.rstrip() for ln in text.replace("\r\n", "\n").replace("\r", "\n").split("\n")]
    while lines and not lines[0]:
        lines.pop(0)
    while lines and not lines[-1]:
        lines.pop()
    return "\n".join(lines)


def read(path):
    with open(path, encoding="utf-8", errors="replace") as f:
        return clean(f.read())


def shipped_packages():
    meta = json.loads(subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", TARGET],
        cwd=ROOT, check=True, capture_output=True, text=True).stdout)
    packages = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    ours = set(meta["workspace_members"])
    app = next(i for i in ours if packages[i]["name"] == "docreader")
    seen, todo = set(), [app]
    while todo:
        node = nodes[todo.pop()]
        for dep in node["deps"]:
            if any(k["kind"] is None for k in dep["dep_kinds"]) and dep["pkg"] not in seen:
                seen.add(dep["pkg"])
                todo.append(dep["pkg"])
    return sorted((packages[i] for i in seen - ours), key=lambda p: (p["name"], p["version"]))


def license_texts(pkg):
    folder = os.path.dirname(pkg["manifest_path"])
    names = set()
    if pkg.get("license_file"):
        names.add(pkg["license_file"])
    for name in os.listdir(folder):
        if name.lower().startswith(LICENSE_PREFIXES) and os.path.isfile(os.path.join(folder, name)):
            names.add(name)
    return [read(os.path.join(folder, n)) for n in sorted(names)]


def main():
    check = "--check" in sys.argv[1:]
    with open(os.path.join(ROOT, "src-tauri", "tauri.conf.json"), encoding="utf-8") as f:
        version = json.load(f)["version"]

    # Licence texts that differ only in spacing or line breaks are shown once.
    groups = {}  # spacing-free text -> (text, names of the parts it covers)

    def cover(text, label):
        groups.setdefault(" ".join(text.split()), (text, []))[1].append(label)

    head = [
        f"DocReader {version}: open-source software inside the app",
        "",
        # One line per paragraph: the app wraps it to the screen.
        "DocReader is built with the open-source software listed below. Each part "
        "keeps its own licence. The full licence texts follow the lists. The source "
        "code of each Rust library is on crates.io and at the address shown next to it.",
        "",
        "Parts of the app's pages and its Android code",
        "",
    ]
    for name, spdx, path in OTHER:
        head.append(f"  {name}: {spdx}")
        cover(read(os.path.join(ROOT, path)), name.split(",")[0].split(" (")[0])

    crates = shipped_packages()
    head += ["", f"Rust libraries ({len(crates)}), and the Rust standard library (MIT or Apache-2.0)", ""]
    no_file = {}
    for p in crates:
        label = f"{p['name']} {p['version']}"
        spdx = p.get("license") or "see licence file"
        head.append(f"  {label}: {spdx}" + (f"  <{p['repository']}>" if p.get("repository") else ""))
        texts = license_texts(p)
        for t in texts:
            cover(t, label)
        if not texts:
            no_file.setdefault(spdx, []).append(label)

    body = ["", "", "Licence texts", "============="]
    for text, labels in groups.values():
        body += ["", RULE, "For: " + ", ".join(labels), RULE, "", text]
    if no_file:
        body += ["", RULE,
                 "These libraries publish no licence file of their own; they use the "
                 "standard text of the licence named in the list above:"]
        for spdx, labels in sorted(no_file.items()):
            body.append(f"  {spdx}: " + ", ".join(labels))
    text = "\n".join(head + body) + "\n"

    if check:
        try:
            with open(OUT, encoding="utf-8") as f:
                same = f.read() == text
        except FileNotFoundError:
            same = False
        if not same:
            print("ui/licenses.txt is out of date: run python3 scripts/gen_licenses.py")
            return 1
        print(f"ui/licenses.txt is up to date ({len(crates)} Rust libraries)")
        return 0
    with open(OUT, "w", encoding="utf-8") as f:
        f.write(text)
    print(f"wrote ui/licenses.txt: {len(crates)} Rust libraries, {len(groups)} licence texts, {len(text) // 1024} KB")
    return 0


if __name__ == "__main__":
    sys.exit(main())
