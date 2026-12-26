"""Download the raw data behind the Earth test worlds, pinned in sources.json.

    python tools/reference/fetch_sources.py

Files go to tools/reference/downloads/<source>/ (git-ignored). A file whose
hash is wrong is rejected, never used.
"""

from __future__ import annotations

import hashlib
import json
import sys
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def main():
    sources = json.loads((HERE / "sources.json").read_text())
    bad = 0
    for name, s in sources.items():
        path = HERE / "downloads" / s["file"]
        if not path.exists():
            path.parent.mkdir(parents=True, exist_ok=True)
            part = path.with_name(path.name + ".part")
            request = urllib.request.Request(s["url"], headers={"User-Agent": "generic-fetch"})
            with urllib.request.urlopen(request, timeout=120) as response, open(part, "wb") as f:
                while block := response.read(1 << 20):
                    f.write(block)
            part.rename(path)
        ok = sha256(path) == s["sha256"]
        bad += not ok
        print(f"{name}: {'ok' if ok else 'WRONG HASH'} {path}")
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
