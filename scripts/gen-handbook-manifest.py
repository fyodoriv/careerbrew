#!/usr/bin/env python3
"""Generate the Tech Interview Handbook manifest from the official tree at one pinned commit.

The manifest lists every Markdown file (`.md`, `.mdx`) in the official repository
at the pinned revision: its path, git blob id, item id, kind, GitHub URL at that
commit, and, for a published page, its website URL. It holds no page text.
`scripts/check-handbook-coverage.py` compares the coverage file with it.

Usage (needs network; the check itself does not):
  uv run python scripts/gen-handbook-manifest.py                 # rewrite the manifest at its pinned ref
  uv run python scripts/gen-handbook-manifest.py --ref <sha>     # move the pin (then update the coverage file)
  uv run python scripts/gen-handbook-manifest.py --check         # exit 1 when the committed manifest differs

Set GITHUB_TOKEN to raise the GitHub API rate limit; one run makes 1 API call
plus one raw file read per published page.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import sys
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
MANIFEST = ROOT / "knowledge/research/tech-interview-handbook-manifest.json"
REPO = "yangshun/tech-interview-handbook"
SITE = "https://www.techinterviewhandbook.org"
DOCS = "apps/website/contents/"  # docusaurus.config.js: docs path ./contents, routeBasePath /
BLOG = "apps/website/blog/"
SIDEBAR = "apps/website/sidebars.js"


def _get(url: str) -> bytes:
    headers = {"User-Agent": "careerbrew-handbook-manifest"}
    token = os.environ.get("GITHUB_TOKEN")
    if token and url.startswith("https://api.github.com/"):
        headers["Authorization"] = f"Bearer {token}"
    with urllib.request.urlopen(urllib.request.Request(url, headers=headers), timeout=30) as r:  # noqa: S310 - fixed https hosts
        return r.read()


def item_id(path: str) -> str:
    """A stable id from the path: lowercase, `/` and `_` become `-`, extension dropped."""
    stem = re.sub(r"\.mdx?$", "", path)
    # Drop the docs folder, and `apps/website/` before a subfolder (blog, experimental, src);
    # apps/website/README.md keeps its full path so it never meets the root README.
    if stem.startswith(DOCS):
        stem = stem[len(DOCS) :]
    elif stem.startswith("apps/website/") and "/" in stem[len("apps/website/") :]:
        stem = stem[len("apps/website/") :]
    return "tih-" + re.sub(r"[^a-z0-9]+", "-", stem.lower()).strip("-")


def kind_of(path: str) -> str:
    name = path.rsplit("/", 1)[-1]
    if path.startswith(DOCS):
        rel = path[len(DOCS) :]
        # Docusaurus skips files and folders whose name starts with `_` (partials, templates).
        return "partial" if any(part.startswith("_") for part in rel.split("/")) else "guide"
    if path.startswith(BLOG):
        return "blog"
    if path.startswith("apps/website/experimental/"):
        return "draft"
    if name in {"README.md", "AGENTS.md", "CONTRIBUTING.md", "CODE_OF_CONDUCT.md"} or path.startswith("apps/website/src/"):
        return "meta"
    return "other"


def front_matter(text: str) -> dict[str, str]:
    m = re.match(r"---\n(.*?)\n---", text, re.S)
    out: dict[str, str] = {}
    for line in (m.group(1) if m else "").splitlines():
        k, sep, v = line.partition(":")
        if sep and k.strip() in {"id", "slug"}:
            out[k.strip()] = v.strip().strip("'\"")
    return out


def site_url(path: str, kind: str, fm: dict[str, str]) -> str | None:
    if kind == "guide":
        rel = re.sub(r"\.mdx?$", "", path[len(DOCS) :])
        folder = rel.rsplit("/", 1)[0] + "/" if "/" in rel else ""
        slug = fm.get("slug")
        if slug:
            route = slug if slug.startswith("/") else "/" + folder + slug
        else:
            route = "/" + folder + fm.get("id", rel.rsplit("/", 1)[-1])
        return SITE + route.rstrip("/") + "/" if route != "/" else SITE + "/"
    if kind == "blog":
        slug = fm.get("slug")
        if slug:
            return f"{SITE}/blog/{slug.strip('/')}/"
        m = re.match(r"(\d{4})-(\d{2})-(\d{2})-(.+)\.mdx?$", path[len(BLOG) :])
        return f"{SITE}/blog/{m[1]}/{m[2]}/{m[3]}/{m[4]}/" if m else None
    return None


def build(ref: str) -> dict:
    tree = json.loads(_get(f"https://api.github.com/repos/{REPO}/git/trees/{ref}?recursive=1"))
    if tree.get("truncated"):
        sys.exit("gen-handbook-manifest: the tree listing is truncated; cannot build a complete manifest")
    sidebar = _get(f"https://raw.githubusercontent.com/{REPO}/{ref}/{SIDEBAR}").decode()
    items = []
    for node in tree["tree"]:
        path = node["path"]
        if node["type"] != "blob" or not re.search(r"\.mdx?$", path) or "node_modules/" in path:
            continue
        kind = kind_of(path)
        url = None
        in_sidebar = False
        if kind in {"guide", "blog"}:
            fm = front_matter(_get(f"https://raw.githubusercontent.com/{REPO}/{ref}/{path}").decode())
            url = site_url(path, kind, fm)
            if kind == "guide":
                doc_id = re.sub(r"\.mdx?$", "", path[len(DOCS) :])
                if "/" in doc_id and fm.get("id"):
                    doc_id = doc_id.rsplit("/", 1)[0] + "/" + fm["id"]
                elif fm.get("id"):
                    doc_id = fm["id"]
                in_sidebar = f"'{doc_id}'" in sidebar or f'"{doc_id}"' in sidebar
        items.append(
            {
                "id": item_id(path),
                "path": path,
                "blob": node["sha"],
                "kind": kind,
                "github_url": f"https://github.com/{REPO}/blob/{ref}/{path}",
                "site_url": url,
                "in_sidebar": in_sidebar,
            }
        )
    items.sort(key=lambda i: i["path"])
    ids = [i["id"] for i in items]
    if len(ids) != len(set(ids)):
        sys.exit("gen-handbook-manifest: two paths map to one id; change item_id")
    return {
        "source": f"https://github.com/{REPO}",
        "revision": ref,
        "license": "MIT (repository LICENSE at this revision)",
        "scope": "every .md and .mdx file in the repository tree at the revision",
        "generated_by": "scripts/gen-handbook-manifest.py",
        "count": len(items),
        "items": items,
    }


def render(data: dict) -> str:
    return json.dumps(data, indent=2, ensure_ascii=False) + "\n"


def main() -> int:
    ap = argparse.ArgumentParser(description=(__doc__ or "").splitlines()[0])
    ap.add_argument("--ref", help="the commit to pin (default: the committed manifest's revision)")
    ap.add_argument("--check", action="store_true", help="exit 1 when the committed manifest differs from the source")
    a = ap.parse_args()
    ref = a.ref or json.loads(MANIFEST.read_text(encoding="utf-8"))["revision"]
    if not re.fullmatch(r"[0-9a-f]{40}", ref):
        sys.exit("gen-handbook-manifest: --ref must be a full 40-character commit id")
    text = render(build(ref))
    if a.check:
        same = MANIFEST.exists() and MANIFEST.read_text(encoding="utf-8") == text
        print(f"gen-handbook-manifest: {'matches' if same else 'DIFFERS from'} the source at {ref[:12]}")
        return 0 if same else 1
    MANIFEST.write_text(text, encoding="utf-8")
    print(f"gen-handbook-manifest: {json.loads(text)['count']} items at {ref[:12]} -> {MANIFEST.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
