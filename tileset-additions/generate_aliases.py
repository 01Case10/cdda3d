#!/usr/bin/env python3
"""Generate Tier-1/Tier-2 overlay alias entries (no new art).

Tier 1: gendered male+female entries for every genderless
  overlay_worn_*/overlay_wielded_* entry in the base tileset.
Tier 2: direct male+female entries for every item CDDA resolves
  only via the genderless base id or its looks_like chain
  (worn: wearable items; wielded: all items), fg = the chain
  target's sprite. After T1+T2, sim-direct resolution equals
  CDDA resolution for those sets.

Inputs are the base decomposed tileset source + sim defs, never
the generated pack, so this reproduces from a fresh checkout.
Output is deterministic (sorted) entry JSON under
UltimateCataclysm/pngs_human_body_32x36/overlay/{worn,wielded}/.
Existing base entries are never duplicated (the loader is
insert-if-absent, base wins; generating a duplicate would be
dead weight).
"""
import argparse, json, os, sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
HERE = os.path.dirname(os.path.abspath(__file__))


def fg_primary(fg):
    """Deterministic primary sprite name of an fg value (mirrors
    tileset::SpriteRef::primary: highest weight, list order)."""
    if isinstance(fg, str):
        return fg or None
    if isinstance(fg, list):
        best, best_w = None, -1
        for it in fg:
            w = it.get("weight", 1) if isinstance(it, dict) else 1
            name = fg_primary(it.get("sprite") if isinstance(it, dict) else it)
            if name and w > best_w:
                best, best_w = name, w
        return best
    if isinstance(fg, dict):
        return fg_primary(fg.get("sprite"))
    return None


def load_base_tileset(root):
    """entries id->fg sprite name; sprites = PNG stems.
    Mirrors the Rust loader: explicit JSON entries win, then
    use-all synthesis gives every unreferenced PNG an entry
    {id: stem, fg: stem}."""
    entries, sprites = {}, set()
    for dirpath, _, files in os.walk(root):
        for f in sorted(files):
            path = os.path.join(dirpath, f)
            if f.endswith(".png"):
                sprites.add(f[:-4])
            elif f.endswith(".json") and f not in ("tile_info.json", "layering.json"):
                try:
                    v = json.load(open(path))
                except Exception:
                    continue
                for item in (v if isinstance(v, list) else [v]):
                    if not isinstance(item, dict) or "id" not in item:
                        continue
                    fg = fg_primary(item.get("fg"))
                    ids = item["id"] if isinstance(item["id"], list) else [item["id"]]
                    for eid in ids:
                        if fg and eid not in entries:
                            entries[eid] = fg
    referenced = set(entries.values())
    for stem in sprites:
        if stem not in referenced and stem not in entries:
            entries[stem] = stem
    return entries, sprites


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--tileset", default=os.path.join(
        ROOT, "fork-src/tilesets/gfx/UltimateCataclysm"))
    ap.add_argument("--defs", default=os.path.join(
        ROOT, "tools/sim-defs/generated/defs.json"))
    ap.add_argument("--out", default=os.path.join(
        HERE, "UltimateCataclysm/pngs_human_body_32x36/overlay"))
    args = ap.parse_args()
    entries, sprites = load_base_tileset(args.tileset)
    defs = json.load(open(args.defs))["defs"]
    items = [d for d in defs if d.get("kind") == 5]
    by = {d["string_id"]: d for d in items}

    def resolves(eid):
        return eid in entries and entries[eid] in sprites

    def chain_fg(sid, kind, gender):
        cur, seen = sid, set()
        for _ in range(11):
            for pref in (f"overlay_{gender}_{kind}_", f"overlay_{kind}_"):
                if resolves(pref + cur):
                    return entries[pref + cur]
            ll = by.get(cur, {}).get("looks_like")
            if not ll or ll in seen:
                return None
            seen.add(cur)
            cur = ll
        return None

    # Tier-3 art entries are resolution sources too: an item
    # whose looks_like target gained Tier-3 art now CDDA-
    # resolves, so Tier 2 must materialize it as well
    # (fixpoint; e.g. sling-ready_small_homemade_grenade).
    import glob as _glob
    for path in _glob.glob(os.path.join(args.out, "**", "tier3_*.json"), recursive=True):
        for row in json.load(open(path)):
            entries.setdefault(row["id"], row["fg"])
            sprites.add(row["fg"])
    generated = {}  # id -> (kind, fg, tier)
    # Tier 1: gendered aliases for genderless entries.
    for eid in sorted(entries):
        for kind in ("worn", "wielded"):
            pref = f"overlay_{kind}_"
            if eid.startswith(pref) and resolves(eid):
                rest = eid[len(pref):]
                for gender in ("male", "female"):
                    nid = f"overlay_{gender}_{kind}_{rest}"
                    if not resolves(nid) and nid not in generated:
                        generated[nid] = (kind, entries[eid], 1)
    # Tier 1b: cross-gender aliases where only one gender has
    # art (e.g. overlay_male_worn_scarf_long has no female twin).
    for kind in ("worn", "wielded"):
        rests = {e.split(f"_{kind}_", 1)[1] for e in entries
                 if e.startswith((f"overlay_male_{kind}_",
                                  f"overlay_female_{kind}_"))}
        for rest in sorted(rests):
            if "." in rest:
                continue  # junk id in base (skirt_grass.png)
            for have, want in (("male", "female"), ("female", "male")):
                src = f"overlay_{have}_{kind}_{rest}"
                nid = f"overlay_{want}_{kind}_{rest}"
                if resolves(src) and not resolves(nid) and nid not in generated:
                    generated[nid] = (kind, entries[src], 1)
    t1 = len(generated)
    # Tier 2: looks_like / base materialization per item.
    wearable = [d for d in items if "armor" in (d.get("item") or {})]
    for subset, kind in [(wearable, "worn"), (items, "wielded")]:
        for d in subset:
            sid = d["string_id"]
            for gender in ("male", "female"):
                nid = f"overlay_{gender}_{kind}_{sid}"
                if resolves(nid) or nid in generated:
                    continue
                fg = chain_fg(sid, kind, gender)
                if fg:
                    generated[nid] = (kind, fg, 2)
    print(f"base entries={len(entries)} sprites={len(sprites)}")
    print(f"tier1 aliases={t1} tier2 materialized={len(generated) - t1} "
          f"total={len(generated)}")
    for kind in ("worn", "wielded"):
        for tier in (1, 2):
            rows = [{"id": nid, "fg": fg, "bg": ""}
                    for nid, (k, fg, t) in sorted(generated.items())
                    if k == kind and t == tier]
            path = os.path.join(args.out, kind, f"aliases_tier{tier}.json")
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, "w") as fh:
                json.dump(rows, fh, indent=1)
                fh.write("\n")
            print(f"  {kind} tier{tier}: {len(rows)} -> {path}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
