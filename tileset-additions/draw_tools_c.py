#!/usr/bin/env python3
"""Batch C (knit_scarf -> rebreather) of the tools wielded-overlay drive.

Loads inputs/tools_missing_c.json, applies per-item classification
overrides where the automatic family/mechanism is wrong for the actual
item, and writes sprites + tools_c.json + preview sheets via the shared
framework in tools_common.py. Deterministic; reruns are byte-identical.
CC BY-SA, as the base tileset additions.
"""
import json, os, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from tools_common import write_batch

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)

# sid -> {family/mechanism} corrections. Reasons:
# - template->filtered: the item's own ground sprite is a compact object
#   portrait (thin/wide bbox or just over the 2.5L gate) and reads as the
#   item in hands far better than a generic template box.
# - garment_worn for masks/NVG/harness: own worn overlay art exists, so
#   the held sprite derives from the item's real art; family stays as the
#   template fallback if the worn art ever goes missing.
# - family swaps: automatic keyword classification picked the wrong
#   object class (e.g. "manual tire changer" -> book).
OVERRIDES = {
    # own ground sprite is the item; template loses identity
    "link_sheet": {"mechanism": "filtered"},         # chainmail sheet sprite
    "metal_funnel": {"mechanism": "filtered"},       # funnel sprite, not bucket
    "metal_smoother": {"mechanism": "filtered"},     # smoother sprite
    "metalworking_tongs": {"mechanism": "filtered"}, # tongs sprite
    "microscope": {"mechanism": "filtered"},         # microscope, not screen box
    "microscope_dissecting": {"mechanism": "filtered"},
    "multi_cooker": {"mechanism": "filtered"},       # cooker portrait sprite
    "multi_cooker_filled": {"mechanism": "filtered"},
    "oxygen_tank": {"mechanism": "filtered"},        # tank sprite
    "plastic_jack_o_lantern": {"mechanism": "filtered"},     # pumpkin sprite
    "plastic_jack_o_lantern_lit": {"mechanism": "filtered"},
    "polisher": {"mechanism": "filtered"},           # polisher sprite, not kit
    "popcan_stove": {"mechanism": "filtered"},       # soda-can stove sprite
    "rake": {"mechanism": "filtered"},               # rake sprite (plastic rake's is a full-tile scene, stays template)
    "large_space_heater": {"mechanism": "filtered"}, # heater portrait sprite
    "large_space_heater_on": {"mechanism": "filtered"},
    # filtered sprite is an invisible speck / wrong colour; template or worn art reads better
    "knit_scarf": {"mechanism": "garment_worn"},       # ground sprite is a green pile; def colour is dark_gray, worn art matches
    "knit_scarf_loose": {"mechanism": "garment_worn"},
    "long_knit_scarf": {"mechanism": "garment_worn"},
    "long_knit_scarf_loose": {"mechanism": "garment_worn"},
    "leather_funnel": {"mechanism": "template"},       # ground sprite is a pale speck; bucket reads as funnel
    "magnifying_glass": {"mechanism": "template", "family": "small"},  # filtered is a green speck
    "matches": {"mechanism": "template"},              # filtered speck; flat matchbook + flame icon reads
    "needle_bone": {"mechanism": "template"},          # filtered hairline, invisible at 1x
    "needle_curved": {"mechanism": "template"},
    "needle_steel": {"mechanism": "template"},
    "needle_wood": {"mechanism": "template"},
    "pipe_glass": {"mechanism": "template", "family": "small"},  # ground sprite reads as an axe
    "plastic_chunk": {"mechanism": "template"},        # filtered white speck; chunk blob reads
    "pliers": {"mechanism": "template"},               # filtered dark speck; handtool reads
    "pliers_locking": {"mechanism": "template"},
    "pocketwatch": {"mechanism": "template"},          # filtered speck
    "puller": {"mechanism": "template"},               # filtered speck
    "radio": {"mechanism": "template"},                # filtered speck; device+antenna reads
    "reading_light": {"mechanism": "template"},        # filtered speck; lamp reads
    "reading_light_on": {"mechanism": "template"},
    # garment_worn crop fails (torso blob / invisible band); bundle template reads as held item.
    # NB family "garment" template itself falls back to worn_bundle, so use bag/small/device.
    "nomad_rig": {"mechanism": "template", "family": "bag"},
    "nomad_rig_on": {"mechanism": "template", "family": "bag"},
    "optical_cloak": {"mechanism": "template", "family": "bag"},   # worn band crop is a dark speck
    "optical_cloak_on": {"mechanism": "template", "family": "bag"},
    "phase_immersion_suit": {"mechanism": "template", "family": "bag"},  # worn crop reads as worn torso
    "phase_immersion_suit_on": {"mechanism": "template", "family": "bag"},
    "powered_earmuffs": {"mechanism": "template", "family": "glasses"},    # worn crop is a torso strap
    "powered_earmuffs_on": {"mechanism": "template", "family": "glasses"},
    "rad_monitor": {"mechanism": "template", "family": "device"},  # worn art is a 2px band, invisible held
    "mask_h20survivorxl_on": {"mechanism": "template"},  # degenerate label is a classification error; same item as siblings
    "rebreather": {"mechanism": "template", "family": "mask"},  # worn crop reads as torso blob; mask template reads as mask
    # wrong object class from keyword classification
    "large_shelter_kit": {"family": "bag"},       # packed shelter bundle
    "large_tent_kit": {"family": "bag"},          # packed tent bundle
    "liq_bandage_spray": {"family": "bottle"},    # spray bottle, not a kit box
    "long_extension_cable": {"family": "small"},  # coiled cord, not a kit box
    "power_cord": {"family": "small"},            # coiled cord
    "makeshift_pressure_cooker": {"family": "bucket"},  # pot, not screen machine
    "mannequin_decoy": {"family": "small"},       # figure, not a machine box
    "manual_tire_changer": {"family": "machine"}, # "manual" fooled it into book
    "menorah": {"family": "lamp"},                # candelabrum
    "metalworking_tongs_bronze": {"family": "handtool"},  # tongs (no ground sprite)
    "nail_puller_bronze": {"family": "handtool"},         # pry tool, not a kit
    "oil_press_manual": {"family": "machine"},    # press, not a book
    "pedal_grindstone": {"family": "wheel"},      # grindstone wheel
    "pin_reamer": {"family": "handtool"},         # awl-like tool
    "planer_tool": {"family": "handtool"},        # hand plane
    "porcelain_urn": {"family": "bottle"},        # urn silhouette, not a kit box
    "portable_stove": {"family": "machine"},      # stove box, not a flat sheet
    "portal": {"family": "device"},               # portal generator gadget
    "powered_earplugs": {"family": "small"},      # tiny plugs, not folded cloth
    "powered_earplugs_on": {"family": "small"},
    "melting_point": {"family": "device"},        # bench apparatus with readout
    "nre_recorder": {"family": "device"},         # recorder gadget
    "pseudo_archery_target_bale": {"family": "flat"},  # target board
    "pseudo_archery_target_box": {"family": "flat"},
    "pseudo_ergometer_mechanical": {"family": "machine"},  # exercise machine
    "pseudo_training_dummy_light": {"family": "small"},    # dummy, not a lamp
    "lycra_patch": {"family": "flat"},            # fabric patch sheet
    "nylon": {"family": "flat"},                  # fabric patch sheet
    "leather_filing": {"family": "flat"},         # sandleather scrap sheet
    "leather_tarp": {"family": "garment"},        # folded tarp stacks, not a plywood board
    "lifestraw": {"family": "bottle"},            # filter tube; filtered sprite is a cyan bar
    "lightstrip_inactive": {"family": "long"},    # LED strip is a strip, not a blob
    "lixa_data": {"family": "card"},              # USB drive card shape
    "mp3_on": {"family": "device"},               # player with screen, not a blob
    "pin_reamer": {"family": "small"},            # tiny awl; handtool head reads as axe
}

def main():
    with open(os.path.join(HERE, "inputs/tools_missing_c.json")) as fh:
        records = json.load(fh)
    known = {r["sid"] for r in records}
    unknown = set(OVERRIDES) - known
    assert not unknown, f"overrides for sids not in batch: {sorted(unknown)}"
    for rec in records:
        rec.update(OVERRIDES.get(rec["sid"], {}))
    write_batch(
        records,
        os.path.join(ROOT, "tileset-additions/UltimateCataclysm/pngs_human_body_32x36/overlay/wielded/tools_c"),
        "/home/hatch/workspace/your_files/tools-wielded-drive-2026-12-24",
        "c",
    )

if __name__ == "__main__":
    main()
