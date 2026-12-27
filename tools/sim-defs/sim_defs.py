#!/usr/bin/env python3
"""sim-defs — Phase 11 slice S1a: full CDDA def importer for the sim-server.

Reads the pinned CDDA JSON data (CDDA 0.I-1, release tag 0.I-1,
7b2efa5c — pass --data/--mapdata for the tree to read) and produces the full TileDefs table in wire terms
(schema/cdda_ipc.fbs `TileDef`), mirroring the semantics of the
fork's real adapter (fork/src/voxel_ipc/voxel_real_adapter.cpp
`tile_defs()` / `hot_flags_of()` / `item_wire_id()`).

Subcommands:
  census    Walk all JSON, count def-relevant entries -> generated/census.json
  build     Resolve inheritance and emit the table    -> generated/defs.json
            (+ generated/build_report.json)
  validate  Recompute everything and check defs.json  -> generated/validation.json
            (exit non-zero on any un-allowlisted violation;
             --update-known-dangling rewrites generated/known_dangling.json
             from the current findings, after human inspection)

Python 3 stdlib only. See README.md for the documented deviation
(per-kind sorted ids) and rules.

fg/bg refs (Phase 11 follow-up, 2026-11-24): each def's fg_ref /
bg_ref is joined from the composed tileset `tile_config.json`
bundled with the data tree (gfx/UltimateCataclysm — UltiCa, the
tileset the project pins), porting the tileset crate's fg_refs
tool semantics exactly (crates/tileset/src/bin/fg_refs.rs over
crates/tileset/src/lib.rs `load_composed` / `SpriteRef::primary`):
refs are section-local composed indices; the ref taken is the
entry's primary sprite (highest weight, ties by list order); an
id with no composed entry, or a slot with no index primary, keeps
the -1 sentinel — indices are never invented (the fork adapter's
rule, fork/src/voxel_ipc/voxel_refs.h). Override the config with
--tile-config.

Semantic colour (Phase 11 follow-up Lane J, 2026-11-24): each def
also emits `color` — CDDA's own per-def colour NAME (the string
the game's `color_from_string` resolves, e.g. "green",
"light_gray", "brown_green"), or null. Extraction rules:
  * a plain string is taken verbatim;
  * a LIST of strings (the variegated form — the game keeps the
    whole list and the displayed colour varies) resolves to its
    FIRST entry: the wire carries one name per def;
  * a dict takes its "color" key (the monster colour-object
    form; not present in 0.I-1's def data, handled defensively);
  * field types carry no top-level color: theirs lives on the
    intensity levels, and the def's colour is level 0's — the
    same level `extract_name` takes the field's name from;
  * a def with no colour of its own inherits through its
    `looks_like` chain, within its own kind (the S1a rule for
    looks_like resolution), cycle-safe;
  * still nothing -> null. Names are never invented.
The name itself (not an RGB) is what crosses the wire: the
engine maps names to RGB through the game's own colour table
(data/raw/colors.json colourdef values + src/color.cpp's
name->pair table), so both sides agree on what "green" means.

Parity P1 (2026-11-30, parity divergence map §4.2): the table
also carries the data the CDDA menus display but the rendering
corpus never needed — per-def `description` prose; a per-item
`item` summary (weight/volume/length in base units, category,
materials, price in cents, charges/count, ammo_type, qualities,
use-action names, and armor/comestible/book/tool/gun/ammo
summaries — all read from the RESOLVED entry, so copy-from
inheritance applies exactly as for the older fields);
terrain/furniture `coverage`, `examine_action`, and
deconstruct/bash yield item-id lists; a top-level
`item_categories` section (id -> display name, sort rank); a
top-level `recipes` section (the full recipe corpus, resolved
through the same inheritance machinery — recipes carry no "id"
in the JSON, so the importer keys them by result + id_suffix,
the game's own recipe identity); and a `meta` section (MOTD
text, tip-of-the-day strings). All of it is sim-internal: like
`move_cost` and `hp`, none of it is a wire field. Where 0.I-1's
JSON shape differs from older CDDA (unit-string quantities like
"657 g" / "250 ml" / "25 cm", string prices like "7 USD 50
cent", book/comestible data flattened onto the item root
instead of sub-objects), the importer parses what is actually
there and the build report counts every unparsed form — values
are never invented.

Turret synthesis (2026-12-08, Joey "fix the coarse wire
issue"): `turret_<gun>` vehicle parts have no static JSON
def — the game synthesizes one per mountable gun at load
(0.I-1 src/veh_type.cpp:568-632 `vehicles::parts::
finalize`, mountable filter :473-491, liquid/battery checks
:494-534, looks_like :536-562, name "mounted %s" :986-996).
Without them armored_car/apc/humvee cannot spawn in the sim
and fall back to the coarse stamp on the wire. The importer
reproduces the synthesis over the resolved item entries:
copy `turret_generic`, set id/item/description/colour from
the gun, USE_TANKS for liquid ammo, USE_BATTERIES for
battery-magazine drain, looks_like by the game's classes,
and hide `turret_generic` (NO_INSTALL_HIDDEN). Install/
removal skills, times and folded volume are computed by the
game too but are not fields this table carries for any
vpart, so they are not emitted. One deviation: the game
also hides turrets whose gun is migrated-from or
blacklisted; the importer does not load the migration/
blacklist data, so those turrets stay visible — the flag
only hides an install-menu entry and no sim rule reads it.

Vehicle-editing slice 0 (2026-12-14, plan
vehicle-editing-menu-plan-2026-12-14.md §2.5): every
VehiclePart def also carries a sim-internal `vpart` block —
install `item`, `durability`, `location` slot, `categories`,
`fuel_type`/`fuel_options`, cargo `size_ml`, `breaks_into`
yields, `abstract` (always false: abstract entries are
copy-from parents, never emitted), and install/removal/
repair `requirements` in the recipe requirement shape
(skills, time_seconds, components/tools alternative groups,
qualities), with `using` bundles folded through the same
build_requirements expansion recipes use. Read from the
RESOLVED entry, so copy-from inheritance — and turret
synthesis, whose entries are turret_generic copies — applies
exactly as for the older fields. The game computes turret
install/removal skills and times at load (veh_type.cpp);
those computed values are still not emitted (the generic's
requirements ride instead) — a declared gap for the slice
that first reads turret requirements.

Classic-menus slice 10 (2026-12-15, chargen + worldgen):
top-level `professions` (320 `profession` entries incl.
121 hobbies: points, skills, locked traits, proficiencies,
flags, requirement, starting items flattened per outfit set
-- collections recursive, distributions first-entry declared),
`skills` (28, sort_rank order), `scenarios` (60: points,
allowed_locs, permitted professions, forced traits, start
dates) and `start_locations` sections. Additive only.

Classic-menus slice 3 (2026-12-15, advanced inventory /
container contents / volume capacity): per-item `pockets`
(the resolved `pocket_data` list: `pocket_type`,
`max_contains_volume_ml`, `max_contains_weight_g`,
`max_item_length_mm`, `holster` — item_pocket.cpp
pocket_data::load). Additive only.

Classic-menus slice 2b (2026-12-15, durability/repair/item
properties): a top-level `materials` section (the resolved
`material` entries: name, `repaired_with`, `repair_difficulty`,
`resist` per damage type, `dmg_adj` condition adjectives,
`chip_resist`); per-item `warmth`, item `flags`, derived
armor `layers` (item_factory.cpp's flag->layer mapping +
portion layers, NORMAL fallback), and the `repair_item`
use-action parameters (`materials`/`skill`/`cost_scaling`/
`tool_quality`/`move_cost`/`item_action_type`) when the item
carries one; armor portions gain `layers` and portion
`materials` ([type, covered_by_mat, thickness] triples).
Additive only: no pre-existing field changes shape or value.
"""

import argparse
import copy
import json
import re
import sys
from collections import Counter, defaultdict
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
DEFAULT_DATA = REPO / "fork-src" / "cdda" / "data" / "json"
DEFAULT_MAPDATA = REPO / "fork-src" / "cdda" / "src" / "mapdata.h"
DEFAULT_CONNECT = DEFAULT_DATA / "connect_groups.json"
DEFAULT_OUT = HERE / "generated"

# JSON "type" -> (wire TileKind, kind name). TileKind per schema:
# Terrain=0, Furniture=1, Trap=2, Field=3, Monster=4, Item=5, VehiclePart=6.
TYPE_TO_KIND = {
    "terrain": (0, "Terrain"),
    "furniture": (1, "Furniture"),
    "trap": (2, "Trap"),
    "field_type": (3, "Field"),
    "MONSTER": (4, "Monster"),
    "ITEM": (5, "Item"),
    "vehicle_part": (6, "VehiclePart"),
}
KIND_NAME = {v[0]: v[1] for v in TYPE_TO_KIND.values()}
TER_FURN_KINDS = {0, 1}  # hot_flags / connect groups / bash exist only here

LOAD_DIRECTIVES = ("copy-from", "abstract", "extend", "delete",
                   "relative", "proportional")


# --------------------------------------------------------------------------
# Source loading
# --------------------------------------------------------------------------

def walk_json(data_dir):
    """Yield (relpath, parsed) for every *.json under data_dir.

    Returns (entries_by_file, parse_failures, non_list_files) where
    entries_by_file is a list of (relpath, list). Files that fail to
    parse or whose top level is not a list are reported, never
    silently skipped.
    """
    files, failures, non_list = [], [], []
    for path in sorted(Path(data_dir).rglob("*.json")):
        rel = str(path.relative_to(data_dir))
        try:
            with open(path, encoding="utf-8") as fh:
                parsed = json.load(fh)
        except Exception as exc:  # noqa: BLE001 - report, don't crash
            failures.append({"file": rel, "error": str(exc)[:200]})
            continue
        if not isinstance(parsed, list):
            non_list.append(rel)
            continue
        files.append((rel, parsed))
    return files, failures, non_list


def collect_entries(data_dir):
    """All dict entries grouped by JSON type, with source file kept."""
    files, failures, non_list = walk_json(data_dir)
    by_type = defaultdict(list)  # type -> [(relpath, entry)]
    total_entries = 0
    for rel, parsed in files:
        for entry in parsed:
            total_entries += 1
            if isinstance(entry, dict):
                by_type[entry.get("type", "<none>")].append((rel, entry))
    return by_type, {
        "files_read": len(files),
        "total_entries": total_entries,
        "parse_failures": failures,
        "non_list_files": non_list,
    }


def compute_census(data_dir):
    by_type, meta = collect_entries(data_dir)
    types = {}
    for jtype in sorted(TYPE_TO_KIND):
        rows = by_type.get(jtype, [])
        types[jtype] = {
            "kind": TYPE_TO_KIND[jtype][0],
            "kind_name": TYPE_TO_KIND[jtype][1],
            "total": len(rows),
            "copy_from": sum(1 for _, e in rows if "copy-from" in e),
            "abstract": sum(1 for _, e in rows if "abstract" in e),
            "id_less": sum(1 for _, e in rows if "id" not in e),
            # In this dataset every abstract entry is also id-less
            # (abstract entries carry "abstract": "<id>" instead of
            # "id"); the excludable set is the UNION, computed here so
            # validation never double-subtracts.
            "abstract_or_id_less": sum(
                1 for _, e in rows if "abstract" in e or "id" not in e),
            "extend": sum(1 for _, e in rows if "extend" in e),
            "relative": sum(1 for _, e in rows if "relative" in e),
            "proportional": sum(1 for _, e in rows if "proportional" in e),
        }
    return {"source": str(data_dir), **meta, "types": types}


# --------------------------------------------------------------------------
# Reference tables parsed from the pinned game source (never hardcoded)
# --------------------------------------------------------------------------

def parse_ter_furn_flags(mapdata_h):
    """Enum order of `enum class ter_furn_flag` from mapdata.h."""
    text = Path(mapdata_h).read_text(encoding="utf-8")
    m = re.search(r"enum class ter_furn_flag[^{]*\{(.*?)\};", text, re.S)
    if not m:
        raise SystemExit(f"ter_furn_flag enum not found in {mapdata_h}")
    names = []
    for line in m.group(1).splitlines():
        line = line.split("//")[0].strip().rstrip(",")
        if re.fullmatch(r"TFLAG_[A-Z0-9_]+", line):
            names.append(line)
    if "NUM_TFLAG_FLAGS" in names:
        names.remove("NUM_TFLAG_FLAGS")
    if not names:
        raise SystemExit("ter_furn_flag enum parsed empty")
    return names  # index in this list == enum value == hot_flags bit


def parse_connect_groups(connect_json):
    """Connect-group registry in load order (order of entries in the file)."""
    data = json.loads(Path(connect_json).read_text(encoding="utf-8"))
    return [e["id"] for e in data
            if isinstance(e, dict) and e.get("type") == "connect_group"
            and "id" in e]


def parse_game_color_names(color_cpp):
    """The game's colour-name set: every name registered with
    add_color in src/color.cpp ("c_green", "c_brown_green",
    "i_brown", ...). Parsed from the pinned source, never
    hardcoded."""
    text = Path(color_cpp).read_text(encoding="utf-8")
    names = set(re.findall(r'add_color\(\s*\w+,\s*"([^"]+)"', text))
    if not names:
        raise SystemExit(f"no add_color names parsed from {color_cpp}")
    return names


def game_color_name(raw):
    """src/color.cpp `color_from_string`'s normalisation of a
    def's colour string into a registered name: prefix "c_"
    unless the string already carries a prefix (second char
    "_"), then rewrite the deprecated lt/dk suffix spellings
    to light_/dark_."""
    name = raw
    if len(name) < 2 or name[1] != "_":
        name = "c_" + name
    return name.replace("lt", "light_").replace("dk", "dark_")


# --------------------------------------------------------------------------
# fg/bg sprite refs from the composed tileset tile_config.json
#
# A faithful port of the tileset crate's composed parsing, restricted
# to what its fg_refs tool emits (crates/tileset/src/bin/fg_refs.rs):
# one (fg, bg) pair per string id, first entry wins, refs are the
# section-local composed indices of the entry's primary sprite.
# Sprite refs are tagged tuples mirroring tileset::SpriteRef:
#   ("name", s) ("index", i) ("wname", s, w) ("windex", i, w)
#   ("list", [ref, ...])
# --------------------------------------------------------------------------

def _as_u64(value):
    """serde_json Number::as_u64: only non-negative integers."""
    if isinstance(value, bool) or not isinstance(value, int):
        return None
    return value if 0 <= value <= 0xFFFF_FFFF_FFFF_FFFF else None


def parse_sprite_ref(value):
    """tileset::parse_sprite_ref (lib.rs): parse an fg/bg value."""
    if isinstance(value, str):
        return None if value == "" else ("name", value)
    num = _as_u64(value)
    if num is not None:
        return ("index", num)
    if isinstance(value, list):
        out = [r for r in (parse_sprite_ref(v) for v in value)
               if r is not None]
        if not out:
            return None
        return out[0] if len(out) == 1 else ("list", out)
    if isinstance(value, dict):
        if "sprite" not in value:
            return None
        w = _as_u64(value.get("weight"))
        weight = (w if w is not None else 1) & 0xFFFF_FFFF  # as u32
        sprite = value["sprite"]
        if isinstance(sprite, str):
            return ("wname", sprite, weight)
        snum = _as_u64(sprite)
        if snum is not None:
            return ("windex", snum, weight)
        if isinstance(sprite, list):
            return parse_sprite_ref(sprite)
        return None
    return None


def _ref_weight(ref):
    """SpriteRef::weight: the weighted variants carry it, else 1."""
    return ref[2] if ref[0] in ("wname", "windex") else 1


def sprite_primary(ref):
    """SpriteRef::primary: flatten to the deterministic primary
    choice — highest weight, ties broken by list order."""
    if ref is None:
        return None
    tag = ref[0]
    if tag in ("name", "index"):
        return ref
    if tag == "wname":
        return ("name", ref[1])
    if tag == "windex":
        return ("index", ref[1])
    # ("list", items): first item is the initial best; a later item
    # replaces it only on a strictly greater weight.
    best = None
    best_w = 0
    for item in ref[1]:
        w = _ref_weight(item)
        if best is None or w > best_w:
            best, best_w = item, w
    return sprite_primary(best)


def primary_index(ref):
    """fg_refs.rs primary_index: the primary's composed index, or
    -1 when there is no ref or its primary is a name (a composed
    config's refs are indices; a name primary has no index)."""
    p = sprite_primary(ref)
    return p[1] if p is not None and p[0] == "index" else -1


def parse_fg_bg_refs(tile_config_path):
    """(refs, stats): string_id -> (fg_ref, bg_ref) from a composed
    tile_config.json, mirroring load_composed's entry registration
    (sections in order, tiles in order, first entry wins per id;
    additional_tiles are part of their parent entry, never separate
    rows — the fg_refs tool emits main entries only)."""
    path = Path(tile_config_path)
    if not path.exists():
        raise SystemExit(
            f"composed tile_config.json not found: {path} "
            "(the fg/bg join needs the tileset bundled with the data "
            "tree; pass --tile-config to override)")
    doc = json.loads(path.read_text(encoding="utf-8"))
    sections = doc.get("tiles-new")
    if not isinstance(sections, list):
        raise SystemExit(
            f"{path} has no tiles-new list — not a composed "
            "tile_config.json")
    refs = {}
    entries_seen = 0
    duplicate_ids = 0
    for section in sections:
        if not isinstance(section, dict):
            continue
        tiles = section.get("tiles")
        if not isinstance(tiles, list):
            continue
        for tile in tiles:
            if not isinstance(tile, dict) or "id" not in tile:
                continue
            raw_id = tile["id"]
            if isinstance(raw_id, str):
                ids = [raw_id]
            elif isinstance(raw_id, list):
                ids = [s for s in raw_id if isinstance(s, str)]
            else:
                continue
            if not ids:
                continue
            entries_seen += 1
            pair = (primary_index(parse_sprite_ref(tile.get("fg"))),
                    primary_index(parse_sprite_ref(tile.get("bg"))))
            for string_id in ids:
                if string_id in refs:
                    duplicate_ids += 1
                else:
                    refs[string_id] = pair
    stats = {
        "tile_config": str(path),
        "entries_seen": entries_seen,
        "ids_registered": len(refs),
        "duplicate_id_registrations_skipped": duplicate_ids,
        "ids_with_fg": sum(1 for fg, _ in refs.values() if fg >= 0),
        "ids_with_bg": sum(1 for _, bg in refs.values() if bg >= 0),
    }
    return refs, stats


# --------------------------------------------------------------------------
# Inheritance resolution
# --------------------------------------------------------------------------

def resolve_entries(rows):
    """Resolve copy-from chains for one JSON type.

    rows: [(relpath, entry)]. Returns (resolved_by_id, report) where
    resolved_by_id maps string_id -> fully merged entry dict for
    every non-abstract entry that carries an "id".

    Merge rule (documented in README.md): the parent's resolved
    dict is the base; the child overrides field-by-field, except
    that when both parent and child values for a key are dicts they
    merge one level deep (child subkeys win — this is how a child
    can override just `bash.ter_set`). Lists and scalars replace
    wholesale. An "extend" dict is then applied the CDDA way:
    list targets are appended to, dict targets updated, anything
    else set. "relative"/"proportional" are numeric load-time
    adjustments to fields this importer does not emit; they are
    counted in the census and otherwise ignored. Load directives
    (copy-from/abstract/extend/delete/relative/proportional) never
    survive into a resolved entry. Abstract entries are registered
    as copy-from parents under their "abstract" value but are never
    emitted themselves.
    """
    registry = {}   # key (id or abstract value) -> raw entry
    dup_keys = []
    for _, entry in rows:
        key = entry.get("id") or entry.get("abstract")
        if key is None:
            continue
        if key in registry:
            dup_keys.append(key)
        registry[key] = entry

    resolved_cache = {}
    unresolved = []   # (string_id, missing copy-from target)
    cycles = []

    def resolve(key, stack):
        if key in resolved_cache:
            return resolved_cache[key]
        if key in stack:
            cycles.append(list(stack) + [key])
            return {}
        raw = registry.get(key)
        if raw is None:
            return None
        merged = {}
        parent_key = raw.get("copy-from")
        if parent_key is not None:
            parent = resolve(parent_key, stack + (key,))
            if parent is None:
                unresolved.append((raw.get("id") or raw.get("abstract"),
                                   parent_key))
                parent = {}
            merged = copy.deepcopy(parent)
        for field, value in raw.items():
            if field in LOAD_DIRECTIVES:
                continue
            if isinstance(value, dict) and isinstance(merged.get(field), dict):
                combined = dict(merged[field])
                combined.update(copy.deepcopy(value))
                merged[field] = combined
            else:
                merged[field] = copy.deepcopy(value)
        ext = raw.get("extend")
        if isinstance(ext, dict):
            for field, value in ext.items():
                cur = merged.get(field)
                if isinstance(cur, list) and isinstance(value, list):
                    merged[field] = cur + copy.deepcopy(value)
                elif isinstance(cur, dict) and isinstance(value, dict):
                    combined = dict(cur)
                    combined.update(copy.deepcopy(value))
                    merged[field] = combined
                else:
                    merged[field] = copy.deepcopy(value)
        resolved_cache[key] = merged
        return merged

    out = {}
    for _, entry in rows:
        if "abstract" in entry or "id" not in entry:
            continue
        merged = resolve(entry["id"], ())
        if merged is not None:
            merged["id"] = entry["id"]
            merged["type"] = entry["type"]
            out[entry["id"]] = merged
    report = {
        "duplicate_registry_keys": sorted(set(dup_keys)),
        "unresolved_copy_from": [
            {"entry": a, "missing_parent": b} for a, b in unresolved],
        "copy_from_cycles": cycles,
    }
    return out, report


# --------------------------------------------------------------------------
# Def extraction (mirrors voxel_real_adapter.cpp)
# --------------------------------------------------------------------------

def extract_name(entry, string_id):
    """Name in wire form. Handles str and translation dicts
    ({"str": ...} / {"str_sp": ...}); field types take their first
    intensity level's name (the adapter's field_type::name(0)).
    Falls back to the string_id when no name exists at all."""
    name = entry.get("name")
    if isinstance(name, str) and name:
        return name, False
    if isinstance(name, dict):
        for key in ("str", "str_sp", "str_pl"):
            if isinstance(name.get(key), str) and name[key]:
                return name[key], False
    levels = entry.get("intensity_levels")
    if isinstance(levels, list) and levels and isinstance(levels[0], dict):
        lvl_name = levels[0].get("name")
        if isinstance(lvl_name, str) and lvl_name:
            return lvl_name, False
        if isinstance(lvl_name, dict) and lvl_name.get("str"):
            return lvl_name["str"], False
    return string_id, True


def as_str_list(value):
    if isinstance(value, str):
        return [value]
    if isinstance(value, list):
        return [v for v in value if isinstance(v, str)]
    return []


def extract_color_value(value):
    """One raw CDDA `color` JSON value -> (name, form) where
    form is "direct" (plain string), "array" (list — FIRST
    string entry wins, the Lane J rule in the module docstring),
    or None (no usable colour). A dict takes its "color" key
    recursively (the monster colour-object form)."""
    if isinstance(value, str):
        return (value, "direct") if value else (None, None)
    if isinstance(value, list):
        for v in value:
            if isinstance(v, str) and v:
                return v, "array"
        return None, None
    if isinstance(value, dict):
        return extract_color_value(value.get("color"))
    return None, None


def extract_color(entry, kind):
    """(name, form) for one resolved entry. Field types (kind
    3) carry no top-level `color`: theirs is intensity level
    0's, mirroring extract_name's use of that level."""
    if kind == 3:
        levels = entry.get("intensity_levels")
        if isinstance(levels, list) and levels and isinstance(levels[0], dict):
            return extract_color_value(levels[0].get("color"))
        return None, None
    return extract_color_value(entry.get("color"))


# --------------------------------------------------------------------------
# Parity P1 extraction (map §4.2): quantities, descriptions, item
# summaries, ter/furn extras, categories, recipes, meta
# --------------------------------------------------------------------------

_MASS_UNITS = {"g": 1.0, "kg": 1000.0, "mg": 0.001}
_VOLUME_UNITS = {"ml": 1.0, "l": 1000.0, "cl": 10.0}
_LENGTH_UNITS = {"mm": 1.0, "cm": 10.0, "m": 1000.0, "in": 25.4,
                 "meter": 1000.0, "meters": 1000.0,
                 "metre": 1000.0, "metres": 1000.0}
_DURATION_UNITS = {
    "s": 1, "sec": 1, "secs": 1, "second": 1, "seconds": 1,
    "m": 60, "min": 60, "mins": 60, "minute": 60, "minutes": 60,
    "h": 3600, "hour": 3600, "hours": 3600,
    "d": 86400, "day": 86400, "days": 86400,
    "w": 604800, "week": 604800, "weeks": 604800,
    "season": 7776000, "seasons": 7776000,
    "y": 31536000, "year": 31536000, "years": 31536000,
}
_NUM_UNIT_RE = re.compile(r"(\d+(?:\.\d+)?)\s*([a-zA-Z\"]+)")


def _unit_sum(value, units, stats, stat_key):
    """A CDDA quantity -> integer in the base unit (g / mL / mm).

    Accepts a bare number (already in the base unit, the game's
    convention) or a unit string, possibly compound ("1 kg 200
    g"). Unparseable forms return None and are counted in stats
    — never guessed."""
    if isinstance(value, bool):
        return None
    if isinstance(value, (int, float)):
        return int(round(value))
    if isinstance(value, str):
        total = 0.0
        matched = False
        for num, unit in _NUM_UNIT_RE.findall(value):
            factor = units.get(unit.lower())
            if factor is None:
                continue
            total += float(num) * factor
            matched = True
        if matched:
            return int(round(total))
    if value is not None:
        stats[stat_key] += 1
    return None


def parse_mass_g(value, stats):
    return _unit_sum(value, _MASS_UNITS, stats, "mass_unparsed")


def parse_volume_ml(value, stats):
    return _unit_sum(value, _VOLUME_UNITS, stats, "volume_unparsed")


def parse_length_mm(value, stats):
    return _unit_sum(value, _LENGTH_UNITS, stats, "length_unparsed")


def parse_duration_s(value, stats, recipe_moves=False):
    """A CDDA time_duration -> seconds. Strings are sums of
    number+unit pairs ("16 m", "2 days", "1 h 30 m"). A bare
    number is seconds, except for recipe `time`, where the
    game's int form is moves (100 moves = one 6-second turn at
    speed 100), converted with recipe_moves=True."""
    if isinstance(value, bool):
        return None
    if isinstance(value, (int, float)):
        if recipe_moves:
            return int(round(value * 6 / 100))
        return int(round(value))
    if isinstance(value, str):
        total = 0.0
        matched = False
        for num, unit in _NUM_UNIT_RE.findall(value):
            factor = _DURATION_UNITS.get(unit.lower())
            if factor is None:
                continue
            total += float(num) * factor
            matched = True
        if matched:
            return int(round(total))
    if value is not None:
        stats["duration_unparsed"] += 1
    return None


def parse_price_cents(value, stats):
    """A CDDA price -> integer cents. 0.I-1 writes prices as
    strings ("5 USD", "75 cent", "7 USD 50 cent"); a bare number
    is already cents (the game's internal unit)."""
    if isinstance(value, bool):
        return None
    if isinstance(value, (int, float)):
        return int(round(value))
    if isinstance(value, str):
        total = 0
        matched = False
        for num in re.findall(r"(\d+(?:\.\d+)?)\s*kUSD", value):
            total += int(round(float(num) * 100_000))
            matched = True
        for num in re.findall(r"(\d+(?:\.\d+)?)\s*(?:USD|dollars?)",
                              value):
            total += int(round(float(num) * 100))
            matched = True
        for num in re.findall(r"(\d+(?:\.\d+)?)\s*cents?\b", value):
            total += int(round(float(num)))
            matched = True
        if matched:
            return total
    if value is not None:
        stats["price_unparsed"] += 1
    return None


def extract_description(entry):
    """The def's prose description: a plain string, or a
    translation dict's str/str_sp (the only dict forms present
    in the pinned corpus). Anything else -> None."""
    desc = entry.get("description")
    if isinstance(desc, str) and desc:
        return desc
    if isinstance(desc, dict):
        for key in ("str", "str_sp", "str_pl"):
            val = desc.get(key)
            if isinstance(val, str) and val:
                return val
    return None


def _int_or_none(value):
    return value if isinstance(value, int) and not isinstance(value, bool) \
        else None


def _pairs(value):
    """[[name, level], ...] quality/component-style pairs ->
    [[name, int], ...], dropping malformed entries."""
    out = []
    if isinstance(value, list):
        for pair in value:
            if (isinstance(pair, list) and len(pair) >= 2
                    and isinstance(pair[0], str)
                    and isinstance(pair[1], (int, float))):
                out.append([pair[0], int(pair[1])])
    return out


def _nested_pairs(value):
    """Recipe components/tools: a list of alternative-groups,
    each a list of [id, count, ...] alternatives. Emitted as
    groups of [id, count] pairs (trailing markers like "LIST"
    are not carried)."""
    groups = []
    if isinstance(value, list):
        for group in value:
            if not isinstance(group, list):
                continue
            alts = []
            for alt in group:
                if (isinstance(alt, list) and len(alt) >= 2
                        and isinstance(alt[0], str)
                        and isinstance(alt[1], (int, float))):
                    alts.append([alt[0], int(alt[1])])
                elif isinstance(alt, str):
                    alts.append([alt, 1])
            if alts:
                groups.append(alts)
    return groups


def _use_action_names(value):
    """use_action (string, dict with "type", or a list mixing
    both) -> the action names, in order."""
    names = []

    def add(v):
        if isinstance(v, str) and v:
            names.append(v)
        elif isinstance(v, dict):
            t = v.get("type")
            if isinstance(t, str) and t:
                names.append(t)

    if isinstance(value, list):
        for v in value:
            add(v)
    else:
        add(value)
    return names


def _armor_portions(entry):
    """The item's `armor` portions (a list in 0.I-1; a lone
    dict is tolerated). Encumbrance is an int or a [min, max]
    pair; a portion without its own material_thickness takes
    the item root's, as the game resolves it."""
    raw = entry.get("armor")
    if isinstance(raw, dict):
        raw = [raw]
    portions = []
    if isinstance(raw, list):
        root_thick = entry.get("material_thickness")
        for part in raw:
            if not isinstance(part, dict):
                continue
            portion = {}
            covers = as_str_list(part.get("covers"))
            if covers:
                portion["covers"] = covers
            cov = _int_or_none(part.get("coverage"))
            if cov is not None:
                portion["coverage"] = cov
            enc = part.get("encumbrance")
            if isinstance(enc, int) and not isinstance(enc, bool):
                portion["encumbrance_min"] = enc
                portion["encumbrance_max"] = enc
            elif (isinstance(enc, list) and enc
                    and all(isinstance(x, int) for x in enc)):
                portion["encumbrance_min"] = enc[0]
                portion["encumbrance_max"] = enc[-1]
            thick = part.get("material_thickness", root_thick)
            if isinstance(thick, (int, float)) \
                    and not isinstance(thick, bool):
                portion["material_thickness"] = float(thick)
            # Slice 2b: portion layer override + portion
            # material override ([type, covered_by_mat,
            # thickness] triples — the part_material inputs
            # item_factory.cpp resolves protection from).
            layers = as_str_list(part.get("layers"))
            if layers:
                portion["layers"] = layers
            pmats = []
            raw_mats = part.get("material")
            if isinstance(raw_mats, list):
                for m in raw_mats:
                    if isinstance(m, dict) and isinstance(
                            m.get("type"), str):
                        cover = m.get("covered_by_mat", 100)
                        pthick = m.get("thickness")
                        pmats.append([
                            m["type"],
                            cover if isinstance(cover, (int, float))
                            and not isinstance(cover, bool) else 100,
                            float(pthick) if isinstance(
                                pthick, (int, float))
                            and not isinstance(pthick, bool) else None,
                        ])
            if pmats:
                portion["materials"] = pmats
            if portion:
                portions.append(portion)
    return portions


def _repair_action(entry):
    """The item's `repair_item` use-action parameters
    (slice 2b; iuse_actor.cpp repair_item_actor::load):
    materials it can repair, skill, cost_scaling,
    tool_quality, move_cost, and the item_action_type
    (repair_fabric / repair_metal). None when the item
    carries no repair_item action."""
    raw = entry.get("use_action")
    actions = raw if isinstance(raw, list) else [raw]
    for action in actions:
        if isinstance(action, dict) \
                and action.get("type") == "repair_item":
            out = {}
            mats = as_str_list(action.get("materials"))
            if mats:
                out["materials"] = mats
            skill = action.get("skill")
            if isinstance(skill, str) and skill:
                out["skill"] = skill
            for field in ("cost_scaling",):
                val = action.get(field)
                if isinstance(val, (int, float)) \
                        and not isinstance(val, bool):
                    out[field] = float(val)
            for field in ("tool_quality", "move_cost"):
                val = _int_or_none(action.get(field))
                if val is not None:
                    out[field] = val
            iat = action.get("item_action_type")
            if isinstance(iat, str) and iat:
                out["item_action_type"] = iat
            return out or None
    return None


def _heal_action(entry):
    """The item's `heal` use-action parameters (slice 6;
    iuse_actor.cpp heal_actor::load): limb/head/torso
    instant power, bandages/disinfectant power, bleed
    levels, bite/infect chances, move_cost. Only present
    fields are emitted; defaults are the sim's (load's
    derived defaults are NOT baked in)."""
    raw = entry.get("use_action")
    actions = raw if isinstance(raw, list) else [raw]
    for action in actions:
        if isinstance(action, dict) and action.get("type") == "heal":
            out = {}
            for field in ("limb_power", "head_power", "torso_power",
                          "bandages_power", "disinfectant_power",
                          "bite", "infect"):
                val = action.get(field)
                if isinstance(val, (int, float)) \
                        and not isinstance(val, bool):
                    out[field] = float(val)
            for field in ("bleed", "move_cost"):
                val = _int_or_none(action.get(field))
                if val is not None:
                    out[field] = val
            return out or None
    return None


def _pocket_info(entry, stats):
    """The item's pockets (slice 3): resolved `pocket_data`
    entries in order, quantities in base units. Only the
    fields container/volume rules read; a pocket with no
    pocket_type defaults to CONTAINER (item_pocket.cpp
    pocket_data::load optional default)."""
    raw = entry.get("pocket_data")
    if isinstance(raw, dict):
        raw = [raw]
    if not isinstance(raw, list):
        return []
    out = []
    for pkt in raw:
        if not isinstance(pkt, dict):
            continue
        row = {}
        ptype = pkt.get("pocket_type")
        row["pocket_type"] = ptype if isinstance(ptype, str) and ptype \
            else "CONTAINER"
        vol = parse_volume_ml(pkt.get("max_contains_volume"), stats)
        if vol is not None:
            row["max_contains_volume_ml"] = vol
        weight = parse_mass_g(pkt.get("max_contains_weight"), stats)
        if weight is not None:
            row["max_contains_weight_g"] = weight
        length = parse_length_mm(pkt.get("max_item_length"), stats)
        if length is not None:
            row["max_item_length_mm"] = length
        if pkt.get("holster") is True:
            row["holster"] = True
        out.append(row)
    return out


def extract_item_info(entry, stats):
    """The P1 item summary (map §4.2) from a RESOLVED item
    entry. Only present fields are emitted. In 0.I-1 the
    book/comestible/tool data lives on the item root (there
    are no `book`/`comestible`/`tool` sub-objects); subtype
    membership comes from the resolved `subtypes` list."""
    info = {}
    weight = parse_mass_g(entry.get("weight"), stats)
    if weight is not None:
        info["weight_g"] = weight
    volume = parse_volume_ml(entry.get("volume"), stats)
    if volume is not None:
        info["volume_ml"] = volume
    length = parse_length_mm(entry.get("length"), stats)
    if length is None:
        length = parse_length_mm(entry.get("longest_side"), stats)
    if length is not None:
        info["length_mm"] = length
    category = entry.get("category")
    if isinstance(category, str) and category:
        info["category"] = category
    materials = as_str_list(entry.get("material"))
    if materials:
        info["materials"] = materials
    price = parse_price_cents(entry.get("price"), stats)
    if price is not None:
        info["price_cents"] = price
    for field in ("charges", "count"):
        val = _int_or_none(entry.get(field))
        if val is not None:
            info[field] = val
    ammo_type = entry.get("ammo_type")
    if isinstance(ammo_type, str) and ammo_type:
        info["ammo_type"] = ammo_type
    qualities = _pairs(entry.get("qualities"))
    if qualities:
        info["qualities"] = qualities
    actions = _use_action_names(entry.get("use_action"))
    if actions:
        info["use_actions"] = actions
    # Live emitters (2026-12-26): transform use-action target
    # (flashlight -> flashlight_on carries LIGHT_300; the
    # transform IS the on/off state in CDDA's model).
    ua = entry.get("use_action")
    for act in (ua if isinstance(ua, list) else [ua]):
        if isinstance(act, dict) and act.get("type") == "transform" \
                and isinstance(act.get("target"), str):
            info["transform_target"] = act["target"]
            break
    portions = _armor_portions(entry)
    if portions:
        info["armor"] = portions
    # Slice 2b item properties + repair: warmth (root int),
    # the item's own flags (NO_REPAIR / UNBREAKABLE / FRAGILE
    # / STURDY / VARSIZE / FIT and the layer flags — item
    # flags were never emitted on the def row, which carries
    # ter/furn/vpart flags only), derived armor layers, and
    # the repair_item use-action parameters.
    warmth = _int_or_none(entry.get("warmth"))
    if warmth is not None:
        info["warmth"] = warmth
    item_flags = as_str_list(entry.get("flags"))
    if item_flags:
        info["flags"] = item_flags
    if portions:
        # item_factory.cpp: all_layers from the layer flags
        # in PERSONAL..AURA order, NORMAL when none, then
        # unioned with every portion's own layers.
        layers = [flag for flag in (
            "PERSONAL", "SKINTIGHT", "NORMAL", "WAIST",
            "OUTER", "BELTED", "AURA") if flag in item_flags]
        if not layers:
            layers = ["NORMAL"]
        for portion in portions:
            for layer in portion.get("layers", []):
                if layer not in layers:
                    layers.append(layer)
        info["layers"] = layers
    repair = _repair_action(entry)
    if repair is not None:
        info["repair"] = repair
    heal = _heal_action(entry)
    if heal is not None:
        info["heal"] = heal
    pockets = _pocket_info(entry, stats)
    if pockets:
        info["pockets"] = pockets
    subtypes = set(as_str_list(entry.get("subtypes")))
    if "comestible_type" in entry or "COMESTIBLE" in subtypes:
        comestible = {}
        for field in ("calories", "quench", "healthy", "fun"):
            val = _int_or_none(entry.get(field))
            if val is not None:
                comestible[field] = val
        ctype = entry.get("comestible_type")
        if isinstance(ctype, str) and ctype:
            comestible["comestible_type"] = ctype
        spoils = parse_duration_s(entry.get("spoils_in"), stats)
        if spoils is not None:
            comestible["spoils_in_seconds"] = spoils
        info["comestible"] = comestible
    if "BOOK" in subtypes or "read_skill" in entry \
            or "max_level" in entry:
        book = {}
        skill = entry.get("read_skill")
        if isinstance(skill, str) and skill:
            book["skill"] = skill
        for field in ("max_level", "required_level", "intelligence",
                      "chapters"):
            val = _int_or_none(entry.get(field))
            if val is not None:
                book[field] = val
        time_s = parse_duration_s(entry.get("time"), stats)
        if time_s is not None:
            book["time_seconds"] = time_s
        info["book"] = book
    if "TOOL" in subtypes or "charges_per_use" in entry \
            or "max_charges" in entry:
        tool = {}
        for field in ("charges_per_use", "max_charges"):
            val = _int_or_none(entry.get(field))
            if val is not None:
                tool[field] = val
        info["tool"] = tool
    if "GUN" in subtypes:
        gun = {}
        ammo = as_str_list(entry.get("ammo"))
        if ammo:
            gun["ammo"] = ammo
        skill = entry.get("skill")
        if isinstance(skill, str) and skill:
            gun["skill"] = skill
        reload_moves = _int_or_none(entry.get("reload"))
        if reload_moves is not None:
            gun["reload_moves"] = reload_moves
        info["gun"] = gun
    if "AMMO" in subtypes:
        ammo = {}
        if isinstance(ammo_type, str) and ammo_type:
            ammo["ammo_type"] = ammo_type
        count = _int_or_none(entry.get("count"))
        if count is not None:
            ammo["count"] = count
        info["ammo"] = ammo
    return info or None


def extract_examine_action(entry):
    """examine_action: a plain string, or an object whose
    "type" names the actor (the cardreader form)."""
    val = entry.get("examine_action")
    if isinstance(val, str) and val:
        return val
    if isinstance(val, dict):
        t = val.get("type")
        if isinstance(t, str) and t:
            return t
    return None


def _yield_ids(obj):
    """deconstruct/bash yield item ids, in order, deduped."""
    ids = []
    if isinstance(obj, dict):
        items = obj.get("items")
        if isinstance(items, list):
            for item in items:
                if isinstance(item, dict):
                    iid = item.get("item")
                    if isinstance(iid, str) and iid and iid not in ids:
                        ids.append(iid)
    return ids


def build_item_categories(by_type):
    """The item_category table: id -> display name (the
    name_header form the inventory selector prints), sort
    rank. Emitted in (sort_rank, id) order."""
    cats = []
    for _, entry in by_type.get("ITEM_CATEGORY", []):
        cid = entry.get("id")
        if not isinstance(cid, str) or not cid:
            continue
        name = ""
        header = entry.get("name_header")
        if isinstance(header, str):
            name = header
        elif isinstance(header, dict):
            name = header.get("str") or header.get("str_sp") or ""
        rank = _int_or_none(entry.get("sort_rank"))
        cats.append({"id": cid, "name": name,
                     "sort_rank": rank if rank is not None else 0})
    cats.sort(key=lambda c: (c["sort_rank"], c["id"]))
    return cats


def _recipe_key(entry):
    """A recipe's identity: its "id" if it ever carries one,
    else result + variant + id_suffix (the game's recipe_id
    rule — "hoodie_shark" is result "hoodie", variant
    "shark"). None when there is no result to key on."""
    rid = entry.get("id")
    if isinstance(rid, str) and rid:
        return rid
    result = entry.get("result")
    if isinstance(result, str) and result:
        key = result
        for part in (entry.get("variant"), entry.get("id_suffix")):
            if isinstance(part, str) and part:
                key += f"_{part}"
        return key
    return None


def _nested_pairs_marked(value):
    """Like `_nested_pairs` but keeps the third element's
    LIST marker: groups of [id, count, is_list]. A LIST
    alternative is not an item — it references a requirement
    whose own alternatives splice into the group (CDDA's
    requirement LIST semantics)."""
    groups = []
    if isinstance(value, list):
        for group in value:
            if not isinstance(group, list):
                continue
            alts = []
            for alt in group:
                if (isinstance(alt, list) and len(alt) >= 2
                        and isinstance(alt[0], str)
                        and isinstance(alt[1], (int, float))):
                    alts.append([alt[0], int(alt[1]),
                                 len(alt) >= 3 and alt[2] == "LIST"])
                elif isinstance(alt, str):
                    alts.append([alt, 1, False])
            if alts:
                groups.append(alts)
    return groups


def _expand_list_refs(groups, raw_reqs, field, stats, stack=()):
    """Splice LIST alternatives out of parsed `groups`:
    [req_id, n, LIST] is replaced by the referenced
    requirement's own `field` alternatives (recursively
    expanded), counts scaled by n. `raw_reqs` maps
    requirement id -> its copy-from-resolved raw entry.
    Every LIST target in the pinned corpus expands to a
    single alternatives group (the `*_any` pattern and
    single-group bundles like steel_standard); a target
    with several groups is flattened into the group —
    counted in stats so the approximation is visible, and
    currently zero in the corpus."""
    out = []
    for group in groups:
        alts = []
        for item_id, count, is_list in group:
            if is_list and item_id in raw_reqs and item_id not in stack:
                sub = _expand_list_refs(
                    _nested_pairs_marked(raw_reqs[item_id].get(field)),
                    raw_reqs, field, stats, stack + (item_id,))
                if len(sub) > 1:
                    stats["list_multi_group_targets"] += 1
                for sub_group in sub:
                    for sub_id, sub_count in sub_group:
                        alts.append([sub_id, sub_count * count])
            else:
                if is_list:
                    stats["list_unresolved"] += 1
                alts.append([item_id, count])
        if alts:
            out.append(alts)
    return out


def _quality_pairs(value):
    """Recipe/requirement `qualities`: [{id, level}, ...] ->
    [[id, level], ...]."""
    out = []
    if isinstance(value, list):
        for q in value:
            if isinstance(q, dict) and isinstance(q.get("id"), str):
                level = _int_or_none(q.get("level"))
                out.append([q["id"], level if level is not None else 0])
    return out


def build_requirements(by_type, stats):
    """`requirement_data` by id (Parity P4): the named
    component/tool/quality bundles recipes reference through
    `using`. 3,034 of the pinned corpus's recipes use `using`
    and P1 carried none of it — 1,018 recipes imported with
    no components, tools or qualities at all (e.g.
    knuckle_impact, whose blacksmithing requirements vanished,
    leaving the crafting screen to call it craftable from
    nothing). copy-from inheritance is resolved by field: a
    child overrides the fields it names. LIST references
    inside the groups are spliced (see `_expand_list_refs`).
    Returns (expanded, raw): the expanded table for `using`,
    plus the copy-from-resolved raw entries, which recipe
    literal groups need for their own LIST refs (1,883
    recipes carry those)."""
    by_id = {}
    for _rel, entry in by_type.get("requirement", []):
        rid = entry.get("id")
        if isinstance(rid, str) and rid and rid not in by_id:
            by_id[rid] = entry

    def resolve(rid, stack=()):
        entry = by_id.get(rid)
        if entry is None:
            return {}
        out = {}
        parent_ref = entry.get("copy-from")
        if isinstance(parent_ref, str) and parent_ref in by_id \
                and parent_ref not in stack:
            out.update(resolve(parent_ref, stack + (parent_ref,)))
        for field in ("components", "tools", "qualities"):
            if field in entry:
                out[field] = entry[field]
        return out

    raw = {rid: resolve(rid) for rid in by_id}
    reqs = {}
    for rid, r in raw.items():
        reqs[rid] = {
            "components": _expand_list_refs(
                _nested_pairs_marked(r.get("components")),
                raw, "components", stats),
            "tools": _expand_list_refs(
                _nested_pairs_marked(r.get("tools")),
                raw, "tools", stats),
            "qualities": _quality_pairs(r.get("qualities")),
        }
    return reqs, raw


def build_recipes(by_type, stats):
    """The full recipe corpus as a defs section. Recipes have
    no "id" in the JSON, so each concrete entry is keyed by
    _recipe_key and pushed through the same resolve_entries
    inheritance machinery as the def kinds (997 of 5,632 rows
    use copy-from). Duplicate derived keys (same result, no
    suffix — genuinely ambiguous in the game too) keep every
    entry under a "#n" disambiguated key and are counted."""
    rows = by_type.get("recipe", [])
    stats["recipes_raw"] = len(rows)
    # copy-from names a parent by its recipe id (result +
    # suffix) or abstract name; a child with no result of its
    # own inherits the parent's, so its key is derived through
    # the chain (16 hoodie colour variants and the water-wheel
    # suffix variants in the pinned corpus rely on this).
    raw_by_key = {}
    for _, entry in rows:
        k = entry.get("abstract") or _recipe_key(entry)
        if isinstance(k, str) and k and k not in raw_by_key:
            raw_by_key[k] = entry

    def deep_result(entry, stack=()):
        result = entry.get("result")
        if isinstance(result, str) and result:
            return result
        parent_ref = entry.get("copy-from")
        if isinstance(parent_ref, str) and parent_ref in raw_by_key \
                and parent_ref not in stack:
            parent = raw_by_key[parent_ref]
            if parent is not entry:
                return deep_result(parent, stack + (parent_ref,))
        return None

    def deep_key(entry, stack=()):
        own = _recipe_key(entry)
        if own:
            return own
        # No result of its own: the key is the inherited
        # result plus this entry's own variant/id_suffix
        # discriminator, if it carries one.
        inherited = deep_result(entry, stack)
        if inherited:
            disc = entry.get("variant") or entry.get("id_suffix")
            if isinstance(disc, str) and disc:
                return f"{inherited}_{disc}"
            return inherited
        return None

    prepared = []
    seen_keys = Counter()
    for rel, entry in rows:
        if "abstract" in entry:
            prepared.append((rel, entry))
            continue
        key = deep_key(entry)
        if key is None:
            stats["recipes_unkeyable"] += 1
            continue
        seen_keys[key] += 1
        if seen_keys[key] > 1:
            key = f"{key}#{seen_keys[key]}"
            stats["recipes_dup_keys"] += 1
        keyed = dict(entry)
        keyed["id"] = key
        prepared.append((rel, keyed))
    resolved, _report = resolve_entries(prepared)
    reqs_cache = None
    out = []
    for key in sorted(resolved):
        entry = resolved[key]
        result = entry.get("result")
        if not isinstance(result, str) or not result:
            stats["recipes_no_result_after_resolve"] += 1
            continue
        rec = {"id": key, "result": result}
        suffix = entry.get("id_suffix")
        if isinstance(suffix, str) and suffix:
            rec["id_suffix"] = suffix
        variant = entry.get("variant")
        if isinstance(variant, str) and variant:
            rec["variant"] = variant
        for field in ("category", "subcategory", "skill_used"):
            val = entry.get(field)
            if isinstance(val, str) and val:
                rec[field] = val
        difficulty = _int_or_none(entry.get("difficulty"))
        if difficulty is not None:
            rec["difficulty"] = difficulty
        time_s = parse_duration_s(entry.get("time"), stats,
                                  recipe_moves=True)
        if time_s is not None:
            rec["time_seconds"] = time_s
        # Components/tools: parse with LIST markers kept,
        # splice any LIST refs (Parity P4), then fold in the
        # `using` requirements: each [requirement id,
        # multiplier] appends the requirement's groups with
        # counts scaled by the multiplier (quality levels are
        # not scaled; a duplicated quality keeps the higher
        # level) — the same merge the game does when it folds
        # requirement_data into a recipe.
        comp_groups = _nested_pairs_marked(entry.get("components"))
        tool_groups = _nested_pairs_marked(entry.get("tools"))
        qualities = _quality_pairs(entry.get("qualities"))
        using = _pairs(entry.get("using"))
        needs_reqs = bool(using) or any(
            alt[2] for g in comp_groups + tool_groups for alt in g)
        expanded_reqs, raw_reqs = {}, {}
        if needs_reqs:
            if reqs_cache is None:
                reqs_cache = build_requirements(by_type, stats)
            expanded_reqs, raw_reqs = reqs_cache

        def plain(groups, field):
            if any(alt[2] for g in groups for alt in g):
                return _expand_list_refs(groups, raw_reqs, field, stats)
            return [[[a[0], a[1]] for a in g] for g in groups]

        components = plain(comp_groups, "components")
        tools = plain(tool_groups, "tools")
        if using:
            reqs = expanded_reqs
            for req_id, mult in using:
                req = reqs.get(req_id)
                if req is None:
                    stats["recipes_using_unresolved"] += 1
                    continue
                for group in req["components"]:
                    components.append([[i, c * mult] for i, c in group])
                for group in req["tools"]:
                    tools.append([[i, c * mult] for i, c in group])
                for qid, lvl in req["qualities"]:
                    for have_q in qualities:
                        if have_q[0] == qid:
                            have_q[1] = max(have_q[1], lvl)
                            break
                    else:
                        qualities.append([qid, lvl])
        if components:
            rec["components"] = components
        if tools:
            rec["tools"] = tools
        if qualities:
            rec["qualities"] = qualities
        flags = as_str_list(entry.get("flags"))
        if flags:
            rec["flags"] = flags
        out.append(rec)
    stats["recipes_emitted"] = len(out)
    return out


def build_recipe_categories(by_type):
    """The crafting category table (Parity P4): CDDA's
    `recipe_category` entries (data/json/recipes/recipes.json)
    in file order — the crafting GUI's tab order — each with
    its declared `recipe_subcategories` list (the subtab
    order). The P1 recipe corpus carries only the per-recipe
    category/subcategory ids; the tab organisation itself
    lives here."""
    out = []
    for _rel, entry in by_type.get("recipe_category", []):
        cid = entry.get("id")
        if not isinstance(cid, str) or not cid:
            continue
        subs = as_str_list(entry.get("recipe_subcategories"))
        out.append({"id": cid, "subcategories": subs})
    return out


def build_qualities(by_type):
    """Tool quality id -> display name (Parity P4):
    data/json/tool_qualities.json. The crafting detail pane
    prints "tool with <name> of <level> or more"; the name is
    a translation object ({"str": ...}) or a plain string."""
    out = []
    for _rel, entry in by_type.get("tool_quality", []):
        qid = entry.get("id")
        if not isinstance(qid, str) or not qid:
            continue
        name = entry.get("name")
        if isinstance(name, dict):
            name = name.get("str")
        if not isinstance(name, str) or not name:
            name = qid
        out.append({"id": qid, "name": name})
    return out


def build_materials(by_type):
    """The material table (slice 2b): resolved `material`
    entries (data/json/materials.json, copy-from applied by
    the same machinery as the def kinds), sorted by id.
    Carries what durability/repair/protection read: display
    name, `repaired_with` component item, `repair_difficulty`,
    `resist` per damage type, `dmg_adj` condition adjectives
    (material.cpp dmg_adj), and `chip_resist`. Only present
    fields are emitted."""
    resolved, _report = resolve_entries(by_type.get("material", []))
    out = []
    for mid in sorted(resolved):
        entry = resolved[mid]
        row = {"id": mid}
        name = entry.get("name")
        if isinstance(name, dict):
            name = name.get("str")
        if isinstance(name, str) and name:
            row["name"] = name
        repaired = entry.get("repaired_with")
        if isinstance(repaired, str) and repaired:
            row["repaired_with"] = repaired
        difficulty = _int_or_none(entry.get("repair_difficulty"))
        if difficulty is not None:
            row["repair_difficulty"] = difficulty
        resist = entry.get("resist")
        if isinstance(resist, dict):
            clean = {k: v for k, v in resist.items()
                     if isinstance(k, str)
                     and isinstance(v, (int, float))
                     and not isinstance(v, bool)}
            if clean:
                row["resist"] = clean
        dmg_adj = as_str_list(entry.get("dmg_adj"))
        if dmg_adj:
            row["dmg_adj"] = dmg_adj
        chip = _int_or_none(entry.get("chip_resist"))
        if chip is not None:
            row["chip_resist"] = chip
        out.append(row)
    return out


def _energy_j(value):
    """A CDDA energy value -> joules. Unit strings
    ("5 J", "1 kJ", "-25 kJ"); a bare number is kJ (the
    units assign convention, cf. _energy_drain_positive).
    None when absent/unparseable."""
    if isinstance(value, bool):
        return None
    if isinstance(value, (int, float)):
        return int(round(value * 1000))
    if isinstance(value, str):
        m = re.match(r"\s*(-?\d+(?:\.\d+)?)\s*(kJ|J|mJ)?\s*$", value)
        if m:
            factor = {"kJ": 1000, "J": 1, "mJ": 0.001}.get(m.group(2), 1000)
            return int(round(float(m.group(1)) * factor))
    return None


def build_bionics(by_type):
    """The bionic table (Classic-menus slice 6): resolved
    `bionic` entries (data/json/bionics.json), sorted by
    id. Carries what the Bionics screen + activation
    dispatcher read (bionics.cpp bionic_data::load):
    name/description, flags, act/deact/react/trigger
    costs in joules, charge_time seconds, capacity
    joules, fuel_options + fuel_efficiency,
    is_remote_fueled, activated_on_install, occupied
    bodyparts and encumbrance pairs. Only present fields
    are emitted."""
    resolved, _report = resolve_entries(by_type.get("bionic", []))
    out = []
    for bid in sorted(resolved):
        entry = resolved[bid]
        name, _fb = extract_name(entry, bid)
        row = {"id": bid, "name": name}
        desc = extract_description(entry)
        if desc:
            row["description"] = desc
        flags = as_str_list(entry.get("flags"))
        if flags:
            row["flags"] = flags
        for field, key in (("act_cost", "act_cost_j"),
                           ("deact_cost", "deact_cost_j"),
                           ("react_cost", "react_cost_j"),
                           ("trigger_cost", "trigger_cost_j"),
                           ("capacity", "capacity_j")):
            val = _energy_j(entry.get(field))
            if val is not None:
                row[key] = val
        stats = {"duration_unparsed": 0}
        charge = parse_duration_s(entry.get("time"), stats)
        if charge:
            row["charge_time_s"] = charge
        fuel_opts = as_str_list(entry.get("fuel_options"))
        if fuel_opts:
            row["fuel_options"] = fuel_opts
        eff = entry.get("fuel_efficiency")
        if isinstance(eff, (int, float)) and not isinstance(eff, bool):
            row["fuel_efficiency"] = float(eff)
        if entry.get("is_remote_fueled") is True:
            row["is_remote_fueled"] = True
        if entry.get("activated_on_install") is True:
            row["activated_on_install"] = True
        for field in ("occupied_bodyparts", "encumbrance"):
            pairs = _pairs(entry.get(field))
            if pairs:
                row[field] = pairs
        out.append(row)
    return out


def build_mutations(by_type):
    """The mutation/trait table (slice 6): resolved
    `mutation` entries (data/json/mutations/*.json),
    sorted by id. CDDA traits ARE mutation defs
    (mutation_data.cpp mutation_branch::load). Carries
    what the Mutations screen + activation dispatcher
    read: name/description, points, active,
    starts_active, cost + drain flags (kcal/thirst/
    sleepiness/mana), cooldown seconds (JSON `time`),
    player_display, starting_trait, category,
    activation_msg, valid, purifiable. Defaults follow
    the loader (player_display/valid/purifiable true);
    only non-default booleans are emitted."""
    resolved, _report = resolve_entries(by_type.get("mutation", []))
    out = []
    for mid in sorted(resolved):
        entry = resolved[mid]
        name, _fb = extract_name(entry, mid)
        row = {"id": mid, "name": name}
        desc = extract_description(entry)
        if desc:
            row["description"] = desc
        points = _int_or_none(entry.get("points"))
        if points is not None:
            row["points"] = points
        for field in ("active", "starts_active", "kcal", "thirst",
                      "sleepiness", "mana", "starting_trait"):
            if entry.get(field) is True:
                row[field] = True
        cost = _int_or_none(entry.get("cost"))
        if cost:
            row["cost"] = cost
        stats = {"duration_unparsed": 0}
        cooldown = parse_duration_s(entry.get("time"), stats)
        if cooldown:
            row["cooldown_s"] = cooldown
        for field in ("player_display", "valid", "purifiable"):
            if entry.get(field) is False:
                row[field] = False
        category = as_str_list(entry.get("category"))
        if category:
            row["category"] = category
        msg = entry.get("activation_msg")
        if isinstance(msg, dict):
            msg = msg.get("str")
        if isinstance(msg, str) and msg:
            row["activation_msg"] = msg
        out.append(row)
    return out


def _quality_groups(value):
    """Construction `qualities` -> alternative groups of
    [id, level] pairs. CDDA load_obj_list (requirements.cpp)
    accepts both the grouped form [[{id, level}, ...], ...]
    (alternatives within a group) and the flat form
    [{id, level}, ...] (each quality mandatory = its own
    single-alternative group)."""
    groups = []
    if isinstance(value, list):
        for entry in value:
            if isinstance(entry, list):
                group = _quality_pairs(entry)
                if group:
                    groups.append(group)
            elif isinstance(entry, dict):
                pair = _quality_pairs([entry])
                if pair:
                    groups.append(pair)
    return groups


def build_constructions(by_type, stats):
    """The construction tables (Classic-menus slice 7):
    `construction` entries (data/json/construction/*.json)
    in SOURCE order — stage order within a group and the
    group list order are load-order semantics in CDDA
    (construction.cpp construction_menu /
    valid_constructions_near_player), so unlike bionics
    these are NOT sorted by id. Plus the
    `construction_group` name table and the
    `construction_category` tab table in file order
    (ALL first, FILTER last).

    Per construction (construction.cpp load_construction):
    group, category (default OTHER), required_skills
    [[skill, level], ...] (legacy skill+difficulty folds
    to one pair, skill defaulting to fabrication), time
    seconds, components/tools alternative groups with
    LIST refs spliced and `using` requirement bundles
    folded exactly as build_recipes folds them (a LIST
    `using` entry splices the bundle's alternatives into
    one group — requirements.cpp inline_requirements),
    qualities as alternative groups, pre_terrain list,
    pre_flags [[flag, force_terrain], ...], pre_special /
    post_special name lists, post_terrain, pre_note,
    on_display (default true), dark_craftable, strict.
    Byproducts / do_turn_special / vehicle_start are NOT
    imported: the sim declares those constructions'
    yields unspawned / specials unsupported by name
    rather than inventing item-group rolls."""
    resolved, _report = resolve_entries(by_type.get("construction", []))
    reqs_cache = None
    out = []
    for cid, entry in resolved.items():
        row = {"id": cid}
        group = entry.get("group")
        if isinstance(group, str) and group:
            row["group"] = group
        category = entry.get("category")
        row["category"] = category if isinstance(category, str) \
            and category else "OTHER"
        skills = _pairs(entry.get("required_skills"))
        if not skills:
            skill = entry.get("skill")
            difficulty = _int_or_none(entry.get("difficulty"))
            skills = [[skill if isinstance(skill, str) and skill
                       else "fabrication",
                       difficulty if difficulty is not None else 0]]
        row["required_skills"] = skills
        time_s = parse_duration_s(entry.get("time"), stats)
        if time_s is not None:
            row["time_seconds"] = time_s
        comp_groups = _nested_pairs_marked(entry.get("components"))
        tool_groups = _nested_pairs_marked(entry.get("tools"))
        qualities = _quality_groups(entry.get("qualities"))
        using_raw = entry.get("using")
        using = []
        if isinstance(using_raw, list):
            for u in using_raw:
                if (isinstance(u, list) and len(u) >= 2
                        and isinstance(u[0], str)
                        and isinstance(u[1], (int, float))):
                    using.append((u[0], int(u[1]),
                                  len(u) >= 3 and u[2] == "LIST"))
        needs_reqs = bool(using) or any(
            alt[2] for g in comp_groups + tool_groups for alt in g)
        expanded_reqs, raw_reqs = {}, {}
        if needs_reqs:
            if reqs_cache is None:
                reqs_cache = build_requirements(by_type, stats)
            expanded_reqs, raw_reqs = reqs_cache

        def plain(groups, field):
            if any(alt[2] for g in groups for alt in g):
                return _expand_list_refs(groups, raw_reqs, field, stats)
            return [[[a[0], a[1]] for a in g] for g in groups]

        components = plain(comp_groups, "components")
        tools = plain(tool_groups, "tools")
        for req_id, mult, is_list in using:
            req = expanded_reqs.get(req_id)
            if req is None:
                stats["constructions_using_unresolved"] += 1
                continue
            for field, target in (("components", components),
                                  ("tools", tools)):
                if is_list:
                    alts = [[i, c * mult] for g in req[field]
                            for i, c in g]
                    if alts:
                        target.append(alts)
                else:
                    for g in req[field]:
                        target.append([[i, c * mult] for i, c in g])
            for qid, lvl in req["qualities"]:
                for have_q in qualities:
                    if len(have_q) == 1 and have_q[0][0] == qid:
                        have_q[0][1] = max(have_q[0][1], lvl)
                        break
                else:
                    qualities.append([[qid, lvl]])
        if components:
            row["components"] = components
        if tools:
            row["tools"] = tools
        if qualities:
            row["qualities"] = qualities
        pre_terrain = as_str_list(entry.get("pre_terrain"))
        if pre_terrain:
            row["pre_terrain"] = pre_terrain
        pre_flags = []
        raw_flags = entry.get("pre_flags")
        if isinstance(raw_flags, (str, dict)):
            raw_flags = [raw_flags]
        if isinstance(raw_flags, list):
            for flag in raw_flags:
                if isinstance(flag, str) and flag:
                    pre_flags.append([flag, False])
                elif isinstance(flag, dict) \
                        and isinstance(flag.get("flag"), str):
                    pre_flags.append(
                        [flag["flag"],
                         flag.get("force_terrain") is True])
        if pre_flags:
            row["pre_flags"] = pre_flags
        for field in ("pre_special", "post_special"):
            specials = as_str_list(entry.get(field))
            if specials:
                row[field] = specials
        post = entry.get("post_terrain")
        if isinstance(post, str) and post:
            row["post_terrain"] = post
        note = entry.get("pre_note")
        if isinstance(note, dict):
            note = note.get("str")
        if isinstance(note, str) and note:
            row["pre_note"] = note
        if entry.get("on_display") is False:
            row["on_display"] = False
        if entry.get("dark_craftable") is True:
            row["dark_craftable"] = True
        if entry.get("strict") is True:
            row["strict"] = True
        out.append(row)
    groups = []
    resolved_groups, _ = resolve_entries(
        by_type.get("construction_group", []))
    for gid, entry in resolved_groups.items():
        name, _fb = extract_name(entry, gid)
        groups.append({"id": gid, "name": name})
    categories = []
    for _rel, entry in by_type.get("construction_category", []):
        cid = entry.get("id")
        if not isinstance(cid, str) or not cid:
            continue
        name, _fb = extract_name(entry, cid)
        categories.append({"id": cid, "name": name})
    return out, groups, categories


def build_zone_types(by_type):
    """The zone-type table (Classic-menus slice 7):
    `LOOT_ZONE` entries (data/json/loot_zones.json +
    zones.json), sorted by id (the picker sorts by display
    name at UI time, clzones.cpp query_type). Carries
    name/description, display_field (the field type CDDA
    overlays on the map), can_be_personal and hidden
    (zone_type::load, clzones.cpp)."""
    resolved, _report = resolve_entries(by_type.get("LOOT_ZONE", []))
    out = []
    for zid in sorted(resolved):
        entry = resolved[zid]
        name, _fb = extract_name(entry, zid)
        row = {"id": zid, "name": name}
        desc = extract_description(entry)
        if desc:
            row["description"] = desc
        field = entry.get("display_field")
        if isinstance(field, str) and field:
            row["display_field"] = field
        if entry.get("can_be_personal") is True:
            row["can_be_personal"] = True
        if entry.get("hidden") is True:
            row["hidden"] = True
        out.append(row)
    return out


def _flatten_item_entries(entries, groups, stats, depth=0):
    """Profession starting-item entries -> flat gear rows
    [{item, count, auto_wield?, no_auto_equip?}] (slice 10).
    CDDA loads these as item_groups (profession.cpp
    load_item_group over both/male/female): a `collection`
    group yields every entry, a `distribution` group yields
    one weighted pick. The sim's bounded deterministic form:
    collections flatten recursively; a distribution yields
    its FIRST entry (declared -- no item-group rolls in the
    sim, the slice-7 construction precedent). `count` wins,
    else `charges` (ammo/magazines), else 1; container-item /
    contents-item / ammo-item ride as their own gear rows;
    custom-flags auto_wield / no_auto_equip are carried
    (newcharacter.cpp add_profession_items). Unresolvable
    groups/entries are counted in stats, never guessed."""
    out = []
    if depth > 8 or not isinstance(entries, list):
        if entries:
            stats["profession_items_unparsed"] += 1
        return out
    for entry in entries:
        if not isinstance(entry, dict):
            stats["profession_items_unparsed"] += 1
            continue
        flags = as_str_list(entry.get("custom-flags"))
        if isinstance(entry.get("group"), str):
            group = groups.get(entry["group"])
            if group is None:
                stats["profession_item_groups_missing"] += 1
                continue
            sub = group.get("entries") or []
            if group.get("subtype") == "distribution":
                sub = sub[:1]
                stats["profession_item_distributions_first"] += 1
            rows = _flatten_item_entries(sub, groups, stats, depth + 1)
            for row in rows:
                for flag in ("auto_wield", "no_auto_equip"):
                    if flag in flags:
                        row[flag] = True
            out.extend(rows)
            continue
        # Inline sub-groups (item_group entry shape):
        # collection yields every entry, distribution its
        # first (declared, as for named groups above).
        inline = None
        if isinstance(entry.get("collection"), list):
            inline = entry["collection"]
        elif isinstance(entry.get("distribution"), list):
            inline = entry["distribution"][:1]
            stats["profession_item_distributions_first"] += 1
        if inline is not None:
            rows = _flatten_item_entries(inline, groups, stats,
                                         depth + 1)
            for row in rows:
                for flag in ("auto_wield", "no_auto_equip"):
                    if flag in flags:
                        row[flag] = True
            out.extend(rows)
            continue
        item = entry.get("item")
        if not isinstance(item, str) or not item:
            stats["profession_items_unparsed"] += 1
            continue
        count = _int_or_none(entry.get("count"))
        if count is None and isinstance(entry.get("count"), list) \
                and entry["count"]:
            # [min, max] roll: bounded form takes the min.
            count = _int_or_none(entry["count"][0])
        if count is None:
            count = _int_or_none(entry.get("charges"))
        row = {"item": item, "count": max(1, count or 1)}
        for flag in ("auto_wield", "no_auto_equip"):
            if flag in flags:
                row[flag] = True
        out.append(row)
        for field in ("container-item", "contents-item",
                      "ammo-item", "entry-wrapper"):
            extra = entry.get(field)
            if isinstance(extra, str) and extra:
                out.append({"item": extra, "count": 1})
            elif isinstance(extra, list):
                for sub_item in extra:
                    if isinstance(sub_item, str) and sub_item:
                        out.append({"item": sub_item, "count": 1})
        contents_group = entry.get("contents-group")
        if isinstance(contents_group, str) and contents_group:
            out.extend(_flatten_item_entries(
                [{"group": contents_group}], groups, stats,
                depth + 1))
    return out


def build_professions(by_type, stats):
    """The profession table (Classic-menus slice 10):
    resolved `profession` entries (data/json/professions.json
    + hobbies.json; subtype "hobby" = BACKGROUND tab,
    profession.cpp is_hobby), sorted by id. Carries what
    chargen reads (newcharacter.cpp set_profession /
    set_hobbies, profession.cpp load): name (male/female
    forms when the JSON carries them), description, points
    (point_cost), skills [[id, level]], traits (locked
    traits), proficiencies, flags, requirement (meta
    progression gate id), and starting items flattened per
    outfit set (both/male/female) by _flatten_item_entries.
    Missions/vehicle/pets/addictions/recipes are not
    imported (declared sim-side gaps)."""
    groups = {}
    for _rel, entry in by_type.get("item_group", []):
        gid = entry.get("id")
        if isinstance(gid, str) and gid:
            groups[gid] = entry
    resolved, _report = resolve_entries(by_type.get("profession", []))
    out = []
    for pid in sorted(resolved):
        entry = resolved[pid]
        name, _fb = extract_name(entry, pid)
        row = {"id": pid, "name": name}
        raw_name = entry.get("name")
        if isinstance(raw_name, dict):
            for field, key in (("name_male", "name_male"),
                               ("name_female", "name_female")):
                val = raw_name.get(field)
                if isinstance(val, str) and val:
                    row[key] = val
        desc = extract_description(entry)
        if desc:
            row["description"] = desc
        points = _int_or_none(entry.get("points"))
        if points is not None:
            row["points"] = points
        if entry.get("subtype") == "hobby":
            row["hobby"] = True
        skills = []
        for sk in entry.get("skills") or []:
            if isinstance(sk, dict) and isinstance(sk.get("name"), str):
                level = _int_or_none(sk.get("level"))
                if level is not None:
                    skills.append([sk["name"], level])
        if skills:
            row["skills"] = skills
        for field in ("traits", "proficiencies", "flags"):
            vals = as_str_list(entry.get(field))
            if vals:
                row[field] = vals
        req = entry.get("requirement")
        if isinstance(req, str) and req:
            row["requirement"] = req
        items = entry.get("items")
        if isinstance(items, dict):
            for outfit in ("both", "male", "female"):
                sub = items.get(outfit)
                entries = sub.get("entries") if isinstance(sub, dict) else None
                rows = _flatten_item_entries(entries, groups, stats)
                if rows:
                    row[f"items_{outfit}"] = rows
        out.append(row)
    return out


def build_skills(by_type):
    """The skill table (slice 10): resolved `skill` entries
    (data/json/skills.json), in sort_rank order (the chargen
    SKILLS tab order, skill.cpp display sort). Carries name,
    description, display_category, sort_rank."""
    resolved, _report = resolve_entries(by_type.get("skill", []))
    out = []
    for sid, entry in resolved.items():
        name, _fb = extract_name(entry, sid)
        row = {"id": sid, "name": name}
        desc = extract_description(entry)
        if desc:
            row["description"] = desc
        cat = entry.get("display_category")
        if isinstance(cat, str) and cat:
            row["display_category"] = cat
        rank = _int_or_none(entry.get("sort_rank"))
        if rank is not None:
            row["sort_rank"] = rank
        out.append(row)
    out.sort(key=lambda r: (r.get("sort_rank", 0), r["id"]))
    return out


def build_scenarios(by_type):
    """The scenario table (slice 10): resolved `scenario`
    entries (data/json/scenarios.json), sorted by id.
    Carries what chargen reads (newcharacter.cpp
    set_scenario, scenario.cpp load): name, description,
    points, start_name, allowed_locs, professions (the
    permitted-profession restriction when present),
    add_professions, flags, forced_traits, traits,
    forbidden_traits, requirement, and the start_of_*
    calendar objects verbatim ({hour, day, season, year}).
    Missions/eoc/map_extra/surround_groups/vehicle are not
    imported (declared sim-side gaps)."""
    resolved, _report = resolve_entries(by_type.get("scenario", []))
    out = []
    for sid in sorted(resolved):
        entry = resolved[sid]
        name, _fb = extract_name(entry, sid)
        row = {"id": sid, "name": name}
        desc = extract_description(entry)
        if desc:
            row["description"] = desc
        points = _int_or_none(entry.get("points"))
        if points is not None:
            row["points"] = points
        start_name = entry.get("start_name")
        if isinstance(start_name, str) and start_name:
            row["start_name"] = start_name
        for field in ("allowed_locs", "professions",
                      "add_professions", "flags", "forced_traits",
                      "traits", "forbidden_traits"):
            vals = as_str_list(entry.get(field))
            if vals:
                row[field] = vals
        req = entry.get("requirement")
        if isinstance(req, str) and req:
            row["requirement"] = req
        for field in ("start_of_cataclysm", "start_of_game"):
            val = entry.get(field)
            if isinstance(val, dict) and val:
                row[field] = {
                    k: val[k] for k in ("hour", "day", "season", "year")
                    if k in val
                }
        out.append(row)
    return out


def build_start_locations(by_type):
    """The start-location table (slice 10): resolved
    `start_location` entries, sorted by id -- the CHOOSE_LOCATION
    (/) list names for a scenario's allowed_locs."""
    resolved, _report = resolve_entries(
        by_type.get("start_location", []))
    out = []
    for lid in sorted(resolved):
        entry = resolved[lid]
        name, _fb = extract_name(entry, lid)
        out.append({"id": lid, "name": name})
    return out



# --------------------------------------------------------------------------
# Vehicle-editing slice 0 (plan 2026-12-14 §2.5): the vpart block
# --------------------------------------------------------------------------

def _range_pair(value):
    """A breaks_into count/charges/damage value -> (min, max):
    a bare int is a fixed amount, a [min, max] list a range.
    Anything else -> (None, None)."""
    if isinstance(value, int) and not isinstance(value, bool):
        return value, value
    if isinstance(value, list) and value and all(
            isinstance(x, int) and not isinstance(x, bool)
            for x in value):
        return value[0], value[-1]
    return None, None


def _breaks_into(value, stats):
    """`breaks_into` -> a list of yield entries. The list form
    carries {item, count|charges [min, max] or int, prob,
    container-item, damage}; a {group} entry names an item
    group; the bare-string form is a group id too (the
    ig_vp_* salvage groups). Ranges are split into _min/_max
    fields (the armor encumbrance precedent); only present
    fields are emitted. Unrecognised entries are counted in
    stats, never guessed at."""
    if isinstance(value, str) and value:
        return [{"group": value}]
    out = []
    if isinstance(value, list):
        for entry in value:
            if not isinstance(entry, dict):
                stats["vpart_breaks_into_unparsed"] += 1
                continue
            row = {}
            for field, key in (("item", "item"), ("group", "group"),
                               ("container-item", "container_item")):
                val = entry.get(field)
                if isinstance(val, str) and val:
                    row[key] = val
            for field in ("count", "charges", "damage"):
                lo, hi = _range_pair(entry.get(field))
                if lo is not None:
                    row[f"{field}_min"] = lo
                    row[f"{field}_max"] = hi
            prob = _int_or_none(entry.get("prob"))
            if prob is not None:
                row["prob"] = prob
            if row:
                out.append(row)
            else:
                stats["vpart_breaks_into_unparsed"] += 1
    return out


def _using_pairs(value):
    """A requirement verb's `using`: [[requirement id,
    multiplier], ...] in most of the corpus, a bare string id
    in 13 places. -> [[id, multiplier], ...]."""
    if isinstance(value, str) and value:
        return [[value, 1]]
    pairs = _pairs(value)
    if pairs:
        return pairs
    return [[v, 1] for v in as_str_list(value)]


def _vpart_requirement(verb_entry, expanded_reqs, raw_reqs, stats):
    """One install/removal/repair requirement -> the recipe
    requirement shape (build_recipes): skills pairs,
    time_seconds, and components/tools alternative groups +
    quality pairs with literal LIST refs spliced and `using`
    requirement bundles folded in (counts scaled by the
    multiplier, quality levels not scaled, a duplicated
    quality keeps the higher level) — the same merge the game
    does, so the crafting requirement evaluator consumes both
    without a second format. Only present fields are emitted."""
    if not isinstance(verb_entry, dict):
        return None
    out = {}
    skills = _pairs(verb_entry.get("skills"))
    if skills:
        out["skills"] = skills
    time_s = parse_duration_s(verb_entry.get("time"), stats)
    if time_s is not None:
        out["time_seconds"] = time_s

    def plain(groups, field):
        if any(alt[2] for g in groups for alt in g):
            return _expand_list_refs(groups, raw_reqs, field, stats)
        return [[[a[0], a[1]] for a in g] for g in groups]

    components = plain(_nested_pairs_marked(verb_entry.get("components")),
                       "components")
    tools = plain(_nested_pairs_marked(verb_entry.get("tools")), "tools")
    qualities = _quality_pairs(verb_entry.get("qualities"))
    for req_id, mult in _using_pairs(verb_entry.get("using")):
        req = expanded_reqs.get(req_id)
        if req is None:
            stats["vpart_using_unresolved"] += 1
            continue
        for group in req["components"]:
            components.append([[i, c * mult] for i, c in group])
        for group in req["tools"]:
            tools.append([[i, c * mult] for i, c in group])
        for qid, lvl in req["qualities"]:
            for have_q in qualities:
                if have_q[0] == qid:
                    have_q[1] = max(have_q[1], lvl)
                    break
            else:
                qualities.append([qid, lvl])
    if components:
        out["components"] = components
    if tools:
        out["tools"] = tools
    if qualities:
        out["qualities"] = qualities
    return out


def extract_vpart_info(entry, expanded_reqs, raw_reqs, stats):
    """The vehicle-editing slice-0 block from a RESOLVED
    vehicle_part entry (copy-from already applied, exactly as
    for name/flags; synthesized turrets are deep copies of
    turret_generic with the gun as `item`, so they inherit the
    generic's block the way the game synthesizes them).
    Sim-internal, like the P1 item summary — none of it is a
    wire field. Only present fields are emitted, except
    `abstract`: abstract entries are copy-from parents and are
    never emitted as defs, so every emitted part carries
    abstract=false explicitly."""
    info = {"abstract": False}
    item = entry.get("item")
    if isinstance(item, str) and item:
        info["item"] = item
    durability = _int_or_none(entry.get("durability"))
    if durability is not None:
        info["durability"] = durability
    location = entry.get("location")
    if isinstance(location, str) and location:
        info["location"] = location
    elif location is not None:
        stats["vpart_location_empty"] += 1
    categories = as_str_list(entry.get("categories"))
    if categories:
        info["categories"] = categories
    fuel_type = entry.get("fuel_type")
    if isinstance(fuel_type, str) and fuel_type:
        info["fuel_type"] = fuel_type
    fuel_options = as_str_list(entry.get("fuel_options"))
    if fuel_options:
        info["fuel_options"] = fuel_options
    # `size` is the part's cargo capacity, a volume ("25 L");
    # the one bare-int form (app_microwave, 20) parses as
    # millilitres, the game's units convention for a bare
    # number — faithful to the data, however odd.
    size_ml = parse_volume_ml(entry.get("size"), stats)
    if size_ml is not None:
        info["size_ml"] = size_ml
    breaks = _breaks_into(entry.get("breaks_into"), stats)
    if breaks:
        info["breaks_into"] = breaks
    # Shape slice (Joey 2026-12-15 "simulate it"): cosmetic
    # variants, mirroring veh_type.cpp load + finalize.
    # Load: `variants` array (id/label/symbols/
    # symbols_broken; id+label optional, default ""), first
    # loaded id becomes variant_default. Finalize:
    # `variants_bases` cross-multiplies the loaded set
    # (id = base or base_<id>, label = base label or
    # "<base> <label>"); an empty set gains the synthetic
    # Default '?' variant; a default no longer in the map
    # falls back to the map's first key (std::map order =
    # sorted by id). Emitted sorted by id, map order.
    raw_variants = entry.get("variants")
    loaded = []
    if isinstance(raw_variants, list):
        for var in raw_variants:
            if not isinstance(var, dict):
                stats["vpart_variant_unparsed"] += 1
                continue
            loaded.append({
                "id": var.get("id") if isinstance(var.get("id"), str) else "",
                "label": var.get("label") if isinstance(var.get("label"), str) else "",
                "symbols": var.get("symbols") if isinstance(var.get("symbols"), str) else "?",
                "symbols_broken": var.get("symbols_broken") if isinstance(var.get("symbols_broken"), str) else "?",
            })
    variant_default = loaded[0]["id"] if loaded else ""
    by_id = {v["id"]: v for v in loaded}
    bases = entry.get("variants_bases")
    if isinstance(bases, list):
        generated = []
        for base in bases:
            if not isinstance(base, dict):
                stats["vpart_variant_base_unparsed"] += 1
                continue
            base_id = base.get("id") if isinstance(base.get("id"), str) else ""
            base_label = base.get("label") if isinstance(base.get("label"), str) else ""
            for var in loaded:
                copy = dict(var)
                copy["id"] = base_id if not var["id"] else base_id + "_" + var["id"]
                copy["label"] = base_label if not var["label"] else base_label + " " + var["label"]
                generated.append(copy)
        for var in generated:
            by_id[var["id"]] = var
    if not by_id:
        by_id[""] = {"id": "", "label": "Default",
                     "symbols": "?", "symbols_broken": "?"}
        variant_default = ""
        stats["vpart_variant_synthetic_default"] += 1
    if variant_default not in by_id:
        variant_default = sorted(by_id)[0]
    info["variants"] = [by_id[k] for k in sorted(by_id)]
    info["variant_default"] = variant_default
    if len(by_id) > 1:
        stats["vpart_multi_variant"] += 1
    requirements = entry.get("requirements")
    if isinstance(requirements, dict):
        verbs = {}
        for verb in ("install", "removal", "repair"):
            parsed = _vpart_requirement(requirements.get(verb),
                                        expanded_reqs, raw_reqs, stats)
            if parsed is not None:
                verbs[verb] = parsed
        if verbs:
            info["requirements"] = verbs
    return info


def _read_tagged_text(path):
    """A CDDA plain-text data file (MOTD / title / credits):
    comment lines (leading '#') stripped, as the game's
    load_file does; colour tags kept verbatim for the sim's
    renderer to interpret. Missing file -> None."""
    if not path.is_file():
        return None
    lines = path.read_text(encoding="utf-8").splitlines()
    body = [ln for ln in lines if not ln.lstrip().startswith("#")]
    text = "\n".join(body).strip()
    return text or None


def build_meta(data_dir):
    """MOTD text + tip-of-the-day strings. These live OUTSIDE
    data/json (data/motd/en.motd, data/core/tips.json), so
    they are read relative to the data dir's parent; missing
    files yield empty meta, never an error. MOTD comment
    lines (leading '#') are stripped, as the game does.
    Lane P6 adds the main menu's other two text assets on
    the same path: the ASCII title art (data/title/en.title,
    kept as a line list — the renderer centres it as a
    block) and the credits text (data/credits/en.credits)."""
    meta = {"motd": None, "tips": [], "title": [], "credits": None}
    data_root = Path(data_dir).parent
    motd_path = data_root / "motd" / "en.motd"
    if motd_path.is_file():
        lines = motd_path.read_text(encoding="utf-8").splitlines()
        body = [ln for ln in lines if not ln.lstrip().startswith("#")]
        text = "\n".join(body).strip()
        if text:
            meta["motd"] = text
    title_text = _read_tagged_text(data_root / "title" / "en.title")
    if title_text:
        meta["title"] = title_text.split("\n")
    meta["credits"] = _read_tagged_text(
        data_root / "credits" / "en.credits")
    tips_path = data_root / "core" / "tips.json"
    if tips_path.is_file():
        try:
            entries = json.loads(
                tips_path.read_text(encoding="utf-8"))
        except Exception:  # noqa: BLE001 - meta is best-effort
            entries = []
        if isinstance(entries, list):
            for entry in entries:
                if isinstance(entry, dict) \
                        and entry.get("category") == "tip":
                    text = entry.get("text")
                    if isinstance(text, list):
                        meta["tips"].extend(
                            t for t in text if isinstance(t, str))
                    elif isinstance(text, str):
                        meta["tips"].append(text)
    return meta


# --------------------------------------------------------------------------
# Turret synthesis (veh_type.cpp:568-632, see module docstring)
# --------------------------------------------------------------------------

# mountable_gun_filter's bad flags (veh_type.cpp:476-483).
_TURRET_BAD_FLAGS = {"BIONIC_WEAPON", "NO_TURRET", "NO_UNWIELD",
                     "PSEUDO", "RELOAD_AND_SHOOT", "STR_DRAW"}

# get_looks_like's return values (veh_type.cpp:536-562): item /
# tileset ids by design, never VehiclePart defs.
TURRET_LOOKS_LIKE = {"mounted_hk_g80", "laser_rifle", "watercannon",
                     "tow_launcher", "m249"}


def _energy_drain_positive(entry):
    """gun energy_drain > 0 (veh_type.cpp:551-554). JSON form
    is a unit string ("5 kJ"); a bare number is kJ in the
    game's units convention."""
    val = entry.get("energy_drain")
    if isinstance(val, (int, float)) and not isinstance(val, bool):
        return val > 0
    if isinstance(val, str):
        m = re.match(r"\s*(\d+(?:\.\d+)?)\s*(kJ|J|mJ)?\s*$", val)
        if m:
            return float(m.group(1)) > 0
    return False


def _pockets(entry):
    raw = entry.get("pocket_data")
    if isinstance(raw, dict):
        raw = [raw]
    return [p for p in raw if isinstance(p, dict)] \
        if isinstance(raw, list) else []


def _ammo_restriction_types(pocket):
    raw = pocket.get("ammo_restriction")
    if isinstance(raw, dict):
        return [k for k in raw if isinstance(k, str)]
    return as_str_list(raw)


def synthesize_turrets(by_type, items, vparts):
    """Reproduce vehicles::parts::finalize's turret synthesis
    (0.I-1 src/veh_type.cpp:568-640) over resolved entries:
    mutates `vparts` (resolved vehicle_part entries) in place,
    adding one `turret_<gun>` entry per mountable gun and
    hiding turret_generic. Returns a stats dict for the build
    report. `items` is the resolved ITEM table; ammunition
    types come from by_type. Values are the game's own —
    nothing is invented beyond what the fork synthesizes."""
    generic = vparts.get("turret_generic")
    if generic is None:
        return {"synthesized": 0, "error": "turret_generic missing"}
    ammo_default = {}
    for _rel, entry in by_type.get("ammunition_type", []):
        aid, default = entry.get("id"), entry.get("default")
        if isinstance(aid, str) and isinstance(default, str):
            ammo_default[aid] = default

    def default_ammo_item(ammo_type):
        return items.get(ammo_default.get(ammo_type, ""), {})

    def ammo_is_liquid(ammo_type):
        # ammotype::default_ammotype()->phase == LIQUID; the
        # phase lives on the default ammo item (copy-from
        # resolved, e.g. water -> water_clean).
        return default_ammo_item(ammo_type).get("phase") == "liquid"

    def gun_uses_liquid_ammo(gun):
        # veh_type.cpp:494-519.
        if any(ammo_is_liquid(at) for at in as_str_list(gun.get("ammo"))):
            return True
        for pkt in _pockets(gun):
            if pkt.get("pocket_type") == "MAGAZINE" and any(
                    ammo_is_liquid(at)
                    for at in _ammo_restriction_types(pkt)):
                return True
            for mag_id in as_str_list(pkt.get("item_restriction")):
                for mag_pkt in _pockets(items.get(mag_id, {})):
                    if any(ammo_is_liquid(at) for at in
                           _ammo_restriction_types(mag_pkt)):
                        return True
        return False

    def gun_battery_mags_drain(gun):
        # veh_type.cpp:521-534: battery ammo in a restricted
        # magazine's pocket drains ammo_to_fire charges.
        charges = 0
        for pkt in _pockets(gun):
            for mag_id in as_str_list(pkt.get("item_restriction")):
                for mag_pkt in _pockets(items.get(mag_id, {})):
                    if "battery" in _ammo_restriction_types(mag_pkt):
                        charges = max(charges,
                                      _int_or_none(gun.get("ammo_to_fire"))
                                      or 1)
        return charges

    def has_light_ammo(gun):
        # get_looks_like's has_light_ammo (veh_type.cpp:538-549):
        # default ammo weight in (3 g, 15 g) — railgun slugs.
        stats = Counter()
        for at in as_str_list(gun.get("ammo")):
            weight = parse_mass_g(default_ammo_item(at).get("weight"),
                                  stats)
            if weight is not None and 3 < weight < 15:
                return True
        return False

    stats = Counter()
    for gun_id in sorted(items):
        gun = items[gun_id]
        subtypes = set(as_str_list(gun.get("subtypes")))
        # mountable_gun_filter (veh_type.cpp:473-491): a gun,
        # not a gunmod, none of the bad flags.
        if "GUN" not in subtypes or "GUNMOD" in subtypes:
            continue
        if set(as_str_list(gun.get("flags"))) & _TURRET_BAD_FLAGS:
            continue
        part_id = f"turret_{gun_id}"
        if part_id in vparts:
            stats["already_defined"] += 1
            continue
        # Copy from generic (veh_type.cpp:569), then the gun's
        # identity (:572-575) and display name (:986-996:
        # "mounted " + base item name, TURRET prefix).
        entry = copy.deepcopy(generic)
        entry["id"] = part_id
        entry["item"] = gun_id
        gun_name, _ = extract_name(gun, gun_id)
        entry["name"] = {"str": f"mounted {gun_name}"}
        if gun.get("description") is not None:
            entry["description"] = copy.deepcopy(gun["description"])
        else:
            entry.pop("description", None)
        if gun.get("color") is not None:
            entry["color"] = copy.deepcopy(gun["color"])
        else:
            entry.pop("color", None)
        flags = as_str_list(entry.get("flags"))
        # Liquid plumbing / battery plumbing flags
        # (veh_type.cpp:588-601). The migrated/blacklisted
        # NO_INSTALL_HIDDEN branch (:582-586) is not reproduced
        # — see the module docstring deviation.
        if gun_uses_liquid_ammo(gun):
            flags.append("USE_TANKS")
            stats["use_tanks"] += 1
        if gun_battery_mags_drain(gun):
            flags.append("USE_BATTERIES")
            stats["use_batteries"] += 1
        entry["flags"] = flags
        # get_looks_like (veh_type.cpp:536-562), in its order.
        if _energy_drain_positive(gun) and has_light_ammo(gun):
            looks_like = "mounted_hk_g80"
        elif "USE_BATTERIES" in flags or _energy_drain_positive(gun):
            looks_like = "laser_rifle"
        elif "USE_TANKS" in flags:
            looks_like = "watercannon"
        elif gun.get("skill") == "launcher":
            looks_like = "tow_launcher"
        else:
            looks_like = "m249"
        entry["looks_like"] = looks_like
        stats[f"looks_like_{looks_like}"] += 1
        vparts[part_id] = entry
        stats["synthesized"] += 1
    # Hide the generic prototype (veh_type.cpp:638-639).
    generic_flags = as_str_list(generic.get("flags"))
    if "NO_INSTALL_HIDDEN" not in generic_flags:
        generic["flags"] = generic_flags + ["NO_INSTALL_HIDDEN"]
    return dict(sorted(stats.items()))


def build_defs(data_dir, mapdata_h, connect_json, tile_config):
    by_type, meta = collect_entries(data_dir)
    flag_order = parse_ter_furn_flags(mapdata_h)
    flag_index = {name: i for i, name in enumerate(flag_order)}
    connect_names = parse_connect_groups(connect_json)
    connect_index = {name: i for i, name in enumerate(connect_names)}
    fg_bg_refs, fg_bg_stats = parse_fg_bg_refs(tile_config)
    fg_bg_per_kind = {name: {"defs": 0, "with_fg": 0, "with_bg": 0,
                             "no_tileset_entry": 0,
                             "entry_without_fg": 0,
                             "entry_without_bg": 0}
                      for name in KIND_NAME.values()}

    unknown_flags = Counter()
    unknown_groups = Counter()
    name_fallbacks = Counter()
    per_kind_reports = {}
    color_per_kind = {}
    color_names_used = Counter()
    p1_stats = Counter()
    # Vehicle-editing slice 0: vpart-block extraction stats and
    # the requirement-expansion tables its `using` refs fold
    # through (built once, lazily, on the VehiclePart kind).
    vpart_stats = Counter()
    vpart_reqs = None
    all_defs = []
    resolved_items = {}
    turret_stats = {}

    for jtype, (kind, kind_name) in sorted(TYPE_TO_KIND.items(),
                                           key=lambda kv: kv[1][0]):
        rows = by_type.get(jtype, [])
        resolved, report = resolve_entries(rows)
        per_kind_reports[jtype] = report
        if kind == 5:
            resolved_items = resolved
        if kind == 6:
            # Turret synthesis (veh_type.cpp:568-632): the
            # game generates turret_<gun> vparts at load;
            # they are part of the def table exactly as the
            # fork's adapter would export them.
            turret_stats = synthesize_turrets(by_type, resolved_items,
                                              resolved)
        # Semantic colour, stage 1: each resolved entry's own
        # colour (post copy-from, so an inherited colour is
        # already the entry's). The looks_like fill runs after
        # the def rows exist (stage 2, below).
        raw_color = {sid: extract_color(entry, kind)
                     for sid, entry in resolved.items()}
        defs = []
        for string_id in sorted(resolved):
            entry = resolved[string_id]
            name, fell_back = extract_name(entry, string_id)
            if fell_back:
                name_fallbacks[jtype] += 1
            # String flags: terrain/furniture carry them for the
            # ter/furn bitset below; VehiclePart (kind 6) carries
            # them too since S9/T13 — the driving rules read the
            # def's flag strings (BOARDABLE / CONTROLS, from the
            # vehicle-part JSON `flags` list) to decide boarding
            # and control. hot_flags stays ter/furn-only: it is
            # the ter_furn_flag bitset and vehicle parts have no
            # entry in that enum.
            flags = (as_str_list(entry.get("flags"))
                     if kind in TER_FURN_KINDS or kind == 6 else [])
            hot = 0
            if kind in TER_FURN_KINDS:
                for flag in flags:
                    idx = flag_index.get("TFLAG_" + flag)
                    if idx is None:
                        unknown_flags[flag] += 1
                    elif idx < 64:  # adapter truncates at bit 63
                        hot |= 1 << idx

            def group_indices(field):
                out = []
                for gname in as_str_list(entry.get(field)):
                    if gname in connect_index:
                        out.append(connect_index[gname])
                    else:
                        unknown_groups[gname] += 1
                return out

            bash = entry.get("bash")
            bash_result = None
            if kind in TER_FURN_KINDS and isinstance(bash, dict):
                key = "ter_set" if kind == 0 else "furn_set"
                val = bash.get(key)
                if isinstance(val, str) and val:
                    bash_result = val

            def opt_str(field):
                val = entry.get(field)
                return val if isinstance(val, str) and val else None

            # Movement cost, CDDA's real passability input
            # (map::move_cost_ter_furn, src/map.cpp): terrain carries
            # "move_cost" (ter_t::load, optional, member default 0 =
            # impassable); furniture carries "move_cost_mod"
            # (furn_t::load, mandatory there; a negative modifier
            # makes the tile impassable). Sim-internal: TileDef has
            # no movecost field on the wire, so this never leaves
            # the registry. Non-ter/furn kinds: None.
            move_cost = None
            if kind == 0:
                val = entry.get("move_cost")
                move_cost = val if isinstance(val, int) else 0
            elif kind == 1:
                val = entry.get("move_cost_mod")
                move_cost = val if isinstance(val, int) else 0

            # Monster combat stats (S5), sim-internal like
            # move_cost (TileDef has no such fields on the wire):
            # "hp" (mtype::load, hit points) and the melee dice
            # spec — "melee_dice" x d"melee_dice_sides" plus the
            # flat "melee_damage" amounts summed over damage
            # types. The sim deals the dice's expected value.
            # Non-monster kinds: hp None, dice 0.
            mon_hp = None
            melee_dice = 0
            melee_dice_sides = 0
            melee_bonus = 0
            if kind == 4:
                val = entry.get("hp")
                mon_hp = val if isinstance(val, int) else None
                val = entry.get("melee_dice")
                melee_dice = val if isinstance(val, int) else 0
                val = entry.get("melee_dice_sides")
                melee_dice_sides = val if isinstance(val, int) else 0
                dmg = entry.get("melee_damage")
                if isinstance(dmg, list):
                    melee_bonus = sum(
                        d.get("amount") for d in dmg
                        if isinstance(d, dict)
                        and isinstance(d.get("amount"), int))

            row = {
                "id": 0,  # assigned below
                "string_id": string_id,
                "name": name,
                "kind": kind,
                "flags": flags,
                "hot_flags": hot,
                "move_cost": move_cost,
                "hp": mon_hp,
                "melee_dice": melee_dice,
                "melee_dice_sides": melee_dice_sides,
                "melee_bonus": melee_bonus,
                "connect_groups": group_indices("connect_groups") if kind in TER_FURN_KINDS else [],
                "connects_to_groups": group_indices("connects_to") if kind in TER_FURN_KINDS else [],
                "rotate_to_groups": group_indices("rotates_to") if kind in TER_FURN_KINDS else [],
                "open_result": opt_str("open") if kind in TER_FURN_KINDS else None,
                "close_result": opt_str("close") if kind in TER_FURN_KINDS else None,
                "bash_result": bash_result,
                "looks_like": opt_str("looks_like"),
                "roof_result": opt_str("roof") if kind == 0 else None,
                # fg/bg join against the composed tileset config
                # (parse_fg_bg_refs): the def's primary composed
                # indices by string id — string ids are global in
                # the tileset, exactly as in the fork adapter's
                # FgBgRefs table. No entry (or a slot with no index
                # primary) keeps the -1 sentinel; indices are never
                # invented.
                "fg_ref": fg_bg_refs.get(string_id, (-1, -1))[0],
                "bg_ref": fg_bg_refs.get(string_id, (-1, -1))[1],
                # Semantic colour NAME (Lane J): filled by the
                # looks_like pass below; None = no colour of its
                # own and none inherited — never invented.
                "color": None,
            }
            # Parity P1 (map §4.2): the menu-data layer. Keys
            # are added ONLY when the resolved entry carries
            # the data, so defs without it keep the old shape.
            desc = extract_description(entry)
            if desc:
                row["description"] = desc
                p1_stats[f"description_kind{kind}"] += 1
            if kind == 5:
                info = extract_item_info(entry, p1_stats)
                if info:
                    row["item"] = info
                    p1_stats["items_with_info"] += 1
            if kind == 6:
                # Vehicle-editing slice 0 (plan 2026-12-14
                # §2.5): the editing data the display-only
                # vpart defs never carried. Turret synthesis
                # above already mutated `resolved`, so
                # synthesized turrets extract from their
                # turret_generic copy like any other part.
                if vpart_reqs is None:
                    vpart_reqs = build_requirements(by_type, vpart_stats)
                info = extract_vpart_info(entry, vpart_reqs[0],
                                          vpart_reqs[1], vpart_stats)
                row["vpart"] = info
                vpart_stats["vparts_with_block"] += 1
                for field in ("item", "durability", "location",
                              "categories", "fuel_type", "fuel_options",
                              "size_ml", "breaks_into", "requirements"):
                    # `in`, not truthiness: size_ml 0 (eight
                    # parts carry size "0 ml") is present data.
                    if field in info:
                        vpart_stats[f"vparts_with_{field}"] += 1
                for verb in ("install", "removal", "repair"):
                    if info.get("requirements", {}).get(verb) is not None:
                        vpart_stats[f"vparts_with_{verb}"] += 1
            # Live emitters (2026-12-26): def light emission.
            # Terrain/furniture carry a scalar light_emitted;
            # field types carry it per intensity level. Keys
            # only when present/nonzero (old shape preserved).
            # 0.I-1 ter/furn carry no light_color.
            if kind in TER_FURN_KINDS:
                le = entry.get("light_emitted")
                if isinstance(le, (int, float)) and le:
                    row["light_emitted"] = le
            if kind == 3:
                levels = entry.get("intensity_levels") or []
                les = [lv.get("light_emitted", 0) if isinstance(lv, dict) else 0
                       for lv in levels]
                if any(les):
                    row["light_emitted_levels"] = les
            if kind in TER_FURN_KINDS:
                coverage = _int_or_none(entry.get("coverage"))
                if coverage is not None:
                    row["coverage"] = coverage
                examine = extract_examine_action(entry)
                if examine:
                    row["examine_action"] = examine
                dec_yields = _yield_ids(entry.get("deconstruct"))
                if dec_yields:
                    row["deconstruct_items"] = dec_yields
                bash_yields = _yield_ids(bash)
                if bash_yields:
                    row["bash_items"] = bash_yields
            defs.append(row)
            cov = fg_bg_per_kind[kind_name]
            cov["defs"] += 1
            pair = fg_bg_refs.get(string_id)
            if pair is None:
                cov["no_tileset_entry"] += 1
            else:
                if pair[0] >= 0:
                    cov["with_fg"] += 1
                else:
                    cov["entry_without_fg"] += 1
                if pair[1] >= 0:
                    cov["with_bg"] += 1
                else:
                    cov["entry_without_bg"] += 1
        # Semantic colour, stage 2: a def whose own colour is
        # absent inherits through its looks_like chain, within
        # this kind (the S1a looks_like rule), cycle-safe. The
        # chain reads the RESOLVED entries' looks_like fields,
        # so a target reached mid-chain contributes its own
        # colour or passes the walk on to its own looks_like.
        color_stats = {"defs": len(defs), "direct": 0, "array_first": 0,
                       "via_looks_like": 0, "none": 0}
        for d in defs:
            name, form = raw_color[d["string_id"]]
            if name is not None:
                d["color"] = name
                color_stats["array_first" if form == "array"
                            else "direct"] += 1
                color_names_used[name] += 1
                continue
            seen = {d["string_id"]}
            cur = d["looks_like"]
            found = None
            while cur and cur not in seen:
                seen.add(cur)
                tname, _ = raw_color.get(cur, (None, None))
                if tname is not None:
                    found = tname
                    break
                target = resolved.get(cur)
                nxt = target.get("looks_like") if target else None
                cur = nxt if isinstance(nxt, str) and nxt else None
            if found is not None:
                d["color"] = found
                color_stats["via_looks_like"] += 1
                color_names_used[found] += 1
            else:
                color_stats["none"] += 1
        color_per_kind[kind_name] = color_stats

        # Per-kind ids: sorted string_ids, 1..N (0 = none). The real
        # adapter emits the game's own load-order int ids (and items
        # already use sorted order there — item_wire_id()); game int
        # ids are not reproducible from JSON alone. See README.
        for i, d in enumerate(defs, start=1):
            d["id"] = i
        all_defs.extend(defs)

    build_report = {
        "source_meta": meta,
        "ter_furn_flag_count": len(flag_order),
        "connect_group_count": len(connect_names),
        "unknown_flags": dict(sorted(unknown_flags.items())),
        "unknown_connect_groups": dict(sorted(unknown_groups.items())),
        "name_fallback_to_string_id": dict(name_fallbacks),
        "per_kind": per_kind_reports,
        "counts_per_kind": {
            KIND_NAME[k]: sum(1 for d in all_defs if d["kind"] == k)
            for k in sorted(KIND_NAME)},
        "fg_bg": {**fg_bg_stats, "per_kind": fg_bg_per_kind},
        "color": {"per_kind": color_per_kind,
                  "distinct_names_used": len(color_names_used),
                  "names_used": dict(sorted(color_names_used.items()))},
        "turret_synthesis": turret_stats,
    }
    # Parity P1 sections (map §4.2): item categories, the full
    # recipe corpus, and meta (MOTD/tips). Sim-side only, like
    # the per-def P1 fields — none of this reaches the wire.
    item_categories = build_item_categories(by_type)
    recipes = build_recipes(by_type, p1_stats)
    recipe_categories = build_recipe_categories(by_type)
    qualities = build_qualities(by_type)
    materials = build_materials(by_type)
    bionics = build_bionics(by_type)
    mutations = build_mutations(by_type)
    constructions, construction_groups, construction_categories = \
        build_constructions(by_type, p1_stats)
    zone_types = build_zone_types(by_type)
    professions = build_professions(by_type, p1_stats)
    skills = build_skills(by_type)
    scenarios = build_scenarios(by_type)
    start_locations = build_start_locations(by_type)
    meta = build_meta(data_dir)
    p1_stats["item_categories"] = len(item_categories)
    p1_stats["recipe_categories"] = len(recipe_categories)
    p1_stats["qualities"] = len(qualities)
    p1_stats["materials"] = len(materials)
    p1_stats["bionics"] = len(bionics)
    p1_stats["mutations"] = len(mutations)
    p1_stats["constructions"] = len(constructions)
    p1_stats["construction_groups"] = len(construction_groups)
    p1_stats["construction_categories"] = len(construction_categories)
    p1_stats["zone_types"] = len(zone_types)
    p1_stats["professions"] = len(professions)
    p1_stats["skills"] = len(skills)
    p1_stats["scenarios"] = len(scenarios)
    p1_stats["start_locations"] = len(start_locations)
    p1_stats["tips"] = len(meta["tips"])
    p1_stats["motd_chars"] = len(meta["motd"] or "")
    p1_stats["title_lines"] = len(meta["title"])
    p1_stats["credits_chars"] = len(meta["credits"] or "")
    build_report["parity_p1"] = dict(sorted(p1_stats.items()))
    # Vehicle-editing slice 0 census: how many of the emitted
    # VehiclePart defs carry each vpart-block field, plus the
    # extraction counters (unresolved `using`, unparsed
    # breaks_into, empty location) — visible, never silent.
    build_report["vehicle_editing_slice0"] = dict(
        sorted(vpart_stats.items()))
    table = {
        "protocol_version": 1,
        "source": "CDDA 0.I-1 (release tag 0.I-1, 7b2efa5c)",
        "connect_groups": connect_names,
        "defs": all_defs,
        "item_categories": item_categories,
        "recipes": recipes,
        "recipe_categories": recipe_categories,
        "qualities": qualities,
        "materials": materials,
        "bionics": bionics,
        "mutations": mutations,
        "constructions": constructions,
        "construction_groups": construction_groups,
        "construction_categories": construction_categories,
        "zone_types": zone_types,
        "professions": professions,
        "skills": skills,
        "scenarios": scenarios,
        "start_locations": start_locations,
        "meta": meta,
    }
    return table, build_report


# --------------------------------------------------------------------------
# Validation
# --------------------------------------------------------------------------

TRANSFORM_FIELDS = ("open_result", "close_result", "bash_result",
                    "roof_result", "looks_like")


def find_dangling(defs):
    """Every transform string that does not resolve within its
    expected kind. looks_like is checked within the same kind, per
    the S1a spec; open/close/bash/roof within terrain for terrain
    defs and within furniture for furniture defs (they are only
    emitted for those kinds). Each finding is classified by where
    the target *does* exist, to make human inspection fast."""
    ids_by_kind = defaultdict(set)
    all_ids = {}
    for d in defs:
        ids_by_kind[d["kind"]].add(d["string_id"])
        all_ids.setdefault(d["string_id"], []).append(d["kind"])
    findings = []
    for d in defs:
        for field in TRANSFORM_FIELDS:
            target = d.get(field)
            if not target:
                continue
            if target in ids_by_kind[d["kind"]]:
                continue
            # Synthesized turrets: get_looks_like
            # (veh_type.cpp:536-562) returns an item/tileset
            # id by design (m249, laser_rifle, ...), never a
            # VehiclePart def. That is the game's own
            # reference, classified here by construction
            # rather than allowlisted per gun.
            if (d["kind"] == 6 and field == "looks_like"
                    and d["string_id"].startswith("turret_")
                    and d["string_id"] not in ("turret_generic",
                                               "turret_mount")
                    and target in TURRET_LOOKS_LIKE):
                continue
            if target in all_ids:
                reason = ("target exists in another kind "
                          f"({[KIND_NAME[k] for k in all_ids[target]]}); "
                          "string ids are global in the game, per-kind "
                          "resolution is the sim's stricter rule")
            elif target in ("t_null", "f_null"):
                reason = ("target is the game's built-in null id "
                          "(mapdata.cpp set_ter_ids: ter_id \"t_null\" "
                          "is the null terrain sentinel, id 0 = none); "
                          "it has no JSON def by design")
            else:
                reason = ("target not present in any imported kind; "
                          "classified per-target with evidence in "
                          "generated/known_dangling.json (genuine "
                          "dangling references in the pinned upstream "
                          "data — legacy/removed ids, tileset-only "
                          "sprite names, migration-only ids)")
            findings.append({
                "kind": d["kind"], "kind_name": KIND_NAME[d["kind"]],
                "string_id": d["string_id"], "field": field,
                "target": target, "classification": reason,
            })
    return findings


def spot_checks(defs):
    by_id = {(d["kind"], d["string_id"]): d for d in defs}
    checks = []

    door = by_id.get((0, "t_door_c"), {})
    checks.append({
        "check": "t_door_c.open_result == t_door_o",
        "actual_open_result": door.get("open_result"),
        "pass": door.get("open_result") == "t_door_o"})
    checks.append({
        "check": "t_door_c.roof_result non-empty",
        "actual_roof_result": door.get("roof_result"),
        "pass": bool(door.get("roof_result"))})
    glass = {sid: d for (k, sid), d in by_id.items()
             if k == 0 and "door_glass_c" in sid}
    glass_hits = {sid: d["bash_result"] for sid, d in glass.items()
                  if d.get("bash_result") == "t_mdoor_frame"}
    checks.append({
        "check": "a laminated/ballistic glass door bashes to t_mdoor_frame",
        "glass_doors_found": sorted(glass),
        "bash_to_t_mdoor_frame": glass_hits,
        "pass": len(glass_hits) > 0})
    floor = by_id.get((0, "t_floor"), {})
    checks.append({
        "check": "t_floor.roof_result present",
        "actual_roof_result": floor.get("roof_result"),
        "pass": bool(floor.get("roof_result"))})
    # Movement-cost spot checks (CDDA passability ground truth,
    # src/map.cpp move_cost_ter_furn): solid things cost 0,
    # walkable ground costs > 0, f_bookcase's modifier is negative.
    mc_expect = {
        (0, "t_wall"): 0, (0, "t_tree"): 0, (0, "t_door_c"): 0,
        (0, "t_window"): 0, (0, "t_chainfence"): 0,
        (1, "f_bookcase"): -1,
    }
    for key, expected in sorted(mc_expect.items()):
        d = by_id.get(key, {})
        checks.append({
            "check": f"{key[1]}.move_cost == {expected}",
            "actual_move_cost": d.get("move_cost"),
            "pass": d.get("move_cost") == expected})
    for key in ((0, "t_floor"), (0, "t_grass"), (0, "t_door_o"),
                (1, "f_table")):
        d = by_id.get(key, {})
        checks.append({
            "check": f"{key[1]}.move_cost > 0",
            "actual_move_cost": d.get("move_cost"),
            "pass": isinstance(d.get("move_cost"), int)
            and d["move_cost"] > 0})
    # fg/bg spot checks, pinned to the 0.I-1 tree's bundled UltiCa
    # composed tile_config.json and cross-verified value-for-value
    # against the tileset crate's fg_refs tool (12,143 ids, 0 diffs,
    # 2026-11-24). t_door_c: fg+bg pair; mon_zombie: fg+bg pair;
    # t_floor: fg only; pie: its composed entry carries a bg but no
    # fg slot at all, so fg stays -1.
    fg_expect = {
        (0, "t_door_c"): (6076, 6077),
        (4, "mon_zombie"): (12548, 12377),
        (0, "t_floor"): (6317, -1),
        (5, "pie"): (-1, 1445),
    }
    for key, expected in sorted(fg_expect.items()):
        d = by_id.get(key, {})
        actual = (d.get("fg_ref"), d.get("bg_ref"))
        checks.append({
            "check": f"{key[1]}.(fg_ref, bg_ref) == {expected}",
            "actual_fg_bg": list(actual),
            "pass": actual == expected})
    # Semantic-colour spot checks (Lane J), hand-verified
    # against the 0.I-1 JSON: t_grass/t_wall/t_pavement are the
    # obvious ones; t_floor pins the game's OWN surprising
    # value ("cyan", terrain-floors-indoor.json) so the check
    # proves the extraction reads the data rather than anyone's
    # expectation of what a wood floor "should" be; fd_blood
    # pins the field level-0 rule; f_table/mon_zombie pin the
    # furniture/monster paths.
    color_expect = {
        (0, "t_grass"): "green",
        (0, "t_wall"): "light_gray",
        (0, "t_pavement"): "dark_gray",
        (0, "t_floor"): "cyan",
        (1, "f_table"): "red",
        (4, "mon_zombie"): "light_green",
        (3, "fd_blood"): "red",
    }
    for key, expected in sorted(color_expect.items()):
        d = by_id.get(key, {})
        checks.append({
            "check": f"{key[1]}.color == {expected!r}",
            "actual_color": d.get("color"),
            "pass": d.get("color") == expected})
    # Parity P1 spot checks, hand-verified against the 0.I-1
    # JSON (items/ammo.json rock "657 g"/"250 ml"; the hoodie's
    # armor portions; f_locker's coverage/yields and its LACK
    # of an examine action; f_sink_gravity's water_source).
    rock = by_id.get((5, "rock"), {}).get("item", {})
    checks.append({
        "check": "rock.item weight/volume/category == 657/250/spare_parts",
        "actual": {k: rock.get(k)
                   for k in ("weight_g", "volume_ml", "category")},
        "pass": rock.get("weight_g") == 657
        and rock.get("volume_ml") == 250
        and rock.get("category") == "spare_parts"})
    book = by_id.get((5, "101_carpentry"), {}).get("item", {})
    book_sub = book.get("book", {})
    checks.append({
        "check": "101_carpentry.item.book == fabrication/2/960s, price 1800",
        "actual": {"book": book_sub, "price_cents": book.get("price_cents")},
        "pass": book_sub.get("skill") == "fabrication"
        and book_sub.get("max_level") == 2
        and book_sub.get("time_seconds") == 960
        and book.get("price_cents") == 1800})
    hoodie = by_id.get((5, "hoodie"), {}).get("item", {})
    portions = hoodie.get("armor", [])
    checks.append({
        "check": "hoodie.item.armor[0] == torso/95/enc 6-12",
        "actual": portions[0] if portions else None,
        "pass": bool(portions)
        and portions[0].get("covers") == ["torso"]
        and portions[0].get("coverage") == 95
        and portions[0].get("encumbrance_min") == 6
        and portions[0].get("encumbrance_max") == 12})
    locker = by_id.get((1, "f_locker"), {})
    checks.append({
        "check": "f_locker coverage 90, deconstruct has sheet_metal, "
                 "no examine_action",
        "actual": {"coverage": locker.get("coverage"),
                   "deconstruct_items": locker.get("deconstruct_items"),
                   "examine_action": locker.get("examine_action")},
        "pass": locker.get("coverage") == 90
        and "sheet_metal" in locker.get("deconstruct_items", [])
        and "scrap" in locker.get("bash_items", [])
        and not locker.get("examine_action")})
    sink = by_id.get((1, "f_sink_gravity"), {})
    checks.append({
        "check": "f_sink_gravity.examine_action == water_source",
        "actual": sink.get("examine_action"),
        "pass": sink.get("examine_action") == "water_source"})
    floor_d = by_id.get((0, "t_floor"), {})
    checks.append({
        "check": "t_floor.description is the wooden-tiles prose",
        "actual": (floor_d.get("description") or "")[:40],
        "pass": (floor_d.get("description") or "").startswith(
            "Interlocking wooden tiles")})
    zombie = by_id.get((4, "mon_zombie"), {})
    checks.append({
        "check": "mon_zombie.description present",
        "actual": (zombie.get("description") or "")[:40],
        "pass": (zombie.get("description") or "").startswith(
            "A human body, swaying")})
    # Turret synthesis spot checks (veh_type.cpp:568-632):
    # the prototype turrets exist with the game's name /
    # looks_like / flags, and the generic is hidden.
    for sid, want_name, want_looks in (
            ("turret_m249", "mounted M249 machine gun", "m249"),
            ("turret_watercannon", "mounted water cannon", "watercannon"),
            ("turret_atgm_launcher", None, "tow_launcher"),
            ("turret_hk_g80", None, "mounted_hk_g80")):
        d = by_id.get((6, sid), {})
        checks.append({
            "check": f"{sid} synthesized (name/looks_like/TURRET)",
            "actual": [d.get("name"), d.get("looks_like"), d.get("flags")],
            "pass": bool(d)
            and (want_name is None or d.get("name") == want_name)
            and d.get("looks_like") == want_looks
            and "TURRET" in (d.get("flags") or [])})
    wc = by_id.get((6, "turret_watercannon"), {})
    checks.append({
        "check": "turret_watercannon USE_TANKS (liquid ammo)",
        "actual": wc.get("flags"),
        "pass": "USE_TANKS" in (wc.get("flags") or [])})
    generic = by_id.get((6, "turret_generic"), {})
    checks.append({
        "check": "turret_generic NO_INSTALL_HIDDEN after synthesis",
        "actual": generic.get("flags"),
        "pass": "NO_INSTALL_HIDDEN" in (generic.get("flags") or [])})
    # Vehicle-editing slice 0 spot checks, hand-verified
    # against the 0.I-1 vehicleparts JSON: wheel (item wheel,
    # durability 200, location under, install mechanics 0 /
    # "15 m" / vehicle_fasten expanded to lug_wrench tools),
    # frame (install mechanics 1 / "60 m"), engine_v8 (item
    # v8_combustion, durability 400, install mechanics 3), and
    # a synthesized turret inheriting turret_generic's block.
    wheel_vp = by_id.get((6, "wheel"), {}).get("vpart", {})
    wheel_inst = wheel_vp.get("requirements", {}).get("install", {})
    checks.append({
        "check": "wheel.vpart == wheel/200/under, install "
                 "mechanics 0/900s, lug_wrench tool",
        "actual": {k: wheel_vp.get(k) for k in
                   ("item", "durability", "location")},
        "pass": wheel_vp.get("item") == "wheel"
        and wheel_vp.get("durability") == 200
        and wheel_vp.get("location") == "under"
        and wheel_inst.get("skills") == [["mechanics", 0]]
        and wheel_inst.get("time_seconds") == 900
        and any(alt[0] == "lug_wrench"
                for group in wheel_inst.get("tools", [])
                for alt in group)})
    frame_inst = by_id.get((6, "frame"), {}).get("vpart", {}) \
        .get("requirements", {}).get("install", {})
    checks.append({
        "check": "frame.vpart install == mechanics 1/3600s",
        "actual": frame_inst,
        "pass": frame_inst.get("skills") == [["mechanics", 1]]
        and frame_inst.get("time_seconds") == 3600})
    engine_vp = by_id.get((6, "engine_v8"), {}).get("vpart", {})
    engine_inst = engine_vp.get("requirements", {}).get("install", {})
    checks.append({
        "check": "engine_v8.vpart == v8_combustion/400, "
                 "install mechanics 3",
        "actual": {k: engine_vp.get(k) for k in
                   ("item", "durability", "fuel_type")},
        "pass": engine_vp.get("item") == "v8_combustion"
        and engine_vp.get("durability") == 400
        and engine_inst.get("skills") == [["mechanics", 3]]})
    turret_vp = by_id.get((6, "turret_m249"), {}).get("vpart", {})
    checks.append({
        "check": "turret_m249.vpart inherits turret_generic "
                 "(item m249, durability 400, install 100s)",
        "actual": {k: turret_vp.get(k) for k in
                   ("item", "durability", "location")},
        "pass": turret_vp.get("item") == "m249"
        and turret_vp.get("durability") == 400
        and turret_vp.get("location") == "on_roof"
        and turret_vp.get("requirements", {})
        .get("install", {}).get("time_seconds") == 100})
    return checks


def run_validate(data_dir, defs_path, known_dangling_path, tile_config,
                 update_known_dangling=False):
    census = compute_census(data_dir)
    table = json.loads(Path(defs_path).read_text(encoding="utf-8"))
    defs = table["defs"]
    failures = []

    # -- counts: recomputed from source, never from build output.
    # Expected = census total - |abstract UNION id-less| (in this
    # dataset the two sets are identical: abstracts carry no "id").
    # Turret synthesis adds vehicle_part defs beyond the JSON
    # census (veh_type.cpp:568-632); recompute the count from
    # source, never from the build output.
    by_type_c, _meta_c = collect_entries(data_dir)
    items_c, _ = resolve_entries(by_type_c.get("ITEM", []))
    vparts_c, _ = resolve_entries(by_type_c.get("vehicle_part", []))
    turret_stats_c = synthesize_turrets(by_type_c, items_c, vparts_c)
    synthesized_turrets = turret_stats_c.get("synthesized", 0)
    count_checks = {}
    for jtype, (kind, kind_name) in TYPE_TO_KIND.items():
        c = census["types"][jtype]
        expected = c["total"] - c["abstract_or_id_less"]
        if kind == 6:
            expected += synthesized_turrets
        actual = sum(1 for d in defs if d["kind"] == kind)
        ok = expected == actual
        count_checks[jtype] = {
            "census_total": c["total"], "abstract": c["abstract"],
            "id_less": c["id_less"],
            "abstract_or_id_less": c["abstract_or_id_less"],
            "synthesized_turrets": synthesized_turrets if kind == 6 else 0,
            "expected": expected, "actual": actual, "pass": ok}
        if not ok:
            failures.append(
                f"count mismatch {jtype}: expected {expected}, got {actual}")

    # -- abstracts / ids / string_ids
    if any("abstract" in d for d in defs):
        failures.append("abstract marker leaked into output defs")
    seen = set()
    for d in defs:
        if not d.get("string_id"):
            failures.append(f"def without string_id: {d}")
        key = (d["kind"], d["id"])
        if key in seen:
            failures.append(f"duplicate id within kind: {key}")
        seen.add(key)
        skey = (d["kind"], d["string_id"])
        # string_id uniqueness within kind follows from build, check anyway
    sids = Counter((d["kind"], d["string_id"]) for d in defs)
    for skey, n in sids.items():
        if n > 1:
            failures.append(f"duplicate string_id within kind: {skey} x{n}")

    # -- connect registry parity
    registry_ok = table.get("connect_groups") == parse_connect_groups(
        DEFAULT_CONNECT if data_dir == DEFAULT_DATA else
        Path(data_dir) / "connect_groups.json")
    if not registry_ok:
        failures.append("defs.json connect_groups != connect_groups.json load order")

    # -- dangling transforms
    findings = find_dangling(defs)
    known = []
    if Path(known_dangling_path).exists():
        known_doc = json.loads(Path(known_dangling_path).read_text(encoding="utf-8"))
        known = known_doc.get("known_dangling", [])
    known_keys = {(k["kind"], k["string_id"], k["field"], k["target"])
                  for k in known}
    finding_keys = {(f["kind"], f["string_id"], f["field"], f["target"])
                    for f in findings}
    unlisted = [f for f in findings
                if (f["kind"], f["string_id"], f["field"], f["target"])
                not in known_keys]
    stale = sorted(known_keys - finding_keys)
    if update_known_dangling:
        doc = {
            "comment": ("Upstream dangling transform references, "
                        "inspected 2026-11-23. These exist in the "
                        "pinned CDDA data itself (see each entry's "
                        "classification); the sim importer reports "
                        "them rather than inventing targets. Any NEW "
                        "dangling reference not in this list fails "
                        "validation."),
            "known_dangling": findings,
        }
        Path(known_dangling_path).write_text(
            json.dumps(doc, indent=1) + "\n", encoding="utf-8")
        known = findings
        unlisted = []
    if unlisted:
        failures.append(f"{len(unlisted)} dangling transform(s) not in "
                        "known-dangling allowlist")
    if stale:
        failures.append(f"{len(stale)} known-dangling entr(ies) no longer "
                        "dangle (allowlist is stale)")

    # -- fg/bg refs: recomputed from the composed tile config,
    # never trusted from the build output. Every def's pair must
    # equal the join's result for its string id (-1/-1 when the
    # tileset has no entry for it).
    fg_refs, fg_stats = parse_fg_bg_refs(tile_config)
    fg_mismatches = []
    fg_coverage = {name: {"defs": 0, "with_fg": 0, "with_bg": 0,
                          "no_tileset_entry": 0}
                   for name in KIND_NAME.values()}
    for d in defs:
        cov = fg_coverage[KIND_NAME[d["kind"]]]
        cov["defs"] += 1
        expected = fg_refs.get(d["string_id"])
        if expected is None:
            cov["no_tileset_entry"] += 1
            expected = (-1, -1)
        else:
            if expected[0] >= 0:
                cov["with_fg"] += 1
            if expected[1] >= 0:
                cov["with_bg"] += 1
        actual = (d.get("fg_ref", -1), d.get("bg_ref", -1))
        if actual != expected:
            fg_mismatches.append({
                "kind": d["kind"], "string_id": d["string_id"],
                "expected": list(expected), "actual": list(actual)})
    if fg_mismatches:
        failures.append(f"{len(fg_mismatches)} def(s) with fg/bg refs "
                        "!= the recomputed tileset join")

    # -- semantic colour: recomputed from source via a fresh
    # build (never trusted from the file under test), and every
    # colour name used must be one the game itself defines —
    # the add_color name set parsed from the tree's
    # src/color.cpp, tested through color_from_string's
    # normalisation (game_color_name).
    tree_root = Path(data_dir).parents[1]
    rebuilt, _breport = build_defs(
        data_dir,
        DEFAULT_MAPDATA if data_dir == DEFAULT_DATA
        else tree_root / "src" / "mapdata.h",
        DEFAULT_CONNECT if data_dir == DEFAULT_DATA
        else Path(data_dir) / "connect_groups.json",
        tile_config)
    expected_color = {(d["kind"], d["string_id"]): d.get("color")
                      for d in rebuilt["defs"]}
    color_coverage = {name: {"defs": 0, "with_color": 0}
                      for name in KIND_NAME.values()}
    color_mismatches = []
    for d in defs:
        cov = color_coverage[KIND_NAME[d["kind"]]]
        cov["defs"] += 1
        if d.get("color"):
            cov["with_color"] += 1
        exp = expected_color.get((d["kind"], d["string_id"]))
        if exp != d.get("color"):
            color_mismatches.append({
                "kind": d["kind"], "string_id": d["string_id"],
                "expected": exp, "actual": d.get("color")})
    if color_mismatches:
        failures.append(f"{len(color_mismatches)} def(s) with color "
                        "!= the recomputed extraction")
    known_color_names = parse_game_color_names(tree_root / "src" / "color.cpp")
    names_used = sorted({d["color"] for d in defs if d.get("color")})
    unknown_color_names = [n for n in names_used
                           if game_color_name(n) not in known_color_names]
    if unknown_color_names:
        failures.append(f"colour name(s) the game does not define: "
                        f"{unknown_color_names}")

    # -- spot checks
    spots = spot_checks(defs)
    for s in spots:
        if not s["pass"]:
            failures.append(f"spot check failed: {s['check']}")

    # -- Parity P1 sections: counts recomputed from source with
    # the same builders the build path uses (deterministic from
    # the JSON corpus, never read back from build output).
    by_type_v, _meta_v = collect_entries(data_dir)
    p1v_stats = Counter()
    expected_recipes = build_recipes(by_type_v, p1v_stats)
    expected_cats = build_item_categories(by_type_v)
    actual_recipes = table.get("recipes", [])
    actual_cats = table.get("item_categories", [])
    p1_checks = {
        "recipes_expected": len(expected_recipes),
        "recipes_actual": len(actual_recipes),
        "recipes_raw_source": p1v_stats.get("recipes_raw", 0),
        "categories_expected": len(expected_cats),
        "categories_actual": len(actual_cats),
    }
    if len(actual_recipes) != len(expected_recipes):
        failures.append(
            f"recipe count mismatch: expected {len(expected_recipes)} "
            f"from source, got {len(actual_recipes)}")
    if len(actual_cats) != len(expected_cats):
        failures.append(
            f"item category count mismatch: expected "
            f"{len(expected_cats)} from source, got {len(actual_cats)}")
    # Parity P4 sections: same recomputation discipline.
    expected_rcats = build_recipe_categories(by_type_v)
    expected_quals = build_qualities(by_type_v)
    actual_rcats = table.get("recipe_categories", [])
    actual_quals = table.get("qualities", [])
    p1_checks["recipe_categories_expected"] = len(expected_rcats)
    p1_checks["recipe_categories_actual"] = len(actual_rcats)
    p1_checks["qualities_expected"] = len(expected_quals)
    p1_checks["qualities_actual"] = len(actual_quals)
    if len(actual_rcats) != len(expected_rcats):
        failures.append(
            f"recipe category count mismatch: expected "
            f"{len(expected_rcats)} from source, got {len(actual_rcats)}")
    if len(actual_quals) != len(expected_quals):
        failures.append(
            f"quality count mismatch: expected {len(expected_quals)} "
            f"from source, got {len(actual_quals)}")
    weapon = next((c for c in actual_rcats if c.get("id") == "CC_WEAPON"),
                  None)
    weapon_ok = bool(weapon) and \
        weapon.get("subcategories", [])[:1] == ["CSC_ALL"]
    p1_checks["weapon_category_first_subcat_all"] = weapon_ok
    if not weapon_ok:
        failures.append("recipe category spot check failed: CC_WEAPON "
                        "subcategories do not start with CSC_ALL")
    hammer = next((q for q in actual_quals if q.get("id") == "HAMMER"),
                  None)
    hammer_ok = bool(hammer) and hammer.get("name") == "hammering"
    p1_checks["hammer_quality_name"] = hammer_ok
    if not hammer_ok:
        failures.append("quality spot check failed: HAMMER name is not "
                        "'hammering'")
    pebble = next((r for r in actual_recipes if r.get("id") == "pebble"),
                  None)
    pebble_ok = bool(pebble) and any(
        alt[0] == "rock"
        for group in pebble.get("components", []) for alt in group)
    p1_checks["pebble_recipe_components_rock"] = pebble_ok
    if not pebble_ok:
        failures.append("recipe spot check failed: pebble components "
                        "do not include rock")
    # Parity P4 `using` expansion: knuckle_impact's source
    # recipe carries ONLY `using` (blacksmithing_standard x4,
    # steel_standard x1) — after expansion it must have
    # components (steel via steel_standard) and qualities
    # (HAMMER via blacksmithing_standard).
    knuckle = next((r for r in actual_recipes
                    if r.get("id") == "knuckle_impact"), None)
    knuckle_ok = bool(knuckle) and bool(knuckle.get("components")) and any(
        q[0] == "HAMMER" for q in knuckle.get("qualities", []))
    p1_checks["knuckle_using_expanded"] = knuckle_ok
    if not knuckle_ok:
        failures.append("recipe spot check failed: knuckle_impact "
                        "`using` was not expanded (no components / "
                        "no HAMMER quality)")
    # Parity P4 LIST expansion: no recipe alternative may
    # still name a requirement-only id (a LIST pseudo-item
    # like steel_lump_any) — every LIST ref must have been
    # spliced into real item alternatives. Ids that are
    # BOTH items and requirements (solar_panel, meat_cooked)
    # are legitimate plain item references and excluded.
    req_ids = {e.get("id") for _r, e in by_type_v.get("requirement", [])}
    item_ids = {d.get("string_id") for d in table.get("defs", [])
                if d.get("kind") == 5}
    list_leftovers = sum(
        1 for r in actual_recipes
        for f in ("components", "tools")
        for g in r.get(f, []) for alt in g
        if alt[0] in req_ids and alt[0] not in item_ids)
    p1_checks["list_refs_left_unexpanded"] = list_leftovers
    if list_leftovers:
        failures.append(f"{list_leftovers} recipe alternatives still "
                        "reference requirement ids (LIST not expanded)")
    # Slice 2b materials section: same recomputation
    # discipline, plus spot checks on the repair inputs the
    # sim reads (cotton -> cotton_patchwork, difficulty 1;
    # steel -> welding_rod_steel).
    expected_mats = build_materials(by_type_v)
    actual_mats = table.get("materials", [])
    p1_checks["materials_expected"] = len(expected_mats)
    p1_checks["materials_actual"] = len(actual_mats)
    if len(actual_mats) != len(expected_mats):
        failures.append(
            f"material count mismatch: expected {len(expected_mats)} "
            f"from source, got {len(actual_mats)}")
    cotton = next((m for m in actual_mats if m.get("id") == "cotton"),
                  None)
    cotton_ok = bool(cotton) \
        and cotton.get("repaired_with") == "cotton_patchwork" \
        and cotton.get("repair_difficulty") == 1
    p1_checks["cotton_repair_inputs"] = cotton_ok
    if not cotton_ok:
        failures.append("material spot check failed: cotton "
                        "repaired_with/repair_difficulty")
    # Slice 3 pockets: backpack CONTAINER pockets sum to
    # 25 L + 510 ml + 5 L + 5 L (storage.json), jeans > 0.
    def _container_ml(sid):
        d = next((x for x in defs if x.get("kind") == 5
                  and x.get("string_id") == sid), None)
        pockets = (d or {}).get("item", {}).get("pockets", [])
        return sum(pk.get("max_contains_volume_ml", 0)
                   for pk in pockets
                   if pk.get("pocket_type") == "CONTAINER")
    backpack_ml = _container_ml("backpack")
    p1_checks["backpack_container_ml"] = backpack_ml
    if backpack_ml != 35510:
        failures.append(f"pocket spot check failed: backpack "
                        f"container capacity {backpack_ml} != 35510")
    # Slice 6 bionics/mutations sections: same
    # recomputation discipline + spot checks (bio_ads
    # act 1 kJ toggled; BIOLUM1 active cost 9 kcal;
    # bandages heal params on the item summary).
    expected_bionics = build_bionics(by_type_v)
    actual_bionics = table.get("bionics", [])
    p1_checks["bionics_expected"] = len(expected_bionics)
    p1_checks["bionics_actual"] = len(actual_bionics)
    if len(actual_bionics) != len(expected_bionics):
        failures.append(
            f"bionic count mismatch: expected {len(expected_bionics)} "
            f"from source, got {len(actual_bionics)}")
    bio_ads = next((b for b in actual_bionics
                    if b.get("id") == "bio_ads"), None)
    bio_ads_ok = bool(bio_ads) and bio_ads.get("act_cost_j") == 1000 \
        and "BIONIC_TOGGLED" in bio_ads.get("flags", [])
    p1_checks["bio_ads_inputs"] = bio_ads_ok
    if not bio_ads_ok:
        failures.append("bionic spot check failed: bio_ads act/flags")
    expected_mutations = build_mutations(by_type_v)
    actual_mutations = table.get("mutations", [])
    p1_checks["mutations_expected"] = len(expected_mutations)
    p1_checks["mutations_actual"] = len(actual_mutations)
    if len(actual_mutations) != len(expected_mutations):
        failures.append(
            f"mutation count mismatch: expected "
            f"{len(expected_mutations)} from source, got "
            f"{len(actual_mutations)}")
    biolum = next((m for m in actual_mutations
                   if m.get("id") == "BIOLUM1"), None)
    biolum_ok = bool(biolum) and biolum.get("active") is True \
        and biolum.get("cost") == 9 and biolum.get("kcal") is True
    p1_checks["biolum1_inputs"] = biolum_ok
    if not biolum_ok:
        failures.append("mutation spot check failed: BIOLUM1")
    # Slice 7 construction/zone sections: recomputation +
    # spot checks (constr_fence stage data, constr_pit_shallow
    # legacy skill fold, NO_AUTO_PICKUP personal/hidden flags).
    exp_con, exp_groups, exp_cats = build_constructions(
        by_type_v, {"duration_unparsed": 0,
                    "constructions_using_unresolved": 0,
                    "list_multi_group_targets": 0,
                    "list_unresolved": 0})
    act_con = table.get("constructions", [])
    p1_checks["constructions_expected"] = len(exp_con)
    p1_checks["constructions_actual"] = len(act_con)
    if len(act_con) != len(exp_con):
        failures.append(
            f"construction count mismatch: expected {len(exp_con)} "
            f"from source, got {len(act_con)}")
    fence = next((c for c in act_con if c.get("id") == "constr_fence"),
                 None)
    fence_ok = bool(fence) and fence.get("group") == "build_fence" \
        and fence.get("pre_terrain") == ["t_fence_post"] \
        and fence.get("post_terrain") == "t_fence" \
        and fence.get("time_seconds") == 900
    p1_checks["constr_fence_inputs"] = fence_ok
    if not fence_ok:
        failures.append("construction spot check failed: constr_fence")
    pit = next((c for c in act_con
                if c.get("id") == "constr_pit_shallow"), None)
    pit_ok = bool(pit) and pit.get("required_skills") == [["survival", 0]] \
        and pit.get("qualities") == [[["DIG", 1]]]
    p1_checks["constr_pit_shallow_inputs"] = pit_ok
    if not pit_ok:
        failures.append(
            "construction spot check failed: constr_pit_shallow")
    p1_checks["construction_groups_actual"] = len(
        table.get("construction_groups", []))
    if len(table.get("construction_groups", [])) != len(exp_groups):
        failures.append("construction group count mismatch")
    act_cats = table.get("construction_categories", [])
    p1_checks["construction_categories_actual"] = len(act_cats)
    if len(act_cats) != len(exp_cats) or not act_cats \
            or act_cats[0].get("id") != "ALL" \
            or act_cats[-1].get("id") != "FILTER":
        failures.append("construction category table mismatch")
    exp_zones = build_zone_types(by_type_v)
    act_zones = table.get("zone_types", [])
    p1_checks["zone_types_expected"] = len(exp_zones)
    p1_checks["zone_types_actual"] = len(act_zones)
    if len(act_zones) != len(exp_zones):
        failures.append(
            f"zone type count mismatch: expected {len(exp_zones)} "
            f"from source, got {len(act_zones)}")
    nap = next((z for z in act_zones
                if z.get("id") == "NO_AUTO_PICKUP"), None)
    nap_ok = bool(nap) and nap.get("name") == "No Auto Pickup" \
        and not nap.get("hidden")
    p1_checks["no_auto_pickup_inputs"] = nap_ok
    if not nap_ok:
        failures.append("zone type spot check failed: NO_AUTO_PICKUP")
    lig = next((z for z in act_zones
                if z.get("id") == "LOOT_ITEM_GROUP"), None)
    if not lig or lig.get("hidden") is not True \
            or lig.get("can_be_personal"):
        failures.append("zone type spot check failed: LOOT_ITEM_GROUP")
    # Slice 10 chargen tables: recomputation + spot checks
    # (unemployed gear/skills shape, evacuee points/locs,
    # fabrication sort rank).
    exp_profs = build_professions(
        by_type_v, {"profession_items_unparsed": 0,
                    "profession_item_groups_missing": 0,
                    "profession_item_distributions_first": 0})
    act_profs = table.get("professions", [])
    p1_checks["professions_expected"] = len(exp_profs)
    p1_checks["professions_actual"] = len(act_profs)
    if len(act_profs) != len(exp_profs):
        failures.append(
            f"profession count mismatch: expected {len(exp_profs)} "
            f"from source, got {len(act_profs)}")
    unemployed = next((p for p in act_profs
                       if p.get("id") == "unemployed"), None)
    unemp_items = [r.get("item") for r in
                   (unemployed or {}).get("items_both", [])]
    unemp_ok = bool(unemployed) and unemployed.get("points") == 0 \
        and "jeans" in unemp_items and "pockknife" in unemp_items
    p1_checks["unemployed_inputs"] = unemp_ok
    if not unemp_ok:
        failures.append("profession spot check failed: unemployed")
    exp_skills = build_skills(by_type_v)
    act_skills = table.get("skills", [])
    p1_checks["skills_expected"] = len(exp_skills)
    p1_checks["skills_actual"] = len(act_skills)
    if len(act_skills) != len(exp_skills):
        failures.append("skill count mismatch")
    fab = next((k for k in act_skills if k.get("id") == "fabrication"),
               None)
    if not fab or fab.get("sort_rank") != 17000:
        failures.append("skill spot check failed: fabrication")
    exp_scen = build_scenarios(by_type_v)
    act_scen = table.get("scenarios", [])
    p1_checks["scenarios_expected"] = len(exp_scen)
    p1_checks["scenarios_actual"] = len(act_scen)
    if len(act_scen) != len(exp_scen):
        failures.append("scenario count mismatch")
    evacuee = next((c for c in act_scen if c.get("id") == "evacuee"),
                   None)
    evac_ok = bool(evacuee) and evacuee.get("points") == 0 \
        and "sloc_shelter_a" in evacuee.get("allowed_locs", [])
    p1_checks["evacuee_inputs"] = evac_ok
    if not evac_ok:
        failures.append("scenario spot check failed: evacuee")
    exp_locs = build_start_locations(by_type_v)
    act_locs = table.get("start_locations", [])
    p1_checks["start_locations_expected"] = len(exp_locs)
    p1_checks["start_locations_actual"] = len(act_locs)
    if len(act_locs) != len(exp_locs):
        failures.append("start location count mismatch")
    bandages = next((d for d in defs if d.get("kind") == 5
                     and d.get("string_id") == "bandages"), None)
    heal = (bandages or {}).get("item", {}).get("heal", {})
    heal_ok = heal.get("bandages_power") == 4.0 \
        and heal.get("bleed") == 15 and heal.get("move_cost") == 6000
    p1_checks["bandages_heal_inputs"] = heal_ok
    if not heal_ok:
        failures.append("heal spot check failed: bandages params")
    meta_actual = table.get("meta", {})
    p1_checks["tips_actual"] = len(meta_actual.get("tips", []))
    p1_checks["motd_present"] = bool(meta_actual.get("motd"))
    p1_checks["title_lines"] = len(meta_actual.get("title", []))
    p1_checks["credits_present"] = bool(meta_actual.get("credits"))
    if not meta_actual.get("tips"):
        failures.append("meta.tips empty (data/core/tips.json unread?)")
    if not meta_actual.get("motd"):
        failures.append("meta.motd empty (data/motd/en.motd unread?)")

    validation = {
        "verdict": "PASS" if not failures else "FAIL",
        "failures": failures,
        "count_checks": count_checks,
        "total_defs": len(defs),
        "dangling_total": len(findings),
        "dangling_allowlisted": len(findings) - len(unlisted),
        "dangling_unlisted": unlisted,
        "dangling_stale_allowlist_entries": [list(k) for k in stale],
        "dangling_by_field": dict(Counter(f["field"] for f in findings)),
        "dangling_by_target": dict(Counter(f["target"] for f in findings)
                                   .most_common()),
        "fg_bg": {**fg_stats, "per_kind": fg_coverage,
                  "mismatches": fg_mismatches[:50],
                  "mismatch_total": len(fg_mismatches)},
        "color": {"per_kind": color_coverage,
                  "mismatches": color_mismatches[:50],
                  "mismatch_total": len(color_mismatches),
                  "distinct_names_used": len(names_used),
                  "unknown_names": unknown_color_names,
                  "game_name_set_size": len(known_color_names)},
        "spot_checks": spots,
        "parity_p1": p1_checks,
    }
    return validation


# --------------------------------------------------------------------------
# CLI
# --------------------------------------------------------------------------

def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--data", default=str(DEFAULT_DATA))
    ap.add_argument("--mapdata", default=str(DEFAULT_MAPDATA))
    ap.add_argument("--tile-config", default=None,
                    help="composed tileset tile_config.json for the "
                         "fg/bg join (default: gfx/UltimateCataclysm/"
                         "tile_config.json of the --data tree)")
    ap.add_argument("--out-dir", default=str(DEFAULT_OUT))
    sub = ap.add_subparsers(dest="cmd", required=True)
    sub.add_parser("census")
    sub.add_parser("build")
    vp = sub.add_parser("validate")
    vp.add_argument("--update-known-dangling", action="store_true",
                    help="rewrite known_dangling.json from current "
                         "findings (only after inspecting them)")
    args = ap.parse_args(argv)

    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    data_dir = Path(args.data)
    connect_json = data_dir / "connect_groups.json"
    # --data is <tree>/data/json; the composed tileset config the
    # game bundles for UltiCa lives at <tree>/gfx/UltimateCataclysm.
    tile_config = (Path(args.tile_config) if args.tile_config else
                   data_dir.parents[1] / "gfx" / "UltimateCataclysm"
                   / "tile_config.json")

    if args.cmd == "census":
        census = compute_census(data_dir)
        (out_dir / "census.json").write_text(
            json.dumps(census, indent=1) + "\n", encoding="utf-8")
        for jtype, c in census["types"].items():
            print(f"{jtype:14s} total={c['total']:6d} "
                  f"copy-from={c['copy_from']:5d} abstract={c['abstract']:4d} "
                  f"id-less={c['id_less']:4d}")
        print(f"files={census['files_read']} "
              f"parse_failures={len(census['parse_failures'])} "
              f"non_list={len(census['non_list_files'])}")
        return 0

    if args.cmd == "build":
        table, report = build_defs(data_dir, args.mapdata, connect_json,
                                   tile_config)
        (out_dir / "defs.json").write_text(
            json.dumps(table, indent=1) + "\n", encoding="utf-8")
        (out_dir / "build_report.json").write_text(
            json.dumps(report, indent=1) + "\n", encoding="utf-8")
        print("counts per kind:", report["counts_per_kind"])
        print(f"unknown flags: {len(report['unknown_flags'])} distinct, "
              f"unknown connect groups: "
              f"{len(report['unknown_connect_groups'])} distinct")
        fg = report["fg_bg"]
        print(f"fg/bg join: {fg['ids_registered']} tileset ids "
              f"({fg['ids_with_fg']} with fg, {fg['ids_with_bg']} with "
              f"bg) from {fg['tile_config']}")
        col = report["color"]
        for kname in sorted(col["per_kind"]):
            s = col["per_kind"][kname]
            have = s["direct"] + s["array_first"] + s["via_looks_like"]
            print(f"color {kname:12s}: {have}/{s['defs']} "
                  f"(direct {s['direct']}, array-first "
                  f"{s['array_first']}, looks_like "
                  f"{s['via_looks_like']}, none {s['none']}); "
                  f"{col['distinct_names_used']} distinct names overall")
        p1 = report["parity_p1"]
        print(f"parity P1: items_with_info={p1.get('items_with_info', 0)}, "
              f"recipes={p1.get('recipes_emitted', 0)}/"
              f"{p1.get('recipes_raw', 0)} raw, "
              f"item_categories={p1.get('item_categories', 0)}, "
              f"tips={p1.get('tips', 0)}, "
              f"unparsed(mass/volume/length/price/duration)="
              f"{p1.get('mass_unparsed', 0)}/{p1.get('volume_unparsed', 0)}/"
              f"{p1.get('length_unparsed', 0)}/{p1.get('price_unparsed', 0)}/"
              f"{p1.get('duration_unparsed', 0)}")
        return 0

    if args.cmd == "validate":
        validation = run_validate(
            data_dir, out_dir / "defs.json",
            out_dir / "known_dangling.json", tile_config,
            update_known_dangling=args.update_known_dangling)
        (out_dir / "validation.json").write_text(
            json.dumps(validation, indent=1) + "\n", encoding="utf-8")
        print(f"verdict: {validation['verdict']} "
              f"(defs={validation['total_defs']}, "
              f"dangling={validation['dangling_total']} total / "
              f"{len(validation['dangling_unlisted'])} unlisted, "
              f"fg/bg mismatches={validation['fg_bg']['mismatch_total']}, "
              f"color mismatches={validation['color']['mismatch_total']}, "
              f"unknown color names="
              f"{len(validation['color']['unknown_names'])})")
        for f in validation["failures"]:
            print("FAIL:", f)
        return 0 if validation["verdict"] == "PASS" else 1

    return 2


if __name__ == "__main__":
    sys.exit(main())
