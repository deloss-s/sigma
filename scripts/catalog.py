#!/usr/bin/env python3
"""Writes assets/fonts.txt: the families of Google Fonts that Sigma can install, the most used first.

Run it now and then to get new families. Needs the network, nothing else.
"""
import concurrent.futures as cf
import json
import pathlib
import re
import urllib.error
import urllib.request

REPO = "google/fonts"
KINDS = {"Sans Serif": "sans", "Serif": "serif", "Display": "display", "Handwriting": "script", "Monospace": "mono"}
PB = {"SANS_SERIF": "sans", "SERIF": "serif", "DISPLAY": "display", "HANDWRITING": "script", "MONOSPACE": "mono"}


def get(url):
    with urllib.request.urlopen(url, timeout=60) as r:
        return r.read().decode()


def key(name):
    return re.sub("[^a-z0-9]", "", name.lower())


def about(path):
    """Families that are only in the repository."""
    try:
        s = get(f"https://raw.githubusercontent.com/{REPO}/main/{path}/METADATA.pb")
    except urllib.error.HTTPError:
        return None
    name = re.search(r'^name: "(.*)"', s, re.M)
    kind = re.search(r'^category: "(.*)"', s, re.M)
    if not name or key(name[1]) != path.split("/")[1]:
        return None
    return name[1], PB.get(kind[1] if kind else "", "display")


top = json.loads(get(f"https://api.github.com/repos/{REPO}/git/trees/main"))["tree"]
dirs = {}
for d in top:
    if d["path"] in ("ofl", "apache", "ufl"):
        tree = json.loads(get(d["url"]))
        assert not tree["truncated"]
        dirs |= {x["path"]: f"{d['path']}/{x['path']}" for x in tree["tree"] if x["type"] == "tree"}
meta = get("https://fonts.google.com/metadata/fonts")
fonts = json.loads(meta[meta.index("{"):])["familyMetadataList"]
fonts.sort(key=lambda f: f["popularity"])
out = [(f["family"], KINDS[f["category"]]) for f in fonts if key(f["family"]) in dirs]
print("listed but not in the repository:", [f["family"] for f in fonts if key(f["family"]) not in dirs])
SKIP = {"adobeblank", "notocoloremojicompattest"}
rest = sorted(set(dirs) - SKIP - {key(n) for n, _ in out})
with cf.ThreadPoolExecutor(16) as pool:
    more = [x for x in pool.map(about, (dirs[k] for k in rest)) if x]
print("only in the repository:", [n for n, _ in more])
out += sorted(more)
to = pathlib.Path(__file__).parent.parent / "assets/fonts.txt"
to.write_text("".join(f"{n}\t{k}\n" for n, k in out))
print(len(out), "families")
