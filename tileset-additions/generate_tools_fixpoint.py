#!/usr/bin/env python3
"""Fixpoint aliases after tools drive: non-tool items whose looks_like
chain now resolves because the chain target gained tools-drive art.
Materializes overlay_<gender>_wielded_<sid> -> chain target fg, so
sim-direct resolution again equals CDDA resolution for all items.
Derived from defs + base/additions entry JSONs (never the pack)."""
import json, os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from tools_common import index, ROOT

OUT = os.path.join(ROOT, "tileset-additions/UltimateCataclysm/"
                   "pngs_human_body_32x36/overlay/wielded/tools_fixpoint")

def main():
    defs = json.load(open(os.path.join(
        ROOT, "tools/sim-defs/generated/defs.json")))["defs"]
    items = {d["string_id"]: d for d in defs if d.get("kind") == 5}
    stems, entries = index()
    # entries from our own output must not feed back in
    entries = {k: v for k, v in entries.items()
               if not k.startswith(("overlay_male_wielded_", "overlay_female_wielded_"))
               or v in stems}
    def fg_of(eid):
        fg = entries.get(eid)
        return fg if fg in stems else None
    def chain(sid):
        out, cur, seen = [], sid, set()
        for _ in range(11):
            if cur in seen: break
            seen.add(cur); out.append(cur)
            ll = items.get(cur, {}).get("looks_like")
            if not ll: break
            cur = ll
        return out
    aliases = {}
    changed = True
    while changed:
        changed = False
        for sid in items:
            for g in ("male", "female"):
                eid = f"overlay_{g}_wielded_{sid}"
                if eid in aliases or fg_of(eid):
                    continue
                for c in chain(sid)[1:]:
                    fg = aliases.get(f"overlay_{g}_wielded_{c}") or \
                        fg_of(f"overlay_{g}_wielded_{c}") or \
                        fg_of(f"overlay_wielded_{c}")
                    if fg:
                        # only fixpoint: chain target art must be an
                        # additions sprite (tier3/tools), else tier2
                        # already materialized it
                        if fg.endswith("_wielded"):
                            aliases[eid] = fg; changed = True
                        break
    os.makedirs(OUT, exist_ok=True)
    out = [{"id": k, "fg": v} for k, v in sorted(aliases.items())]
    with open(os.path.join(OUT, "tools_fixpoint.json"), "w") as fh:
        json.dump(out, fh, indent=1); fh.write("\n")
    print(f"{len(out)} fixpoint aliases -> {OUT}")

if __name__ == "__main__":
    main()
