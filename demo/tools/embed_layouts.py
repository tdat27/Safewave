#!/usr/bin/env python3
"""Embed layouts/*.json into index.html as an offline fallback.

Single source of truth = layouts/manifest.json + the layout files it lists.
The block between BUILTIN_LAYOUTS:START / END markers in index.html is regenerated, so the page
still works when opened via file:// or when only index.html is deployed.

Usage (from sim-layout/):  python3 tools/embed_layouts.py
"""
from __future__ import annotations

import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]
LAYOUT_DIR = ROOT / "layouts"
INDEX = ROOT / "index.html"
START = "<!-- BUILTIN_LAYOUTS:START"
END = "<!-- BUILTIN_LAYOUTS:END -->"


def main() -> int:
    manifest = json.loads((LAYOUT_DIR / "manifest.json").read_text(encoding="utf-8"))
    if manifest.get("schema") != "safewave.manifest/v1":
        print("manifest.json: schema phải là safewave.manifest/v1", file=sys.stderr)
        return 1
    layouts = {}
    for entry in manifest["layouts"]:
        data = json.loads((LAYOUT_DIR / entry["file"]).read_text(encoding="utf-8"))
        if data.get("id") != entry["id"]:
            print(f"{entry['file']}: id '{data.get('id')}' khác manifest '{entry['id']}'", file=sys.stderr)
            return 1
        data.pop("$schema", None)
        layouts[entry["id"]] = data
    payload = json.dumps({"manifest": manifest, "layouts": layouts}, ensure_ascii=False, separators=(",", ":"))
    payload = payload.replace("</", "<\\/")  # never terminate the <script> element early

    html = INDEX.read_text(encoding="utf-8")
    s = html.find(START)
    e = html.find(END)
    if s < 0 or e < 0 or e < s:
        print("index.html: không tìm thấy cặp mốc BUILTIN_LAYOUTS", file=sys.stderr)
        return 1
    line_start = html.rfind("\n", 0, s) + 1
    indent = html[line_start:s]
    block = (
        f"{START} — sinh tự động bởi tools/embed_layouts.py từ layouts/*.json, đừng sửa tay -->\n"
        f'{indent}<script type="application/json" id="builtin-layouts">{payload}</script>\n'
        f"{indent}{END}"
    )
    INDEX.write_text(html[:s] + block + html[e + len(END):], encoding="utf-8")
    print(f"Embedded {len(layouts)} layouts ({len(payload):,} bytes): {', '.join(layouts)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
