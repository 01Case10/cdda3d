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
    check("table is 65 ids", len(donors) == 65, str(len(donors)))
    check("table ids unique", len({d["id"] for d in donors}) == 65)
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
        check("donors untouched count", len(gen["materials"]) == len(donor_ids) + 65)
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
        check("black-glass palette darkened + desaturated",
              all(sum(c) < 540 and max(c) - min(c) < 25 for c in pal), str(pal))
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


        # --- quality rework (2026-12-28, sub-lane B) ---
        by_donor = {d["id"]: d for d in donors}
        check("D3 entries untouched by materials lane",
              all(by_donor[i]["tint"] is None and by_donor[i]["shape"] == "clone"
                  and "alpha" not in by_donor[i]
                  and "side_from_sprite" not in by_donor[i]
                  for i in ("t_nanofab_body", "t_cvdbody", "t_milking_machine",
                            "t_nuclear_reactor", "t_brick_oven_base")))
        check("metal gates borrow chaingate (metal, not wood fencegate)",
              by_donor["t_gate_metal_c"]["donor"] == "t_chaingate_c"
              and by_donor["t_gate_metal_o"]["donor"] == "t_chaingate_o")
        check("bark floors borrow root floor (floor, not wall sprite)",
              by_donor["t_barkfloor"]["donor"] == "t_root_floor"
              and by_donor["t_barkfloor"]["shape"] == "clone")
        check("warped walls borrow brick wall (textured facade)",
              by_donor["t_wall_warped"]["donor"] == "t_brick_wall")
        boom = by_id["t_gates_boom_barrier"]
        check("side_from_sprite: boom side face is the control sprite",
              boom["side_layer"] == boom["sprite_layer"])
        heli = by_id["t_sunkenhelicopter_floor"]
        check("water-cube ids are transparent material (alpha water volume)",
              heli["transparency"] == "transparent" and heli["transparent"])
        try:
            from PIL import Image
            px = Image.open(os.path.join(
                out, "blocks", f"layer_{heli['top_layer']:04d}.png")).convert("RGBA")
            alphas = {p[3] for p in px.getdata()}
            check("water-cube layer alpha is partial, not opaque/blown",
                  alphas and max(alphas) < 220 and min(alphas) > 60, str(alphas))
        except ImportError:
            check("water-cube layer alpha (PIL available)", False, "no PIL")
        import generate as gen
        dark = gen.tint_rgb([30, 32, 36], "black_glass")
        light = gen.tint_rgb([200, 220, 230], "black_glass")
        check("black glass lifts dark donors (texture survives)",
              sum(dark) > 70, str(dark))
        check("black glass still darkens light glass",
              sum(light) < 400 and sum(light) > sum(dark) + 200, str(light))
        mag_dark = gen.tint_rgb([90, 70, 55], "magenta_warped")
        mag_light = gen.tint_rgb([225, 215, 200], "magenta_warped")
        check("magenta warped keeps shading contrast",
              mag_light[0] - mag_dark[0] > 70, f"{mag_dark} {mag_light}")
        from PIL import Image as PILImage
        img = PILImage.new("RGBA", (32, 32), (120, 110, 100, 255))
        for yy in range(4, 10):
            for xx in range(10, 22):
                img.putpixel((xx, yy), (40, 220, 40, 255))
        cut = PILImage.new("RGBA", (32, 32), (10, 10, 10, 0))
        for yy in range(32):
            cut.putpixel((16, yy), (180, 180, 180, 255))
        filled = gen.tint_image(cut, "black_glass", fill=True)
        check("fill_alpha makes cutout layers opaque (no white blowout)",
              all(p[3] == 255 for p in filled.getdata()))
        stripped = gen.strip_chevron(img)
        greens = [p for p in stripped.getdata() if p[1] > p[0] + 40]
        check("chevron strip removes green arrow pixels", not greens,
              str(greens[:3]))

# Seat models (integration 2026-12-28): shaped
        # silhouettes, not donor blocks/shells. Height at
        # (x,z) from the generated model voxels.
        def model_of(i):
            return models_by_idx[by_id[i]["material_index"]]

        def height_at(model, x, z):
            w, h, d = model["size"]
            vox = model["voxels"]
            top = 0
            for y in range(h):
                j = (y * d + z) * w + x
                if vox[4 * j:4 * j + 4] != "ffff":
                    top = y + 1
            return top

        for i in ("t_vitrified_stairs_up", "t_triffid_slope_up",
                  "t_earth_ramp_up_low", "t_earth_ramp_up_high",
                  "t_low_stairs_begin", "t_low_stairs_end"):
            m = model_of(i)
            check(f"seat wedge {i} rises north",
                  m.get("kind") == "standing"
                  and height_at(m, 16, 5) > height_at(m, 16, 25) + 8,
                  f"{height_at(m, 16, 5)} vs {height_at(m, 16, 25)}")
        check("low stairs end taller than begin",
              model_of("t_low_stairs_end")["size"][1]
              >= model_of("t_low_stairs_begin")["size"][1]
              and height_at(model_of("t_low_stairs_end"), 16, 5)
              > height_at(model_of("t_low_stairs_begin"), 16, 5))
        rotor = model_of("t_sunkenhelicopter_rotor")
        check("rotor blades above water surface",
              rotor["size"][1] > 62
              and height_at(rotor, 24, 24) > 62,
              str(rotor["size"]))
        check("heli floor is water volume with surface",
              height_at(model_of("t_sunkenhelicopter_floor"), 16, 16) >= 60)
        # Quality pass 2 lane A: translucent water/glass
        # voxel codes (5 volume, 6 glass), opaque wreck.
        def codes_of(model):
            pal = model.get("emissive_palette") or [0] * len(model["palette"])
            vox = model["voxels"]
            from collections import Counter
            return Counter(pal[int(vox[4*j:4*j+4], 16)]
                           for j in range(len(vox)//4)
                           if vox[4*j:4*j+4] != "ffff")
        for i in ("t_sunkenhelicopter_floor",
                  "t_sunkenhelicopter_floor_rotator",
                  "t_sunkenhelicopter_roof",
                  "t_sunkenhelicopter_rotor"):
            c = codes_of(model_of(i))
            check(f"{i} water is translucent-coded, wreck opaque",
                  c[5] > 3000 and c[0] > 800, str(c))
        check("rotor mast connected surface-to-blades",
              height_at(rotor, 16, 16) >= 71
              and codes_of(rotor)[5] > 0)
        ws = model_of("t_sunkenhelicopter_windshield_n")
        cw = codes_of(ws)
        check("windshield glazed panes + opaque frame",
              cw[6] > 400 and cw[0] > 400, str(cw))
        def zs_at(model, x, y):
            w, h, d = model["size"]
            vox = model["voxels"]
            return [z for z in range(d)
                    if vox[4 * ((y * d + z) * w + x):][:4] != "ffff"]
        check("windshield raked (glass leans back with height)",
              zs_at(ws, 10, 45) != zs_at(ws, 10, 15)
              and max(zs_at(ws, 10, 45)) < max(zs_at(ws, 10, 15)),
              f"{zs_at(ws,10,15)} vs {zs_at(ws,10,45)}")
        folded = model_of("t_folded_wall")

        def z_at(model, x, y):
            w, h, d = model["size"]
            vox = model["voxels"]
            return [z for z in range(d)
                    if vox[4 * ((y * d + z) * w + x):][:4] != "ffff"]

        check("folded wall plan zigzags",
              z_at(folded, 0, 30) != z_at(folded, 8, 30))
        check("canvas roof is floor material only (no panel model)",
              by_donor["t_canvas_roof"]["shape"] == "floor_material_only")
        # Flat-quality pass 2 props (2026-12-28):
        # portcullis = fence-kind grid half (real gaps,
        # TRANSPARENT def), boom controls = pivot housing
        # + striped arm, lowered arm = fence-kind striped
        # segment at barrier height, brick base = light
        # mortar courses + gapped incomplete ring.
        def occ(model):
            vox = model["voxels"]
            return sum(1 for j in range(0, len(vox), 4)
                       if vox[j:j + 4] != "ffff")
        port = model_of("t_portcullis")
        check("portcullis is fence-kind grid half with gaps",
              port.get("kind") == "fence"
              and port["size"][1] >= 56
              and occ(port) < 0.35 * 17 * port["size"][1] * 6,
              f"{port.get('kind')} {port['size']} occ {occ(port)}")
        check("portcullis bars reach the ground (lowered)",
              height_at(port, 8, 15) >= 56
              and any(port["voxels"][4 * ((0 * 32 + 15) * 32 + x):][:4] != "ffff"
                      for x in range(17)))
        arm = model_of("t_boom_barrier_lowered")
        check("lowered boom arm is fence-kind striped segment",
              arm.get("kind") == "fence"
              and [170, 40, 40] in arm["palette"]
              and [224, 224, 224] in arm["palette"],
              f"{arm.get('kind')} {arm['palette']}")
        check("lowered arm floats at barrier height, not ground",
              18 <= height_at(arm, 8, 15) <= 32
              and arm["voxels"][4 * ((0 * 32 + 15) * 32 + 8):][:4] == "ffff",
              str(height_at(arm, 8, 15)))
        boom_m = model_of("t_gates_boom_barrier")
        check("boom controls carry housing + striped arm",
              boom_m.get("kind") == "standing"
              and [170, 40, 40] in boom_m["palette"]
              and height_at(boom_m, 28, 15) >= 18,
              f"{boom_m.get('kind')} {boom_m['size']}")
        brick = model_of("t_brick_oven_base")
        check("brick base light mortar + low platform",
              [129, 105, 98] in brick["palette"]
              and brick["size"][1] == 11,
              f"{brick['size']} {brick['palette']}")
        check("seat-model ids recorded in donors.json",
              sum(1 for e in by_donor.values() if e.get("seat_model")) == 24)

        # Quality pass 2 lane B (2026-12-28): ramps/stairs
        # tread contrast + texture detail, black-glass
        # stairs readable from behind (open stepped
        # undercroft, not a solid dark slab), warped/bone
        # floors as low-relief seat models (not plain slabs).
        def colour_at(model, x, y, z):
            w, h, d = model["size"]
            j = (y * d + z) * w + x
            idx = int(model["voxels"][4 * j:4 * j + 4], 16)
            return None if idx == 0xFFFF else model["palette"][idx]

        def lum(c):
            return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]

        def palette_spread(model):
            ls = [lum(c) for c in model["palette"]]
            return max(ls) - min(ls)

        for i in ("t_earth_ramp_up_low", "t_earth_ramp_up_high",
                  "t_triffid_slope_up", "t_low_stairs_begin",
                  "t_low_stairs_end", "t_vitrified_stairs_up",
                  "t_vitrified_stairs_down"):
            m = model_of(i)
            check(f"quality2 {i} textured (palette detail + spread)",
                  len(m["palette"]) >= 12 and palette_spread(m) > 45,
                  f"pal={len(m['palette'])} spread={palette_spread(m):.0f}")
        st = model_of("t_vitrified_stairs_up")
        check("quality2 black-glass stairs open undercroft (back reads)",
              colour_at(st, 16, 20, 2) is None
              and colour_at(st, 16, 94, 1) is not None
              and colour_at(st, 1, 20, 2) is not None)
        nosing = colour_at(st, 16, 95, 3)
        riser = colour_at(st, 16, 88, 3)
        check("quality2 black-glass nosing/riser contrast",
              nosing is not None and riser is not None
              and lum(nosing) - lum(riser) > 25,
              f"{nosing} vs {riser}")
        ls = model_of("t_low_stairs_end")
        top = height_at(ls, 16, 10)
        check("quality2 low-stairs nosing/riser contrast",
              lum(colour_at(ls, 16, top - 1, 12))
              - lum(colour_at(ls, 16, top - 4, 12)) > 25,
              f"top={top}")
        for i, seat in (("t_floor_warped", "warped_floor"),
                        ("t_nm_floor_bone", "bone_floor")):
            check(f"quality2 {i} relief seat model recorded",
                  by_donor[i].get("seat_model") == seat)
            m = model_of(i)
            heights = {height_at(m, x, z)
                       for x in range(0, 32, 3) for z in range(0, 32, 3)}
            check(f"quality2 {i} low relief, varied heights",
                  m.get("kind") == "standing" and m["size"][1] <= 10
                  and len(heights) >= 3 and palette_spread(m) > 60,
                  f"size={m['size']} heights={sorted(heights)} "
                  f"spread={palette_spread(m):.0f}")
        check("quality2 warped floor borrows patterned stone donor",
              by_donor["t_floor_warped"]["donor"] == "t_strconc_floor")
        wf = model_of("t_floor_warped")
        check("quality2 warped floor stays magenta",
              any(c[0] > c[1] + 30 and c[2] > c[1] + 30
                  for c in wf["palette"]))
        bf = model_of("t_nm_floor_bone")
        check("quality2 bone floor pale bone over dark seams",
              max(lum(c) for c in bf["palette"]) > 165
              and min(lum(c) for c in bf["palette"]) < 95)

    print(f"{'ALL PASS' if not FAIL else 'FAILURES: ' + ', '.join(FAIL)}")
    return 1 if FAIL else 0


if __name__ == "__main__":
    sys.exit(main())
