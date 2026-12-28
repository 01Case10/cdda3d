#!/usr/bin/env python3
"""Re-run the flat-terrain census against a materials.json.

Terrain defs (tools/sim-defs/generated/defs.json, kind=0) vs
pack material ids, resolving exactly as the engine does
(crates/engine/src/wire.rs resolve_material_sid): own entry >
looks_like chain > seasonal variant of start > sibling alias
table. Prints the flat count and the remainder id list.
Usage: census_check.py <defs.json> <materials.json>
"""
import json
import sys

SIBLING_ALIASES = {
    "t_elevator_control_no_roof": "t_elevator_control",
    "t_elevator_control_off_no_roof": "t_elevator_control_off",
    "t_intercom_balthazar": "t_intercom",
    "t_reinforced_glass_lab": "t_reinforced_glass",
    "t_fungus_wall_transformed": "t_fungus_wall",
    "t_paper_brood": "t_paper",
    "t_saltwater_cube": "t_water_cube",
}
SEASONS = ["_season_spring", "_season_summer", "_season_autumn", "_season_winter"]


def main():
    defs = json.load(open(sys.argv[1]))["defs"]
    pack = {m["id"] for m in json.load(open(sys.argv[2]))["materials"]}
    terrain = [d for d in defs if d.get("kind") == 0]
    looks = {d["string_id"]: d["looks_like"] for d in terrain
             if d.get("string_id") and d.get("looks_like")}

    def resolves(start):
        seen, cur = set(), start
        while cur and cur not in seen:
            if cur in pack:
                return True
            seen.add(cur)
            cur = looks.get(cur)
        if any(start + s in pack for s in SEASONS):
            return True
        donor = SIBLING_ALIASES.get(start)
        return donor is not None and donor in pack

    flat = sorted(d["string_id"] for d in terrain
                  if d.get("string_id") and not resolves(d["string_id"]))
    print(f"terrain {len(terrain)} flat {len(flat)}")
    for fid in flat:
        print(fid)
    return 0


if __name__ == "__main__":
    sys.exit(main())
