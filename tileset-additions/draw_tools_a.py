#!/usr/bin/env python3
"""Batch A (30gal_firebarrel -> drum_percussion) of the tools wielded-overlay
drive, 2026-12-24. Loads the frozen classification, applies per-item
family/mechanism overrides where the classification is wrong for the actual
item (checked against item names + preview sheets), and renders via the
shared tools_common framework. Deterministic; rerun is byte-identical.
"""
import json, os, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from tools_common import write_batch

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)

# sid -> {family/mechanism} corrections, each with the reason it was made.
OVERRIDES = {
    # Fire barrels are barrels, not canisters.
    "30gal_firebarrel": {"family": "barrel"},
    "55gal_firebarrel": {"family": "barrel"},
    # Pallets of bricks are flat slabs, not machines (no screen/antenna).
    "adobe_pallet_done": {"family": "flat"},
    "adobe_pallet_full": {"family": "flat"},
    # E-cigarette is a small stick, not a bottle.
    "advanced_ecig": {"family": "small"},
    # Alien resin pod is a bulbous pod, not a machine.
    "alien_pod_resin": {"family": "small"},
    # Filtering menpo is a face mask; mask template reads better than a
    # folded-garment bundle of its worn art.
    "armor_star_samurai_mask": {"mechanism": "template", "family": "mask"},
    # Binoculars are twin-lens optics, not a screen device.
    "binoculars": {"family": "glasses"},
    # Blade trap is a trap, not a hand blade.
    "blade_trap": {"family": "trap"},
    # Golden monolith is a slab, not a bot.
    "bot_golden_monolith": {"family": "flat"},
    # Boxcutter is a knife, not a saw/drill.
    "boxcutter": {"family": "blade"},
    # Bubble wrap is a flat sheet, not a bear-trap ring.
    "bubblewrap": {"family": "flat"},
    # Burette is a glass tube/vessel, not a latched kit box.
    "burette": {"family": "bottle"},
    # Electric carvers are carving knives, not kit boxes.
    "carver_off": {"family": "blade"},
    "carver_on": {"family": "blade"},
    # Sandcasting molds are boxes of sand, not screen machines.
    "casting_mold": {"family": "kit"},
    "casting_mold_large": {"family": "kit"},
    "casting_mold_long": {"family": "kit"},
    # Folded butter churn is barrel-shaped, not a machine.
    "churn": {"family": "barrel"},
    # Claw bar is a long pry bar, not a kit box.
    "claw_bar": {"family": "long"},  # pry bar is a long bar; handtool head read as megaphone
    # Concrete-mixer pseudo tool is a machine, not a small blob.
    "concrete_mix_tool": {"family": "machine"},
    # Crystal urn matches clay urn's bucket/vessel shape, not a kit.
    "crystal_urn": {"family": "bucket"},
    # Yule wreath is a ring/blob of greenery, not a kit box.
    "decorative_wreath": {"family": "small"},
    # Drift is a metal punch hand tool, not a kit box.
    "drift": {"family": "handtool"},
    # Percussion drum is a cylinder, not a guitar-shaped instrument.
    "drum_percussion": {"family": "bucket"},
    # --- round 2: after harsh preview-sheet inspection ---
    # Scissors rendered as a huge sword; hand-tool class is closer.
    "altered_scissors": {"family": "handtool"},
    # Harp rendered as a guitar; flat slab + note icon loses less identity.
    "art_harp": {"family": "flat"},
    # Spear's long-template head read as a giant wrench; blade reads closer.
    "art_spear": {"family": "blade"},
    # AR glasses ground sprite shrank to an unreadable dark lump at the
    # waist; glasses template bar reads as eyewear.
    "ar_glasses_advanced": {"mechanism": "template"},
    "ar_glasses_basic": {"mechanism": "template"},
    # Own ground sprites exist and are clean/small, but the bbox filter
    # rejected them (wide-short sprites); template heads read as wrong
    # tools (pliers=mallets, brush/chisel=wrenches). Derive from existing.
    "big_pliers": {"mechanism": "filtered"},
    "brush": {"mechanism": "filtered"},
    "chisel": {"mechanism": "filtered"},
    "boxcutter": {"mechanism": "filtered"},
    "block_and_tackle": {"mechanism": "filtered"},
    "cotton_patchwork": {"mechanism": "filtered"},
    "bathroom_scale": {"mechanism": "filtered"},
    # Bagpipes rendered as a green guitar; own sprite is the right object.
    "bagpipes": {"mechanism": "filtered"},
    # Bow saw rendered as a red chainsaw; own sprite is the right object.
    "bow_saw": {"mechanism": "filtered"},
    # Nailboard trap rendered as a bear-trap ring; own sprite is the board.
    "board_trap": {"mechanism": "filtered"},
    # Wreath was a green blob; own sprite carries the ring identity.
    "decorative_wreath": {"mechanism": "filtered"},
    # Archery target was a plain brown slab (identity lost); own sprite
    # is a small target face. NOTE: this unflags a degenerate-size item.
    "archery_target_box": {"mechanism": "filtered"},
    # Bench vise handtool head read as a megaphone; kit box is neutral.
    "bench_vise": {"family": "kit"},
    # Loose teeth caltrops as a bear-trap ring was wrong scale/class;
    # filtered siblings are tiny loose items.
    "caltrops_teeth": {"family": "small"},
    # Large clay purifier is a clay vessel, not a screen machine.
    "char_purifier_clay": {"family": "bucket"},
}


def main():
    with open(os.path.join(HERE, "inputs/tools_missing_a.json")) as fh:
        records = json.load(fh)
    for rec in records:
        ov = OVERRIDES.get(rec["sid"])
        if ov:
            rec.update(ov)
    write_batch(
        records,
        os.path.join(ROOT, "tileset-additions/UltimateCataclysm/pngs_human_body_32x36/overlay/wielded/tools_a"),
        "/home/hatch/workspace/your_files/tools-wielded-drive-2026-12-24",
        "a",
    )


if __name__ == "__main__":
    main()
