#!/usr/bin/env python3
"""W1 wall-line pack splice (2026-12-28).

Staged pack change ONLY -- this script never writes the
live pack. It takes a fresh voxelizer regen's
materials.json (built from the W1 branch) and the live
pack's materials.json, and writes a staged copy of the
LIVE file with exactly the 21 W1 model entries replaced
(by material id, remapped to the live material_index).
Everything else -- materials, macros, shores, every other
model -- is byte-identical to live, so the post-voxelizer
overlay/wielded entries a full regen would lose are
preserved. tile_sprites.json is not touched (stays
21,073).

Regen (release voxelizer from the W1 branch):
  voxelizer --tileset fork-src/tilesets/gfx/UltimateCataclysm \
      --out <scratch> --v2
Then:
  splice_pack.py <scratch>/materials.json \
      assets/ultica_run1/materials.json <staged>/materials.json

Install (serializes at W1 merge, Joey sign-off only):
  cp assets/ultica_run1/materials.json \
     assets/ultica_run1/materials.json.bak-pre-wall-line-w1-2026-12-28
  cp <staged>/materials.json assets/ultica_run1/materials.json
  # verify: models 1484, materials 12273, tile_sprites 21073,
  # exactly the 21 W1 model entries differ from the backup.
"""
import json
import sys

W1_IDS = [
    "t_wall", "t_wall_w", "t_wall_r", "t_wall_b", "t_wall_y",
    "t_wall_p", "t_wall_P", "t_wall_g", "t_wall_gray",
    "t_wall_black", "t_wall_brown", "t_wall_cyan",
    "t_wall_orange", "t_window_domestic",
    "t_window_no_curtains", "t_window_open",
    "t_window_boarded", "t_door_c", "t_door_o",
    "t_door_locked", "t_door_frame",
]


def models_by_id(pack):
    idx = {m["id"]: m["material_index"] for m in pack["materials"]}
    by_index = {m["material_index"]: m for m in pack["models"]}
    return {i: by_index[idx[i]] for i in W1_IDS if i in idx and idx[i] in by_index}


def main():
    regen_path, live_path, out_path = sys.argv[1:4]
    regen = json.load(open(regen_path))
    live = json.load(open(live_path))
    new_models = models_by_id(regen)
    assert sorted(new_models) == sorted(W1_IDS), (
        f"regen missing W1 models: {sorted(set(W1_IDS) - set(new_models))}"
    )
    live_idx = {m["id"]: m["material_index"] for m in live["materials"]}
    replaced = []
    for entry in live["models"]:
        for wid in W1_IDS:
            if entry["material_index"] == live_idx[wid]:
                fresh = dict(new_models[wid])
                fresh["material_index"] = entry["material_index"]
                if fresh != entry:
                    replaced.append(wid)
                entry.clear()
                entry.update(fresh)
    assert sorted(replaced) == sorted(W1_IDS), f"replaced {sorted(replaced)}"
    with open(out_path, "w") as f:
        json.dump(live, f)
    print(f"materials {len(live['materials'])} models {len(live['models'])} "
          f"macros {len(live['macros'])} shores {len(live['shores'])}")
    print(f"replaced exactly {len(replaced)} model entries: {sorted(replaced)}")
    for wid in W1_IDS:
        m = new_models[wid]
        print(f"  {wid}: kind={m.get('kind')} size={m['size']} "
              f"palette={len(m['palette'])}")


if __name__ == "__main__":
    main()
