#!/usr/bin/env python3
"""Tools wielded-overlay drive, batch B (drum_percussion_primitive..knife_swissarmy).

Loads inputs/tools_missing_b.json, applies per-item classification
overrides (family/mechanism only; shared framework untouched), and
writes sprites + entries + preview sheets via tools_common.write_batch.
Deterministic: reruns are byte-identical.
"""
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from tools_common import write_batch

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)

# sid -> {family, mechanism} where the classifier's call is wrong for
# the actual item. Reasons grouped inline.
OVERRIDES = {
    # --- wrong object class in family template ---
    "drum_percussion_primitive": {"family": "barrel"},  # drum is a banded cylinder, not a guitar
    "e_handcuffs": {"family": "small"},  # cuffs, not a handled kit box
    "electric_lighter": {"family": "small"},  # pocket lighter, not a lantern
    "escape_stone": {"family": "small"},  # portal stone, not a garment
    "extinguisher": {"family": "canister", "mechanism": "filtered"},  # own ground sprite is a proper extinguisher (20L, shrunk; see report)
    "fake_lift_light": {"family": "machine", "mechanism": "degenerate"},  # hoist, not a lamp
    "fake_sharp_metal_wreckage": {"family": "blade"},  # sharp wreckage, not an instrument
    "fire_piston": {"family": "small"},  # tube + piston, not a kit box
    "flashlight_mount_wrist": {"family": "small"},  # strap mount only, no lamp; worn art is 2 dots
    "folded_bicycle": {"family": "wheel", "mechanism": "degenerate"},  # 18.5L folded bike; wheel reads identity
    "gambeson_batting": {"family": "garment"},  # folded padding stack, not a white slab (sheet r2)
    "geiger_off": {"family": "device"},  # counter with readout, not a blob
    "geiger_on": {"family": "device"},
    "glass_cutter": {"family": "small"},  # not a powered saw; handtool variant drew a hammer (sheet r2)
    "glass_thermometer": {"family": "long"},  # glass tube; small drew a pink ball (sheet r2)
    "glassblowers_crucible_tool": {"family": "bucket"},  # crucible is a pot, not a flat sheet
    "harmonica_holder": {"family": "small", "mechanism": "filtered"},  # own ground sprite is the harmonica; guitar template wrong
    "honey_scraper": {"family": "small"},  # handtool variant drew a wrench ring (sheet r2)
    "horn_big": {"family": "small"},  # truck horn, not a kit box
    "horn_car": {"family": "small"},
    "horse_tack": {"family": "bag", "mechanism": "degenerate"},  # 7L saddle/bridle bundle, not a kit box
    "inflatable_dragon": {"family": "small"},  # inflatable figure, not a flat sheet
    "inflatable_ghost": {"family": "small"},
    "integrated_ar": {"family": "glasses"},  # AR headset, not a blob
    "integrated_welder": {"family": "kit"},  # bionic welder unit, not a garment
    "jackolantern": {"family": "small"},  # carved pumpkin, not a lantern housing
    "jackolantern_lit": {"family": "small"},
    "jumper_cable_debug": {"family": "kit"},  # cable, like its siblings
    "gelbox": {"family": "flat", "mechanism": "filtered"},  # own ground sprite is the electrophoresis tray (5L, shrunk)

    # --- own worn art beats generic/wrong template ---
    "electric_blanket": {"family": "garment", "mechanism": "garment_worn"},
    "electric_blanket_on": {"family": "garment", "mechanism": "garment_worn"},
    "foodperson_mask": {"mechanism": "garment_worn"},  # 16L costume head; own worn art is exact
    "foodperson_mask_on": {"mechanism": "garment_worn"},
    "helmet_eod": {"mechanism": "garment_worn"},
    "helmet_eod_on": {"mechanism": "garment_worn"},
    "helmet_nomad": {"mechanism": "garment_worn"},  # was filtered hat_cotton (wrong item's sprite)
    "helmet_riding": {"mechanism": "garment_worn"},  # was filtered hat_hard
    "helmet_riot": {"mechanism": "garment_worn"},
    "helmet_riot_raised": {"mechanism": "garment_worn"},
    "helmet_scavenger": {"mechanism": "garment_worn"},  # was filtered mask_gas
    "jacket_eod": {"family": "garment", "mechanism": "garment_worn"},  # was handtool
    "jacket_eod_light": {"family": "garment", "mechanism": "garment_worn"},  # was lamp
    "hairpin": {"family": "small", "mechanism": "template"},  # worn art 2x2px, ground scales to blue blob (sheet r2)

    # --- own ground sprite beats generic template (derive-first rule) ---
    "fan": {"mechanism": "filtered"},  # desk fan portrait (19L, shrunk; see report)
    "fiber_mat": {"mechanism": "filtered"},
    "firecracker_pack": {"mechanism": "filtered"},  # red pack reads; lit sibling already filtered
    "folded_inflatable_boat": {"mechanism": "filtered"},
    "food_processor": {"mechanism": "filtered"},  # (20L, shrunk; see report)
    "forge": {"mechanism": "filtered"},  # electric forge portrait (6L, shrunk)
    "fur_rollmat": {"mechanism": "filtered"},
    "hand_axe": {"family": "small", "mechanism": "filtered"},  # stone axe HEAD only; long template invents a handle
    "handflare": {"mechanism": "filtered"},
    "hd_tow_cable": {"mechanism": "filtered"},  # chain/cable coil, not a kit box
    "hotplate": {"mechanism": "filtered"},  # burner top reads identity
    "kiln": {"mechanism": "filtered"},  # electric kiln portrait (7.5L, shrunk)
    "knife_folding": {"mechanism": "filtered"},  # own sprite is the folded knife

    # --- huge / installed / pseudo items: degenerate flag ---
    "fake_arc_furnace": {"family": "machine", "mechanism": "degenerate"},
    "fake_beverly_shear": {"mechanism": "degenerate"},
    "fake_butcher_rack": {"family": "machine", "mechanism": "degenerate"},
    "fake_char_kiln": {"mechanism": "degenerate"},
    "fake_char_smoker": {"family": "machine", "mechanism": "degenerate"},
    "fake_clay_kiln": {"mechanism": "degenerate"},
    "fake_crafting_tool": {"mechanism": "degenerate"},
    "fake_digester_tank": {"mechanism": "degenerate"},
    "fake_drop_hammer": {"family": "machine", "mechanism": "degenerate"},
    "fake_fireplace": {"family": "machine", "mechanism": "degenerate"},
    "fake_forge": {"mechanism": "degenerate"},
    "fake_lift_heavy": {"family": "machine", "mechanism": "degenerate"},
    "fake_lift_medium": {"family": "machine", "mechanism": "degenerate"},
    "fake_power_tool": {"family": "saw_drill", "mechanism": "degenerate"},
    "fake_stove": {"mechanism": "degenerate"},
    "fake_tire_changer": {"family": "machine", "mechanism": "degenerate"},
    "fake_woodstove": {"mechanism": "degenerate"},
    "fish_trap_basket": {"family": "bucket", "mechanism": "degenerate"},  # 12L basket, not steel jaw trap (sheet r2)
    "folded_wheelchair_generic": {"family": "wheel", "mechanism": "degenerate"},  # 12L; wheel reads identity
    "gas_forge": {"mechanism": "degenerate"},  # 8L
    "heavy_lathe_tool": {"mechanism": "degenerate"},
    "hydraulic_press_tool": {"mechanism": "degenerate"},
    "ice_utility_exoskeleton_off": {"mechanism": "degenerate"},  # 130L; garment template still uses worn art
    "ice_utility_exoskeleton_on": {"mechanism": "degenerate"},
    "jointer_tool": {"family": "machine", "mechanism": "degenerate"},

    # --- round 2, from preview-sheet inspection ---
    # filtered sprite invisible / unreadable at 1x -> template
    "emergency_lockpick": {"family": "key", "mechanism": "template"},  # thin sliver -> key reads lockpick
    "fc_hairpin": {"family": "small", "mechanism": "template"},  # hairpin_filler ground renders invisible
    "filter_paper_qualitative": {"mechanism": "template"},  # white paper on white shirt
    "filter_paper_quantitative": {"mechanism": "template"},
    "fire_drill": {"family": "long", "mechanism": "template"},  # thin sticks -> drill pole
    "fire_drill_large": {"family": "long", "mechanism": "template"},  # was powered-saw box
    "fitness_band": {"family": "small", "mechanism": "template"},  # worn art is a 2px strip
    "gasket_plastic": {"mechanism": "template"},  # plastic_chunk ground invisible on shirt
    "gasket_plastic_set": {"family": "small", "mechanism": "template"},
    # wrong-class template seen on sheet
    "firefly_terrarium": {"family": "lamp"},  # glass jar lamp, not a monitor box (still degenerate)
    "handflare_lit": {"family": "lamp"},  # glowing light source, not a white ball
}


def main():
    with open(os.path.join(HERE, "inputs", "tools_missing_b.json")) as fh:
        records = json.load(fh)
    sids = {r["sid"] for r in records}
    unknown = set(OVERRIDES) - sids
    assert not unknown, f"overrides for sids not in batch: {sorted(unknown)}"
    for rec in records:
        rec.update(OVERRIDES.get(rec["sid"], {}))
    write_batch(
        records,
        os.path.join(
            ROOT,
            "tileset-additions/UltimateCataclysm/pngs_human_body_32x36/overlay/wielded/tools_b",
        ),
        "/home/hatch/workspace/your_files/tools-wielded-drive-2026-12-24",
        "b",
    )


if __name__ == "__main__":
    main()
