#!/usr/bin/env python3
"""Coverage audit: worn/wielded overlay resolution, sim-direct vs CDDA.

The sim emits exactly `overlay_<gender>_<worn|wielded>_<item id>` and
the engine atlas resolves exact-id -> tile_sprites fg. CDDA's
find_overlay_looks_like additionally tries the genderless base id
and the item's looks_like chain. This audit measures both against a
generated pack (tile_sprites.json + sprites.json) and the sim defs.

Usage:
  overlay_audit.py [--pack DIR] [--defs FILE] [--gate] [--json OUT]

--gate asserts the overlay-completion contract and exits nonzero on
failure: every wearable item direct-resolves worn (both genders),
every gun/weapon/tool direct-resolves wielded (both genders), and every
item CDDA would resolve (worn wearable / wielded all) direct-
resolves in the sim form. It fails on the pre-completion pack.
"""
import argparse, json, os, sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def load(pack, defs_path):
    ts = json.load(open(os.path.join(pack, "tile_sprites.json")))
    sp = {x["name"] for x in json.load(open(os.path.join(pack, "sprites.json")))}
    defs = json.load(open(defs_path))["defs"]
    items = [d for d in defs if d.get("kind") == 5]
    return ts, sp, items


class Audit:
    def __init__(self, ts, sp, items):
        self.ts, self.sp, self.items = ts, sp, items
        self.by = {d["string_id"]: d for d in items}

    def resolves(self, eid):
        return eid in self.ts and self.ts[eid] in self.sp

    def direct(self, sid, kind, gender="male"):
        return self.resolves(f"overlay_{gender}_{kind}_{sid}")

    def cdda(self, sid, kind, gender="male"):
        """CDDA find_overlay_looks_like: gendered, genderless base,
        then the looks_like chain (each hop gendered then base)."""
        cur, seen = sid, set()
        for _ in range(11):
            for pref in (f"overlay_{gender}_{kind}_", f"overlay_{kind}_"):
                if self.resolves(pref + cur):
                    return pref + cur
            ll = self.by.get(cur, {}).get("looks_like")
            if not ll or ll in seen:
                return None
            seen.add(cur)
            cur = ll
        return None

    def subset(self, key=None, category=None):
        out = []
        for d in self.items:
            item = d.get("item") or {}
            if key is not None and key not in item:
                continue
            if category is not None and item.get("category") != category:
                continue
            out.append(d)
        return out

    def report(self, label, subset, kind):
        n = len(subset)
        d = sum(self.direct(x["string_id"], kind) for x in subset)
        df = sum(self.direct(x["string_id"], kind, "female") for x in subset)
        c = sum(self.cdda(x["string_id"], kind) is not None for x in subset)
        print(f"{label}: n={n} sim-direct male={d} female={df} "
              f"cdda={c} truly-missing={n - c}")
        return {"n": n, "direct_male": d, "direct_female": df,
                "cdda": c, "missing": n - c}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--pack", default=os.path.join(ROOT, "assets/ultica_run1"))
    ap.add_argument("--defs", default=os.path.join(
        ROOT, "tools/sim-defs/generated/defs.json"))
    ap.add_argument("--gate", action="store_true")
    ap.add_argument("--json")
    args = ap.parse_args()
    ts, sp, items = load(args.pack, args.defs)
    a = Audit(ts, sp, items)
    wearable = a.subset(key="armor")
    guns = a.subset(key="gun")
    weapons = a.subset(category="weapons")
    tools = a.subset(key="tool")
    out = {
        "wearable_worn": a.report("wearable worn", wearable, "worn"),
        "guns_wielded": a.report("guns wielded", guns, "wielded"),
        "weapons_wielded": a.report("weapons wielded", weapons, "wielded"),
        "tools_wielded": a.report("tools wielded", tools, "wielded"),
        "all_wielded": a.report("all items wielded", items, "wielded"),
        "all_worn": a.report("all items worn", items, "worn"),
    }
    for kind in ("worn", "wielded"):
        out[f"keys_{kind}"] = {
            "male": sum(k.startswith(f"overlay_male_{kind}_") for k in ts),
            "female": sum(k.startswith(f"overlay_female_{kind}_") for k in ts),
            "": sum(k.startswith(f"overlay_{kind}_") for k in ts),
        }
        print(f"pack keys {kind}: male={out[f'keys_{kind}']['male']} "
              f"female={out[f'keys_{kind}']['female']} "
              f"genderless={out[f'keys_{kind}']['']}")
    if args.json:
        json.dump(out, open(args.json, "w"), indent=1)
    if args.gate:
        fails = []
        for label, subset, kind in [("wearable worn", wearable, "worn"),
                                    ("guns wielded", guns, "wielded"),
                                    ("weapons wielded", weapons, "wielded"),
                                    ("tools wielded", tools, "wielded")]:
            for gender in ("male", "female"):
                miss = [x["string_id"] for x in subset
                        if not a.direct(x["string_id"], kind, gender)]
                if miss:
                    fails.append(f"{label} {gender}: {len(miss)} unresolved "
                                 f"(e.g. {miss[:5]})")
        for label, subset, kind in [("wearable worn", wearable, "worn"),
                                    ("all wielded", items, "wielded")]:
            for gender in ("male", "female"):
                miss = [x["string_id"] for x in subset
                        if a.cdda(x["string_id"], kind, gender)
                        and not a.direct(x["string_id"], kind, gender)]
                if miss:
                    fails.append(f"{label} {gender}: {len(miss)} CDDA-resolve "
                                 f"but not sim-direct (e.g. {miss[:5]})")
        if fails:
            print("GATE FAIL:")
            for f in fails:
                print(" ", f)
            return 1
        print("GATE PASS: overlay completion contract holds")
    return 0


if __name__ == "__main__":
    sys.exit(main())
