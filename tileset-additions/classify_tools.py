#!/usr/bin/env python3
"""Classify the 870 tools with no wielded overlay (2026-12-24 drive).

Mechanisms:
- filtered: ground art + volume <=2.5L + sprite bbox <=24px and not
  flat (aspect <=2.2, bbox height >=7) -> ground sprite in hands.
  (Blanket derivation was rejected 2026-12-23; this is the filter.)
- garment_worn: clothing/armor with worn art -> folded garment
  derived from its own worn overlay.
- degenerate: volume >20L or machine/bot/anvil/barrel-class ->
  family template shrunk at torso, flagged by name in report.
- template: family template, palette/icon from def.
Writes inputs/tools_missing.json + per-batch inputs (4 alphabetical
quarters). Baseline pack = main tree pack (pre-drive).
"""
import json, os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from tools_common import index, sprite_img, ROOT

PACK = "/home/hatch/workspace/cdda-voxel/assets/ultica_run1"

FAMILY_RULES = [
    (("id_", "id_card", "_card", "card_"), "card"),
    (("armor_", "jumpsuit", "exoskeleton", "plate_armor", "chainmail"), "garment"),
    (("clamp", "vise"), "handtool"),
    (("scalpel", "knife", "blade", "dagger", "sword", "scissors", "razor", "xacto"), "blade"),
    (("chair", "stool", "bench", "table", "bed", "shelf", "cabinet", "wheelchair", "skateboard"), "flat"),
    (("pump", "compressor", "generator", "cooker", "stove", "oven", "forge", "kiln"), "machine"),
    (("bot_", "turret", "drone", "cyborg", "manhack", "skitter"), "bot"),
    (("anvil",), "anvil"),
    (("firebarrel", "barrel", "_tank", "tank_", "canister", "gas_bottle", "propane", "oxygen"), "canister"),
    (("trap", "caltrop", "snare"), "trap"),
    (("mask", "respirator", "menpo", "gasmask", "helmet"), "mask"),
    (("glasses", "goggle", "nvg", "night_vision", "visor"), "glasses"),
    (("headlamp", "flashlight", "lantern", "lamp", "torch", "_light", "light_", "candle"), "lamp"),
    (("binocular", "scope", "camera", "radio", "phone", "tablet", "computer", "laptop",
      "detector", "sensor", "meter", "gauge", "reader", "scanner", "console", "terminal",
      "ups", "battery", "charger", "generator", "solar", "electronic", "circuit", "antenna"), "device"),
    (("medical", "bandage", "first_aid", "syringe", "anesthetic", "surgery", "scalpel", "medkit"), "medical"),
    (("kit", "_set", "toolbox", "repair", "maintenance"), "kit"),
    (("book", "manual", "magazine", "notebook", "journal", "map", "blueprint"), "book"),
    (("card", "badge", "license", "passport", "paper", "note_", "letter", "photo"), "card"),
    (("key", "lockpick", "keycard"), "key"),
    (("guitar", "harp", "flute", "violin", "drum", "bagpipe", "instrument", "harmonica"), "instrument"),
    (("tire", "wheel", "hubcap"), "wheel"),
    (("bucket", "pot", "pan", "kettle", "cooker", "stove", "oven", "funnel", "bowl", "cup", "mug", "flask", "canteen"), "bucket"),
    (("bottle", "jar", "vial", "syringe", "inhaler", "ecig", "cigarette", "spray"), "bottle"),
    (("bag", "backpack", "pouch", "purse", "sack", "holster", "sheath", "quiver"), "bag"),
    (("saw", "drill", "grinder", "chainsaw", "cutter", "shear"), "saw_drill"),
    (("knife", "blade", "scalpel", "dagger", "sword", "scissors", "razor", "xacto"), "blade"),
    (("spear", "staff", "cane", "pole", "rod", "shovel", "axe", "pick", "hoe", "rake",
      "broom", "mop", "oar", "paddle", "fishing", "crutch", "umbrella"), "long"),
    (("wrench", "hammer", "pliers", "screwdriver", "crowbar", "jack", "vise", "clamp",
      "file", "chisel", "brush", "tongs", "forceps", "tweezers"), "handtool"),
    (("machine", "compressor", "pump", "mill", "press", "lathe", "forge", "kiln",
      "autoclave", "centrifuge", "reactor", "pipework", "bandsaw", "vise"), "machine"),
    (("scale", "plate", "board", "sheet", "blanket", "tarp", "mat", "rug", "mirror", "glass"), "flat"),
    (("shirt", "pants", "jeans", "jacket", "coat", "dress", "skirt", "suit", "armor",
      "glove", "boot", "shoe", "hat", "cap", "hood", "scarf", "bandana", "sock",
      "underwear", "jumpsuit", "vest", "robe", "cloak"), "garment"),
]
DEGENERATE_KEYS = ("machine", "anvil", "firebarrel", "pallet", "mill", "autoclave",
                   "reactor", "pipework", "bot_", "turret", "boulder", "oven_pseudo",
                   "tree_pseudo", "xl_", "55gal", "30gal", "archery_target")

def family(rec):
    s = rec["sid"].lower()
    for keys, fam in FAMILY_RULES:
        if any(k in s for k in keys): return fam
    cat = rec.get("cat")
    if cat in ("clothing", "armor"): return "garment"
    if cat == "keys": return "key"
    if cat == "traps": return "trap"
    if cat == "container": return "bucket"
    if cat == "books": return "book"
    if cat == "drugs": return "bottle"
    if (rec.get("vol") or 0) > 8000: return "machine"
    if (rec.get("vol") or 0) <= 300: return "small"
    return "kit"

def main():
    defs = json.load(open(os.path.join(ROOT, "tools/sim-defs/generated/defs.json")))["defs"]
    items = {d["string_id"]: d for d in defs if d.get("kind") == 5}
    ts = json.load(open(os.path.join(PACK, "tile_sprites.json")))
    sp = {x["name"] for x in json.load(open(os.path.join(PACK, "sprites.json")))}
    def res(e): return e in ts and ts[e] in sp
    stems, entries = index()
    def chain(sid):
        out, cur, seen = [], sid, set()
        for _ in range(11):
            if cur in seen: break
            seen.add(cur); out.append(cur)
            ll = items.get(cur, {}).get("looks_like")
            if not ll: break
            cur = ll
        return out
    def ground(sid):
        for c in chain(sid):
            if c in stems: return c
            fg = entries.get(c)
            if fg in stems: return fg
            fg = ts.get(c)
            if fg in sp: return fg
        return None
    missing = []
    for d in items.values():
        item = d.get("item") or {}
        if "tool" not in item: continue
        sid = d["string_id"]
        if res(f"overlay_male_wielded_{sid}"): continue
        rec = {"sid": sid, "name": d.get("name"), "vol": item.get("volume_ml"),
               "cat": item.get("category"), "color": d.get("color"),
               "materials": item.get("materials"), "ground": ground(sid),
               "worn": res(f"overlay_male_worn_{sid}")}
        rec["family"] = family(rec)
        vol = rec["vol"] or 0
        # filtered eligibility
        filt = False
        if rec["ground"] and vol <= 2500 and not (rec["family"] == "flat" and vol > 1000):
            im = sprite_img(rec["ground"])
            if im is not None:
                bb = im.getbbox()
                if bb:
                    w, h = bb[2]-bb[0], bb[3]-bb[1]
                    rec["ground_bbox"] = [w, h]
                    filt = max(w, h) <= 24 and h >= 7 and w / max(h, 1) <= 2.2
        if filt:
            rec["mechanism"] = "filtered"
        elif rec["worn"] and rec["family"] == "garment":
            rec["mechanism"] = "garment_worn"
        elif vol > 20000 or any(k in sid.lower() for k in DEGENERATE_KEYS):
            rec["mechanism"] = "degenerate"
        else:
            rec["mechanism"] = "template"
        missing.append(rec)
    missing.sort(key=lambda r: r["sid"].lower())
    out = os.path.join(ROOT, "tileset-additions/inputs")
    os.makedirs(out, exist_ok=True)
    json.dump(missing, open(os.path.join(out, "tools_missing.json"), "w"), indent=1)
    import collections
    print("missing", len(missing))
    print("mechanism", collections.Counter(r["mechanism"] for r in missing))
    print("family", collections.Counter(r["family"] for r in missing).most_common())
    # 4 alphabetical quarters
    n = len(missing)
    for i in range(4):
        chunk = missing[i*n//4:(i+1)*n//4]
        json.dump(chunk, open(os.path.join(out, f"tools_missing_{chr(97+i)}.json"), "w"), indent=1)
        print(chr(97+i), len(chunk), chunk[0]["sid"], "->", chunk[-1]["sid"],
              collections.Counter(r["mechanism"] for r in chunk))

if __name__ == "__main__":
    main()
