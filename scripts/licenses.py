"""Prints the licence of every library compiled into the app: a summary with one
line for each library, then the full texts."""
import glob, json, os, subprocess, sys

meta = json.loads(subprocess.check_output(
    ["cargo", "metadata", "--locked", "--format-version", "1",
     "--filter-platform", "x86_64-unknown-linux-gnu"]))
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
packages = {p["id"]: p for p in meta["packages"]}
todo = [i for i, p in packages.items() if p["name"] == "editor-app"]
used = set()
while todo:
    i = todo.pop()
    if i not in used:
        used.add(i)
        todo += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
libraries = sorted((packages[i] for i in used if packages[i]["source"]),
                   key=lambda p: (p["name"], p["version"]))
license_of = lambda p: p["license"] or "see the licence text below"

# First one line for each library, then the full texts in the same order.
print(f"This app contains the following {len(libraries)} libraries.\n\nSUMMARY\n")
rows = [("Library", "Version", "Licence")]
rows += [(p["name"], p["version"], license_of(p)) for p in libraries]
name, version = (max(len(r[i]) for r in rows) for i in (0, 1))
rows.insert(1, ("-" * name, "-" * version, "-" * 7))
for r in rows:
    print(f"{r[0]:{name}}  {r[1]:{version}}  {r[2]}")
print("\n\nLICENCE TEXTS\n")
for p in libraries:
    folder = os.path.dirname(p["manifest_path"])
    files = sorted(f for n in ("LICEN[CS]E*", "COPY*", "UNLICENSE*", "NOTICE*")
                   for f in glob.glob(os.path.join(folder, n)) if os.path.isfile(f))
    print("=" * 78, f"\n{p['name']} {p['version']}: {license_of(p)}\n{p['repository'] or ''}\n")
    if not files:
        print("no licence file:", p["name"], file=sys.stderr)
    for f in files:
        print(open(f, encoding="utf-8", errors="replace").read())
