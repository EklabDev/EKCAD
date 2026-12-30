#!/usr/bin/env python3
"""Writes licenses/included-parts.txt: what others made that is inside the app,
and the license of each. Run it after a release build, whenever dependencies
change. With --check it only says whether the file is up to date."""

import glob, json, os, re, subprocess, sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "licenses", "included-parts.txt")
NAMES = re.compile(r"(?i)^(licen[sc]e|copying|unlicense)")
FORBIDDEN = re.compile(r"\bA?GPL")

MIT = """Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE."""


def read(path):
    with open(path, encoding="utf-8", errors="replace") as f:
        return "\n".join(line.rstrip() for line in f.read().strip().splitlines())


def files(folder, license):
    """The license files of a part. Where MIT is one of the choices, MIT is taken."""
    found = sorted(f for f in os.listdir(folder) if NAMES.match(f) and os.path.isfile(os.path.join(folder, f)) and not f.endswith(".spdx"))
    mit = [f for f in found if "MIT" in f.upper()]
    if mit and " OR " in license.replace("/", " OR ") and " AND " not in license:
        found = mit[:1]
    return [read(os.path.join(folder, f)) for f in found]


def crates():
    out = subprocess.run(["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", "aarch64-apple-darwin", "--filter-platform", "x86_64-pc-windows-msvc"], cwd=ROOT, check=True, capture_output=True)
    meta = json.loads(out.stdout)
    packages = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    own, seen, queue = set(meta["workspace_members"]), set(), list(meta["workspace_members"])
    while queue:
        i = queue.pop()
        if i in seen:
            continue
        seen.add(i)
        # What is only needed for building or testing is not in the app.
        queue += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
    for i in seen - own:
        p = packages[i]
        yield p["name"], p["version"], p["license"] or "", os.path.dirname(p["manifest_path"]), p["authors"], f"https://crates.io/crates/{p['name']}/{p['version']}"


def pages():
    modules = os.path.join(ROOT, "ui", "node_modules")
    with open(os.path.join(ROOT, "ui", "package.json")) as f:
        queue, seen = list(json.load(f)["dependencies"]), set()
    while queue:
        name = queue.pop()
        if name in seen:
            continue
        seen.add(name)
        with open(os.path.join(modules, name, "package.json")) as f:
            p = json.load(f)
        queue += p.get("dependencies", {})
        yield name, p["version"], p["license"], os.path.join(modules, name), [], f"https://www.npmjs.com/package/{name}/v/{p['version']}"


def main():
    texts, missing = {}, []
    everything = sorted([*crates(), *pages()], key=lambda p: (p[0].lower(), p[1]))
    known = {}
    for name, version, license, folder, authors, link in everything:
        if FORBIDDEN.search(license) and "OR" not in license.split():
            sys.exit(f"{name} {version} is under {license}, which cannot be part of EKCAD.")
        part = f"{name} {version} ({license}) {link}"
        found = files(folder, license)
        known.setdefault(license, found)
        if not found:
            missing.append((part, license, authors))
        for text in found:
            texts.setdefault(text, []).append(part)
    for part, license, authors in missing:
        if "MIT" in license:
            who = ", ".join(re.sub(r"\s*<.*?>", "", a) for a in authors) or "its authors"
            text = f"MIT License\n\nCopyright (c) {who}\n\n{MIT}"
        elif known.get(license):
            text = known[license][0]
        else:
            sys.exit(f"There is no license text for {part}")
        texts.setdefault(text, []).append(part)

    # The mesh library builds this in, and does not list it.
    tbb = glob.glob(os.path.join(ROOT, "target", "release", "build", "**", "tbb-src", "LICENSE.txt"), recursive=True)
    if not tbb:
        sys.exit("Build a release first: the license of oneTBB comes with the build.")
    texts.setdefault(read(tbb[0]), []).append("oneTBB (Apache-2.0) https://github.com/uxlfoundation/oneTBB")
    for text in texts:
        if "Apache License" in text and "http://www.apache.org/licenses/" in text:
            texts[text].append("The Rust standard library (MIT OR Apache-2.0) https://github.com/rust-lang/rust")
            break

    lines = [
        "Parts of EKCAD that others made, with their licenses.",
        "Open CASCADE Technology, which makes the solids, has files of its own beside this one.",
        "The source of every part is at its link, unchanged except for cadrum, whose changed source is in vendor/cadrum of EKCAD's source.",
    ]
    for text, parts in sorted(texts.items(), key=lambda t: (-len(t[1]), t[1][0].lower())):
        lines += ["", "=" * 80, *parts, "-" * 80, text]
    new = "\n".join(lines) + "\n"
    if "--check" in sys.argv:
        if not os.path.exists(OUT) or open(OUT, encoding="utf-8").read() != new:
            sys.exit("licenses/included-parts.txt is out of date. Run scripts/licenses.py")
        print("The licenses are up to date.")
        return
    with open(OUT, "w", encoding="utf-8") as f:
        f.write(new)
    print(f"{len(everything) + 2} parts, {len(texts)} different texts, {len(new) // 1024} KB")


main()
