#!/usr/bin/env python3
"""Gate for the flat-terrain donor generator (Joey All A,
2026-12-28). Synthetic mini-pack: proves clone, tint,
floor-shape correction, no-override refusal, and that the
donor table is exactly the approved 64 ids."""
import json
import os
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

FAIL = []


def check(name, cond, detail=""):
    print(("PASS " if cond else "FAIL ") + name + (f" {detail}" if detail and not cond else ""))
    if not cond:
        FAIL.append(name)


def write_png(path, rgb):
    # Minimal 32x32 RGB PNG via zlib (no PIL dependency).
    import struct
    import zlib

    def chunk(tag, data):
        c = struct.pack(">I", len(data)) + tag + data
        return c + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

    raw = b"".join(b"\x00" + bytes(rgb) * 32 for _ in range(32))
    png = b"\x89PNG\r\n\x1a\n"
    png += chunk(b"IHDR", struct.pack(">IIBBBBB", 32, 32, 8, 2, 0, 0, 0))
    png += chunk(b"IDAT", zlib.compress(raw))
    png += chunk(b"IEND", b"")
    with open(path, "wb") as f:
        f.write(png)


def material(mid, mi, layer, height=3, multitile=True):
    return {
        "id": mid, "resolved_id": mid, "resolution": "exact",
        "material_index": mi, "top_layer": layer, "side_layer": layer + 1,
        "bottom_layer": layer + 2, "sprite_layer": layer,
        "height_voxels": height, "transparency": "opaque",
        "cutout": False, "transparent": False, "tint": [255, 255, 255],
        "sub_model": None, "multitile": multitile,
        "subtile_layers": {"center": [layer + 3]} if multitile else {},
    }


def main():
    donors = json.load(open(os.path.join(HERE, "donors.json")))
    check("table is 64 ids", len(donors) == 64, str(len(donors)))
    check("table ids unique", len({d["id"] for d in donors}) == 64)
    check("no treetop/no-art ids in table", not any(
        d["id"] in {"t_treetop", "t_leanto", "t_missile", "t_nl_mist",
                    "t_beehive_natural", "t_gelatinous_groundcover",
                    "t_missile_exploded"} for d in donors))

    with tempfile.TemporaryDirectory() as td:
        pack = os.path.join(td, "pack")
        os.makedirs(os.path.join(pack, "blocks"))
        # One donor material per distinct donor in the table.
        donor_ids = sorted({d["donor"] for d in donors})
        mats, models = [], []
        layer = 0
        for i, did in enumerate(donor_ids):
            m = material(did, i, layer)
            if did.startswith("f_"):
                m["transparency"] = "cutout"
                m["cutout"] = True
            mats.append(m)
            models.append({
                "material_index": i, "size": [2, 1, 2],
                "palette": [[200, 180, 160], [40, 90, 200]],
                "voxels": "0000000100010000", "kind": "standing",
            })
            for j in range(4):
                write_png(os.path.join(pack, "blocks", f"layer_{layer + j:04d}.png"),
                          (200, 180, 160))
            layer += 4
        json.dump({"version": 2, "materials": mats, "models": models,
                   "macros": [], "shores": []},
                  open(os.path.join(pack, "materials.json"), "w"))
        json.dump({"format": "png-layers", "layer_count": layer, "tile_size": 32},
                  open(os.path.join(pack, "blocks.json"), "w"))

        out = os.path.join(td, "out")
        r = subprocess.run([sys.executable, os.path.join(HERE, "generate.py"),
                            "--pack", pack, "--out", out],
                           capture_output=True, text=True)
        check("generator exits 0", r.returncode == 0, r.stderr[-500:])
        if r.returncode != 0:
            print(r.stdout, r.stderr)
            return 1
        gen = json.load(open(os.path.join(out, "materials.json")))
        by_id = {m["id"]: m for m in gen["materials"]}
        check("all 64 ids present", all(d["id"] in by_id for d in donors))
        check("donors untouched count", len(gen["materials"]) == len(donor_ids) + 64)
        idx = [m["material_index"] for m in gen["materials"]]
        check("material_index unique", len(set(idx)) == len(idx))
        blocks = json.load(open(os.path.join(out, "blocks.json")))
        new_layers = sorted(os.listdir(os.path.join(out, "blocks")))
        check("blocks layer_count = old + new files",
              blocks["layer_count"] == layer + len(new_layers),
              f"{blocks['layer_count']} vs {layer}+{len(new_layers)}")
        check("new layer indices contiguous from old count",
              new_layers == [f"layer_{layer + i:04d}.png" for i in range(len(new_layers))])
        model_idx = {m["material_index"] for m in gen["models"]}
        floor_only = [d for d in donors if d["shape"] == "floor_material_only"]
        check("floor-shape ids have no standing model clone",
              all(by_id[d["id"]]["material_index"] not in model_idx for d in floor_only))
        check("floor-shape ids are height 1, non-multitile",
              all(by_id[d["id"]]["height_voxels"] == 1
                  and not by_id[d["id"]]["multitile"] for d in floor_only))
        clone = [d for d in donors if d["shape"] == "clone"]
        check("clone ids carry a model",
              all(by_id[d["id"]]["material_index"] in model_idx for d in clone))
        # Tinted model palette differs from donor palette; untinted matches.
        models_by_idx = {m["material_index"]: m for m in gen["models"]}
        donor_mat = {m["id"]: m for m in mats}
        tinted = next(d for d in clone if d["tint"] == "black_glass")
        pal = models_by_idx[by_id[tinted["id"]]["material_index"]]["palette"]
        check("black-glass palette darkened",
              all(sum(c) < 300 for c in pal), str(pal))
        plain = next(d for d in clone if not d["tint"] and d["group"] != "D3")
        pal2 = models_by_idx[by_id[plain["id"]]["material_index"]]["palette"]
        check("untinted palette identical to donor",
              pal2 == [[200, 180, 160], [40, 90, 200]], str(pal2))
        mach = by_id["t_nanofab_body"]
        check("cutout furniture donor clone is opaque with filled layers",
              mach["transparency"] == "opaque" and not mach["cutout"]
              and mach["side_layer"] >= layer)
        # D3 shaped models (2026-12-28): distinct standing
        # models per def, not donor clones; brick base is
        # the flat stacked-brick assembly (low), nanofab
        # the great column (tallest).
        d3 = ["t_nanofab_body", "t_cvdbody", "t_milking_machine",
              "t_nuclear_reactor", "t_brick_oven_base"]
        d3_models = [models_by_idx[by_id[i]["material_index"]] for i in d3]
        check("D3 models are standing shaped models",
              all(m.get("kind") == "standing" and m["size"][0] == 32
                  and m["size"][2] == 32 for m in d3_models),
              str([m["size"] for m in d3_models]))
        check("D3 model heights match defs (column>tall>machine>flat base)",
              [m["size"][1] for m in d3_models] == [60, 48, 38, 56, 11],
              str([m["size"][1] for m in d3_models]))
        check("D3 models pairwise distinct",
              len({m["voxels"] for m in d3_models}) == 5)
        check("D3 materials are B4-shaped (height 1, no sub_model)",
              all(by_id[i]["height_voxels"] == 1
                  and by_id[i]["sub_model"] is None
                  and not by_id[i]["multitile"] for i in d3))
        # Refusal: re-running against a pack that already has the ids.
        r2 = subprocess.run([sys.executable, os.path.join(HERE, "generate.py"),
                             "--pack", out, "--out", os.path.join(td, "out2")],
                            capture_output=True, text=True)
        check("refuses already-installed pack (no override)", r2.returncode != 0)

    print(f"{'ALL PASS' if not FAIL else 'FAILURES: ' + ', '.join(FAIL)}")
    return 1 if FAIL else 0


if __name__ == "__main__":
    sys.exit(main())
