#!/usr/bin/env python3
"""Batch D (rebreather_on -> xl_propane_tank) wielded overlays, 2026-12-24.

Loads inputs/tools_missing_d.json, applies per-item classification
overrides where the automatic family/mechanism is wrong for the actual
item, and renders via the shared tools_common.write_batch.
Deterministic: rerunning produces byte-identical output.

Overrides were chosen after inspecting all five baseline preview sheets:
invisible filtered specks and wrong-object-class templates were
reclassified; items with a usable ground sprite that the classifier
had templated (saxophone, hedge trimmers, welders, shotgun trap,
space heaters, vacuum sealer, water purifier, tailor's kit, sponge) were moved back to filtered derivation.
"""
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
sys.path.insert(0, HERE)

from tools_common import write_batch  # noqa: E402


def _t(family):
    return {"mechanism": "template", "family": family}


def _f(family):
    return {"mechanism": "filtered", "family": family}


# sid -> {"family": ..., "mechanism": ...} overrides.
OVERRIDES = {
    # Rebreather masks: garment_worn crop is an invisible shoulder speck;
    # the item is a mask, so use the mask template.
    "rebreather_on": _t("mask"),
    "rebreather_xl": _t("mask"),
    "rebreather_xl_on": _t("mask"),
    "rebreather_xs": _t("mask"),
    "rebreather_xs_on": _t("mask"),
    # Filtered ground sprites too small to read at 1x (invisible specks).
    "red_pen": _t("small"),
    "ref_lighter": _t("lamp"),  # match ref_lighter_on / ref_lighter_butane
    "ref_matches": _t("flat"),  # matchbox as a flat box, not a speck
    "sandpaper": _t("flat"),  # a sheet, not a tan blob
    "scissors_child": _t("handtool"),  # pliers-prong variant reads as scissors
    "scissors_medical": _t("blade"),
    "scissors_wavy": _t("blade"),
    "small_lighter": _t("lamp"),
    "soldering_iron": _t("handtool"),
    "survival_marker": _t("small"),
    "survival_match": _t("small"),  # ground sprite is a whole matchbox
    "syringe": _t("small"),  # small template carries the medical cross
    "whistle": _t("small"),  # filtered sprite reads as a shoe-like blob
    "sm_extinguisher": _t("canister"),  # filtered extinguisher is a speck
    # Smart watches: garment_worn crop is an invisible wrist speck.
    "smart_watch": _t("small"),
    "smart_watch_adv": _t("small"),
    # Wrong object class in the automatic family.
    "remotevehcontrol": _t("device"),  # controller, not a kit box
    "resonance_measurement_device": _t("device"),  # measuring device
    "rigid_kevlar_plate": _t("flat"),  # plate, not a credit card
    "robofac_test_data": _t("device"),  # I/O recorder, not a ball
    "rock_quern": _t("bucket"),  # stone basin, not a screen machine
    "router_tool": _t("machine"),  # stationary-tool proxy, not a ball
    "RTG_coffee": _t("canister"),  # generator cylinder, not a kit box
    "sarcophagus_access_code": _t("card"),  # paper code, not a diamond
    "scraper_steel": _t("handtool"),  # handled scraper, not a kit box
    "scutcheritem": _t("machine"),  # stationary scutcher, not a ball
    "scythe_fake": _t("long"),  # polearm silhouette, not a kit box
    "sextant": _t("device"),  # hand instrument, not a kit box
    "sigflare_lit": _t("long"),  # flare stick, not a white ball
    "solarpack": _t("bag"),  # backpack, not a screen device
    "solarpack_on": _t("bag"),
    "soldering_iron_portable": _t("handtool"),  # not a flat slab
    "still_lab": _t("bottle"),  # glass distillation apparatus
    "stone_polishing": _t("small"),  # a stone, not a kit box
    "survivor_scope": _t("long"),  # telescope tube, not a screen device
    "tablesaw_tool": _t("saw_drill"),  # table saw, not a red slab
    "telepad": _t("flat"),  # a pad, not a kit box
    "teleporter": _t("device"),
    "thermometer": _t("small"),  # not a screen device
    "throw_extinguisher": _t("canister"),
    "throw_extinguisher_act": _t("canister"),
    "tinderbox_on": _t("kit"),  # match the box read of tinderbox (off)
    "toolset": _t("handtool"),  # integrated multitool, not a torso speck
    "tuba": _t("instrument"),  # brass instrument, not a screen machine
    "vac_mold": _t("machine"),  # vacuum molder, not a kit box
    "vibrator": _t("small"),  # handheld, not a kit box
    "void_spider_test_item": _t("small"),  # effigy, not a card slab
    "vortex": _t("device"),  # vortex device, not a kit box
    "wearable_rx12": _t("device"),  # jet injector system, not folded cloth
    "wood_smoother": _t("handtool"),  # smoothing plane, not a kit box
    # Derive from the item's own ground sprite instead of a generic
    # template (classifier templated these on volume/bbox grounds).
    "saxophone": _f("instrument"),
    "shotgun_trap": _f("trap"),  # bear-trap teeth ring is the wrong trap
    "small_space_heater": _f("kit"),
    "small_space_heater_on": _f("kit"),
    "sponge": _f("small"),  # not a yellow diamond
    "stone_chopper": _t("blade"),  # filtered sprite is an invisible speck
    "tailors_kit": _f("kit"),
    # tongs: filtered sprite reads as a rifle; baseline handtool kept.
    "trimmer_off": _f("saw_drill"),  # hedge trimmer, not a green kit box
    "trimmer_on": _f("saw_drill"),
    "vac_sealer": _f("machine"),
    "water_purifier": _f("device"),
    "welder": _f("kit"),
    "welder_crude": _f("kit"),
}


def main():
    with open(os.path.join(HERE, "inputs", "tools_missing_d.json")) as fh:
        records = json.load(fh)
    unknown = set(OVERRIDES) - {rec["sid"] for rec in records}
    if unknown:
        raise SystemExit(f"override sids not in batch D: {sorted(unknown)}")
    for rec in records:
        override = OVERRIDES.get(rec["sid"])
        if override:
            rec.update(override)
    os.chdir(ROOT)
    write_batch(
        records,
        "tileset-additions/UltimateCataclysm/pngs_human_body_32x36/overlay/wielded/tools_d",
        "/home/hatch/workspace/your_files/tools-wielded-drive-2026-12-24",
        "d",
    )


if __name__ == "__main__":
    main()
