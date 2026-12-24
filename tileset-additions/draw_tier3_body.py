#!/usr/bin/env python3
"""Tier-3 BODY worn overlays (235 items x2 genders).

Derivation rule: every sprite starts from an existing UltimateCataclysm worn
overlay template, masked to the item's `covers` regions, palette-remapped
(luminance shading + dark outlines preserved) to the def color/material, with
material texture (chainmail rings, plate segments, fur streaks, scales, bark,
patchwork, weave) added deterministically. Deterministic: reruns are
byte-identical (no RNG; patterns are pure functions of x,y,sid).
"""
import json, hashlib, pathlib, sys
from PIL import Image, ImageDraw

ROOT = pathlib.Path(__file__).resolve().parent.parent
BASE = ROOT / "fork-src/tilesets/gfx/UltimateCataclysm/pngs_human_body_32x36/overlay/worn"
SKIN = ROOT / "fork-src/tilesets/gfx/UltimateCataclysm/pngs_human_body_plus_32x48/overlay/skin"
OUT = ROOT / "tileset-additions/UltimateCataclysm/pngs_human_body_32x36/overlay/worn/tier3_body"
W, H = 32, 36

ITEMS_JSON = r'''[["2lcanteen", "2.5 L canteen", "dark_gray", ["plastic"], ["torso"]], ["abaya", "abaya", "dark_gray", ["cotton"], ["arm_l", "arm_r", "leg_l", "leg_r", "torso"]], ["armguard_metal_sheets_shoulders", "pair of mild steel sheet metal pauldrons", "light_gray", ["lc_steel"], ["arm_l", "arm_r"]], ["armor_cardboard_cuirass", "cardboard cuirass", "brown_yellow", ["cardboard", "paper"], ["torso"]], ["armor_junk_plate", "junk ornamental plate armor", "light_gray", ["budget_steel", "leather"], ["arm_l", "arm_r", "leg_l", "leg_r", "torso"]], ["armor_star_samurai", "ry\u016bsei battle kit", "dark_gray", ["unobtanium", "superalloy"], ["torso"]], ["armor_star_samurai_legs", "ry\u016bsei hai-date", "dark_gray", [], ["leg_l", "leg_r"]], ["armor_star_samurai_shoulder", "ry\u016bsei kote", "dark_gray", [], ["arm_l", "arm_r"]], ["armor_star_samurai_torso", "ry\u016bsei d\u014d", "dark_gray", [], ["head", "torso"]], ["armor_xl_scrapsuit", "scrap suit", "light_gray", ["budget_steel", "cotton"], ["arm_l", "arm_r", "leg_l", "leg_r", "torso"]], ["armor_xs_scrapsuit", "scrap suit", "light_gray", ["budget_steel", "cotton"], ["arm_l", "arm_r", "leg_l", "leg_r", "torso"]], ["bagpipes", "bagpipes", "green", ["leather", "wood"], ["torso"]], ["ballistic_vest_light_operator", "light ballistic vest (shoulder pouch)", "light_gray", ["nylon", "kevlar_layered"], ["torso"]], ["ballistic_vest_light_pouches", "light ballistic vest (storage pouch)", "light_gray", ["nylon", "kevlar_layered"], ["torso"]], ["bat_anklet", "bat charm anklet", "red", ["plastic", "cotton"], ["foot_l", "foot_r"]], ["belt223", "5.56x45mm ammo belt", "light_gray", ["steel"], ["torso"]], ["belt308", "7.62x51mm ammo belt", "light_gray", ["steel"], ["torso"]], ["belt50", ".50 BMG ammo belt", "light_gray", ["steel"], ["torso"]], ["bindle", "bindle", "light_gray", ["cotton", "wood"], ["arm_l", "arm_r", "hand_l", "hand_r"]], ["bottle_gourd", "bottle gourd", "brown", ["wood"], ["torso"]], ["canteen", "plastic canteen", "green", ["plastic"], ["leg_l", "leg_r"]], ["canteen_wood", "wooden canteen", "brown", ["wood"], ["torso"]], ["cape_sci_fi", "heraldic cape", "blue", ["nanotubes"], ["arm_l", "arm_r", "torso"]], ["ch_armguard_metal_sheets_shoulders", "pair of hardened sheet metal pauldrons", "light_gray", ["ch_steel"], ["arm_l", "arm_r"]], ["ch_chainmail_aventail", "hardened steel chainmail aventail", "light_red", ["lc_steel_chain"], ["arm_l", "arm_r", "head", "mouth"]], ["ch_chestguard_metal_sheets_light", "hardened light sheet metal chest guard", "light_gray", ["ch_steel"], ["torso"]], ["ch_esapi_plate", "hard ESAPI plate", "dark_gray", [], ["torso"]], ["ch_esbi_plate", "hard ESBI plate", "dark_gray", [], ["torso"]], ["ch_legguard_metal_sheets_hip", "hardened sheet metal skirt", "light_gray", ["lc_steel"], ["leg_l", "leg_r"]], ["chestguard_metal_sheets_light", "light sheet metal chest guard", "light_gray", ["lc_steel"], ["torso"]], ["combat_exoskeleton_armor_arm_heavy", "heavy combat exoskeleton arm armor", null, [], ["arm_l", "arm_r", "hand_l", "hand_r"]], ["combat_exoskeleton_armor_arm_heavy_reinforced", "reinforced heavy combat exoskeleton arm armor", null, [], ["arm_l", "arm_r", "hand_l", "hand_r"]], ["combat_exoskeleton_armor_arm_light", "light combat exoskeleton arm armor", null, [], ["arm_l", "arm_r", "hand_l", "hand_r"]], ["combat_exoskeleton_armor_arm_light_reinforced", "reinforced light combat exoskeleton arm armor", null, [], ["arm_l", "arm_r", "hand_l", "hand_r"]], ["combat_exoskeleton_armor_arm_medium", "medium combat exoskeleton arm armor", null, [], ["arm_l", "arm_r", "hand_l", "hand_r"]], ["combat_exoskeleton_armor_arm_medium_reinforced", "reinforced medium combat exoskeleton arm armor", null, [], ["arm_l", "arm_r", "hand_l", "hand_r"]], ["combat_exoskeleton_armor_leg_heavy", "heavy combat exoskeleton leg armor", null, [], ["foot_l", "foot_r", "leg_l", "leg_r"]], ["combat_exoskeleton_armor_leg_heavy_reinforced", "reinforced heavy combat exoskeleton leg armor", null, [], ["foot_l", "foot_r", "leg_l", "leg_r"]], ["combat_exoskeleton_armor_leg_light", "light combat exoskeleton leg armor", null, [], ["foot_l", "foot_r", "leg_l", "leg_r"]], ["combat_exoskeleton_armor_leg_light_reinforced", "reinforced light combat exoskeleton leg armor", null, [], ["foot_l", "foot_r", "leg_l", "leg_r"]], ["combat_exoskeleton_armor_leg_medium", "medium combat exoskeleton leg armor", null, [], ["foot_l", "foot_r", "leg_l", "leg_r"]], ["combat_exoskeleton_armor_leg_medium_reinforced", "reinforced medium combat exoskeleton leg armor", null, [], ["foot_l", "foot_r", "leg_l", "leg_r"]], ["combat_exoskeleton_armor_torso_heavy", "heavy combat exoskeleton torso armor", null, [], ["torso"]], ["combat_exoskeleton_armor_torso_heavy_reinforced", "reinforced heavy combat exoskeleton torso armor", null, [], ["torso"]], ["combat_exoskeleton_armor_torso_light", "light combat exoskeleton torso armor", null, [], ["torso"]], ["combat_exoskeleton_armor_torso_light_reinforced", "reinforced light combat exoskeleton torso armor", null, [], ["torso"]], ["combat_exoskeleton_armor_torso_medium", "medium combat exoskeleton torso armor", null, [], ["torso"]], ["combat_exoskeleton_armor_torso_medium_reinforced", "reinforced medium combat exoskeleton torso armor", null, [], ["torso"]], ["compositebow", "composite bow (heavy)", "yellow", ["wood", "bone"], ["torso"]], ["cuffs", "pair of cuffs", "light_gray", ["cotton"], ["arm_l", "arm_r"]], ["debug_energy_shield", "weak energy shield", "blue", ["ballistic_shield"], ["arm_l", "arm_r", "eyes", "foot_l", "foot_r", "hand_l", "hand_r", "head", "leg_l", "leg_r", "mouth", "torso"]], ["deltoid_plates", "deltoid ballistic plates", "light_gray", ["thermo_resin"], ["arm_l", "arm_r"]], ["denim_overalls", "pair of denim overalls", "light_blue", ["denim"], ["leg_l", "leg_r", "torso"]], ["destroyed_large_ceramic_plate", "compromised ceramic front plate", "dark_gray", ["damaged_ceramic"], ["torso"]], ["destroyed_medium_ceramic_plate", "compromised ceramic side plate", "dark_gray", ["damaged_ceramic"], ["torso"]], ["electric_blanket_on", "electric blanket (on)", "brown", ["nylon"], ["arm_l", "arm_r", "foot_l", "foot_r", "hand_l", "hand_r", "leg_l", "leg_r", "torso"]], ["emer_blanket", "emergency blanket", "light_gray", ["plastic"], ["arm_l", "arm_r", "foot_l", "foot_r", "hand_l", "hand_r", "leg_l", "leg_r", "torso"]], ["eod_plate", "EOD fragmentation plate", "dark_gray", ["kevlar", "plastic_pad", "thermo_resin", "qt_steel"], ["torso"]], ["esapi_plate", "ESAPI ballistic plate", "dark_gray", ["ceramic"], ["torso"]], ["esbi_plate", "ESBI ballistic plate", "dark_gray", ["ceramic"], ["torso"]], ["flamethrower", "M9-7 flamethrower", "light_gray", [], ["torso"]], ["flask_hip", "hip flask", "light_gray", ["steel"], ["leg_l", "leg_r"]], ["flower_anklet", "flower charm anklet", "pink", ["plastic", "cotton"], ["foot_l", "foot_r"]], ["folding_poncho", "rain poncho", "yellow", ["vinyl"], ["arm_l", "arm_r", "torso"]], ["foot_protectors_eod", "EOD foot protectors (pair)", "light_gray", ["plastic_pad", "nomex"], ["foot_l", "foot_r"]], ["fursuit", "fursuit", "light_gray", ["cotton", "faux_fur"], ["arm_l", "arm_r", "eyes", "head", "leg_l", "leg_r", "mouth", "torso"]], ["gold_anklet", "gold anklet", "yellow", ["gold"], ["foot_l", "foot_r"]], ["gold_toe_ring", "gold toe ring", "yellow", ["gold"], ["foot_l", "foot_r"]], ["grapnel", "grappling hook", "light_gray", ["cotton", "steel"], ["torso"]], ["greatbow_meteor", "blackwood greatbow", "yellow", ["wood", "monolith_heavy"], ["torso"]], ["hc_chainmail_aventail", "high steel chainmail aventail", "light_red", ["lc_steel_chain"], ["arm_l", "arm_r", "head", "mouth"]], ["hc_esapi_plate", "high ESAPI plate", "dark_gray", [], ["torso"]], ["hc_esbi_plate", "high ESBI plate", "dark_gray", [], ["torso"]], ["heavy_flashlight", "heavy-duty flashlight (off)", "blue", ["thermo_resin", "aluminum"], ["torso"]], ["heavy_flashlight_on", "heavy-duty flashlight (on)", "blue", ["thermo_resin", "aluminum"], ["torso"]], ["heavy_steel_ballistic_plate", "heavy steel ballistic plate", "dark_gray", ["qt_steel", "nylon"], ["torso"]], ["hide_bag", "hide bag", "pink", ["flesh"], ["arm_l", "arm_r", "hand_l", "hand_r"]], ["hide_tainted_bag", "tainted hide bag", "pink", ["flesh"], ["arm_l", "arm_r", "hand_l", "hand_r"]], ["hijab", "hijab", "dark_gray", ["cotton"], ["arm_l", "arm_r", "head"]], ["holo_cloak", "hologram cloak", "light_gray", ["superalloy"], ["arm_l", "arm_r", "head", "leg_l", "leg_r", "torso"]], ["ice_utility_exoskeleton_off", "ICE utility exoskeleton", "dark_gray", ["steel", "plastic"], ["arm_l", "arm_r", "foot_l", "foot_r", "hand_l", "hand_r", "leg_l", "leg_r", "torso"]], ["integrated_bark", "protective bark", "brown", ["mut_wood"], ["arm_l", "arm_r", "foot_l", "foot_r", "hand_l", "hand_r", "head", "leg_l", "leg_r", "torso"]], ["integrated_bark2_a", "distributed bark", "brown", ["mut_wood"], ["arm_l", "arm_r", "foot_l", "foot_r", "hand_l", "hand_r", "head", "leg_l", "leg_r", "torso"]], ["integrated_bark2_b", "consolidated bark", "brown", ["mut_wood"], ["arm_l", "arm_r", "foot_l", "foot_r", "hand_l", "hand_r", "head", "leg_l", "leg_r", "torso"]], ["integrated_bark2_c", "latticed bark", "brown", ["mut_wood"], ["arm_l", "arm_r", "eyes", "foot_l", "foot_r", "hand_l", "hand_r", "head", "leg_l", "leg_r", "mouth", "torso"]], ["integrated_carapace", "sclerotin carapace", "brown", ["sclerotin"], ["arm_l", "arm_r", "foot_l", "foot_r", "head", "leg_l", "leg_r", "torso"]], ["integrated_carapace_molted", "fresh sclerotin carapace", "brown", ["leather_arthropod"], ["arm_l", "arm_r", "foot_l", "foot_r", "head", "leg_l", "leg_r", "torso"]], ["integrated_chitin", "epicuticle", "green", ["leather_arthropod"], ["arm_l", "arm_r", "foot_l", "foot_r", "hand_l", "hand_r", "head", "leg_l", "leg_r", "mouth", "torso"]], ["integrated_chitin2", "chitin carapace", "dark_gray", ["chitin"], ["arm_l", "arm_r", "foot_l", "foot_r", "hand_l", "hand_r", "head", "leg_l", "leg_r", "torso"]], ["integrated_chitin2_molted", "fresh chitin carapace", "dark_gray", ["leather_arthropod"], ["arm_l", "arm_r", "foot_l", "foot_r", "hand_l", "hand_r", "head", "leg_l", "leg_r", "torso"]], ["integrated_chitin3", "sclerotin plate", "brown", ["sclerotin"], ["arm_l", "arm_r", "foot_l", "foot_r", "head", "leg_l", "leg_r", "torso"]], ["integrated_chitin3_molted", "fresh sclerotin plate", "brown", ["leather_arthropod"], ["arm_l", "arm_r", "foot_l", "foot_r", "head", "leg_l", "leg_r", "torso"]], ["integrated_feathers", "feathers", "white", ["mut_feather"], ["arm_l", "arm_r", "foot_l", "foot_r", "hand_l", "hand_r", "head", "leg_l", "leg_r", "torso"]], ["integrated_feline_fur", "sleek fur", "brown", ["mut_fur"], ["arm_l", "arm_r", "foot_l", "foot_r", "hand_l", "hand_r", "head", "leg_l", "leg_r", "mouth", "torso"]], ["integrated_fishscales", "sleek scales", "light_red", ["flesh", "mut_scales"], ["arm_l", "arm_r", "foot_l", "foot_r", "hand_l", "hand_r", "head", "leg_l", "leg_r", "mouth", "torso"]], ["integrated_fur", "fur", "light_gray", ["mut_fur"], ["arm_l", "arm_r", "foot_l", "foot_r", "hand_l", "hand_r", "head", "leg_l", "leg_r", "mouth", "torso"]], ["integrated_lightfur", "light fur", "white", ["mut_fur"], ["arm_l", "arm_r", "foot_l", "foot_r", "hand_l", "hand_r", "head", "leg_l", "leg_r", "mouth", "torso"]], ["integrated_lupine_fur", "gray fur", "dark_gray", ["mut_fur"], ["arm_l", "arm_r", "foot_l", "foot_r", "hand_l", "hand_r", "head", "leg_l", "leg_r", "mouth", "torso"]], ["integrated_lupine_fur_summer", "summer coat", "dark_gray", ["mut_fur"], ["arm_l", "arm_r", "foot_l", "foot_r", "hand_l", "hand_r", "head", "leg_l", "leg_r", "mouth", "torso"]], ["integrated_patchskin1", "jumbled skin", "light_red", ["leather", "mut_fur", "leather_arthropod", "wool", "hflesh"], ["arm_l", "arm_r", "foot_l", "foot_r", "hand_l", "hand_r", "head", "leg_l", "leg_r", "torso"]], ["integrated_patchskin2", "patchwork skin", "light_red", ["leather", "bone", "mut_fur", "acidchitin", "leather_arthropod", "wool", "flesh"], ["arm_l", "arm_r", "foot_l", "foot_r", "hand_l", "hand_r", "head", "leg_l", "leg_r", "torso"]], ["integrated_patchskin3", "patchwork armor", "light_red", ["leather", "alien_carapace", "mut_bone", "mut_fur", "iflesh", "acidchitin", "leather_arthropod", "wool", "flesh"], ["arm_l", "arm_r", "foot_l", "foot_r", "hand_l", "hand_r", "head", "leg_l", "leg_r", "torso"]], ["integrated_plantskin", "phelloderm", "light_green", ["mut_wood", "veggy"], ["arm_l", "arm_r", "foot_l", "foot_r", "hand_l", "hand_r", "head", "leg_l", "leg_r", "torso"]], ["integrated_reptilescales", "thick scales", "light_red", ["leather", "mut_scales", "mut_bone"], ["arm_l", "arm_r", "foot_l", "foot_r", "hand_l", "hand_r", "head", "leg_l", "leg_r", "mouth", "torso"]], ["integrated_scales", "scales", "light_red", ["flesh", "mut_scales"], ["arm_l", "arm_r", "foot_l", "foot_r", "hand_l", "hand_r", "head", "leg_l", "leg_r", "mouth", "torso"]], ["integrated_shell", "shell", "magenta", ["chitin_light"], ["torso"]], ["integrated_shell2", "roomy shell", "magenta", ["chitin_light"], ["torso"]], ["integrated_shell3", "nacreous shell", "magenta", ["mut_bone"], ["torso"]], ["integrated_sparse_scales", "sparse scales", "light_red", ["hflesh", "mut_scales"], ["arm_l", "arm_r", "foot_l", "foot_r", "hand_l", "hand_r", "head", "leg_l", "leg_r", "torso"]], ["integrated_ursine_fur", "shaggy fur", "dark_gray", ["mut_fur"], ["arm_l", "arm_r", "foot_l", "foot_r", "hand_l", "hand_r", "head", "leg_l", "leg_r", "mouth", "torso"]], ["integrated_ursine_fur_summer", "scruffy fur", "dark_gray", ["mut_fur"], ["arm_l", "arm_r", "foot_l", "foot_r", "hand_l", "hand_r", "head", "leg_l", "leg_r", "mouth", "torso"]], ["iotv_groin_plate", "ballistic groin protector", "dark_gray", ["kevlar_layered", "nylon"], ["leg_l", "leg_r"]], ["iotv_shoulder_plate", "pair of ballistic shoulder protectors", "dark_gray", ["kevlar_layered", "nylon"], ["arm_l", "arm_r"]], ["jacket_eod_light", "tactical EOD jacket", "light_gray", ["kevlar", "plastic_pad", "nomex"], ["arm_l", "arm_r", "torso"]], ["jacket_ninja", "ninja jacket", "dark_gray", ["cotton"], ["arm_l", "arm_r", "hand_l", "hand_r", "leg_l", "leg_r", "torso"]], ["jacket_varsity", "varsity jacket", null, ["cotton"], ["arm_l", "arm_r", "torso"]], ["lame_foil", "lam\u00e9 (foil)", "light_gray", ["cotton", "budget_steel"], ["torso"]], ["lame_saber", "lam\u00e9 (saber)", "light_gray", ["cotton", "budget_steel"], ["arm_l", "arm_r", "torso"]], ["lanyard", "lanyard", "white", ["plastic"], ["torso"]], ["lc_chainmail_aventail", "mild steel chainmail aventail", "light_red", ["lc_steel_chain"], ["arm_l", "arm_r", "head", "mouth"]], ["lc_esapi_plate", "mild ESAPI plate", "dark_gray", [], ["torso"]], ["lc_esbi_plate", "mild ESBI plate", "dark_gray", [], ["torso"]], ["legguard_metal_sheets_hip", "sheet metal skirt", "light_gray", ["lc_steel"], ["leg_l", "leg_r"]], ["legrig_wetsuit", "pair of diving pouches", "dark_gray", ["neoprene", "nylon", "nylon_2"], ["leg_l", "leg_r"]], ["leotard", "leotard", "dark_gray", ["lycra"], ["torso"]], ["longbow", "longbow", "yellow", ["wood"], ["torso"]], ["makeshift_stethoscope", "makeshift stethoscope", "dark_gray", ["plastic"], ["torso"]], ["mc_chainmail_aventail", "medium steel chainmail aventail", "light_red", ["lc_steel_chain"], ["arm_l", "arm_r", "head", "mouth"]], ["mc_esapi_plate", "medium ESAPI plate", "dark_gray", [], ["torso"]], ["mc_esbi_plate", "medium ESBI plate", "dark_gray", [], ["torso"]], ["migo_plate", "iridescent carapace plate", "dark_gray", ["alien_carapace", "flesh"], ["torso"]], ["migo_plate_naked", "plate of scarred flesh", "dark_gray", ["flesh"], ["torso"]], ["migo_plate_overgrown", "overgrown iridescent carapace plate", "dark_gray", ["alien_carapace", "flesh"], ["torso"]], ["migo_plate_undergrown", "undergrown iridescent carapace plate", "dark_gray", ["alien_carapace", "flesh"], ["torso"]], ["migo_sideplate", "iridescent carapace side plate", "dark_gray", ["alien_carapace", "flesh"], ["torso"]], ["migo_sideplate_naked", "small plate of scarred flesh", "dark_gray", ["flesh"], ["torso"]], ["migo_sideplate_overgrown", "overgrown iridescent carapace side plate", "dark_gray", ["alien_carapace", "flesh"], ["torso"]], ["migo_sideplate_undergrown", "undergrown iridescent carapace side plate", "dark_gray", ["alien_carapace", "flesh"], ["torso"]], ["net_backpack", "net backpack", "green", ["cotton"], ["torso"]], ["niqab", "niqab", "dark_gray", ["cotton"], ["arm_l", "arm_r", "head", "mouth"]], ["plastic_shopping_bag", "plastic shopping bag", "white", ["plastic"], ["arm_l", "arm_r", "hand_l", "hand_r"]], ["plastron_cotton", "underarm protector", "white", ["cotton"], ["torso"]], ["plastron_plastic", "plastic chest protector", "white", ["plastic"], ["torso"]], ["poncho_makeshift", "makeshift poncho", "dark_gray", ["vinyl"], ["torso"]], ["qt_chainmail_aventail", "tempered steel chainmail aventail", "light_red", ["lc_steel_chain"], ["arm_l", "arm_r", "head", "mouth"]], ["qt_esapi_plate", "tempered ESAPI plate", "dark_gray", [], ["torso"]], ["qt_esbi_plate", "tempered ESBI plate", "dark_gray", [], ["torso"]], ["recurbow", "modern recurve bow", "yellow", ["steel", "fiberglass"], ["torso"]], ["reflexbow", "composite bow (light)", "yellow", ["wood"], ["torso"]], ["reflexrecurvebow", "Olympic style target bow", "yellow", ["wood"], ["torso"]], ["rm451_flamethrower", "DARPA flamethrower", "light_gray", ["aluminum", "carbonfiber"], ["torso"]], ["robofac_basic_mantle", "Hub 01 prototype mantle", "dark_gray", [], ["arm_l", "arm_r", "torso"]], ["robofac_basic_skirt", "Hub 01 prototype skirt", "dark_gray", [], ["leg_l", "leg_r"]], ["robofac_kevlar_mantle", "Hub 01 ballistic mantle", "dark_gray", [], ["arm_l", "arm_r", "torso"]], ["robofac_kevlar_skirt", "Hub 01 ballistic skirt", "dark_gray", [], ["leg_l", "leg_r"]], ["robofac_military_mantle", "Hub 01 soldier mantle", "dark_gray", [], ["arm_l", "arm_r", "torso"]], ["robofac_military_skirt", "Hub 01 soldier skirt", "dark_gray", [], ["leg_l", "leg_r"]], ["robofac_nomex_mantle", "Hub 01 turnout mantle", "dark_gray", [], ["arm_l", "arm_r", "torso"]], ["robofac_nomex_skirt", "Hub 01 turnout skirt", "dark_gray", [], ["leg_l", "leg_r"]], ["robofac_rubber_mantle", "Hub 01 kinetic mantle", "dark_gray", [], ["arm_l", "arm_r", "torso"]], ["robofac_rubber_skirt", "Hub 01 kinetic skirt", "dark_gray", [], ["leg_l", "leg_r"]], ["rope_30", "long rope", "light_gray", ["cotton"], ["torso"]], ["rope_6", "short rope", "light_gray", ["cotton"], ["torso"]], ["rope_loop", "loop of rope", "light_gray", ["cotton"], ["torso"]], ["rope_makeshift_30", "long cordage rope", "light_green", ["dry_plant"], ["torso"]], ["rope_makeshift_6", "short cordage rope", "light_green", ["dry_plant"], ["torso"]], ["saxophone", "saxophone", "yellow", ["brass"], ["torso"]], ["scrap_esapi_plate", "scrap ESAPI plate", "dark_gray", ["budget_steel"], ["torso"]], ["scrap_esbi_plate", "scrap ESBI plate", "dark_gray", ["budget_steel"], ["torso"]], ["seatbelt", "seat belt", "light_gray", ["nylon"], ["torso"]], ["selfbow", "survival bow", "yellow", ["wood"], ["torso"]], ["shark_suit", "sharksuit", "light_red", ["lc_steel_chain"], ["arm_l", "arm_r", "foot_l", "foot_r", "hand_l", "hand_r", "head", "leg_l", "leg_r", "torso"]], ["shark_suit_faraday", "faraday sharksuit", "light_red", ["lc_steel_chain"], ["arm_l", "arm_r", "foot_l", "foot_r", "hand_l", "hand_r", "head", "leg_l", "leg_r", "torso"]], ["shortbow", "short bow", "yellow", ["wood"], ["torso"]], ["shotbelt_20", "20-round shotshell belt", "light_gray", ["cotton"], ["torso"]], ["shoulder_strap", "adjustable sling", "green", ["nylon"], ["torso"]], ["shoulder_strap_front", "adjustable sling (front)", "green", ["nylon"], ["torso"]], ["shoulder_strap_simple", "two point sling", "green", ["cotton"], ["torso"]], ["silver_anklet", "silver anklet", "light_gray", ["silver"], ["foot_l", "foot_r"]], ["silver_toe_ring", "silver toe ring", "light_gray", ["silver"], ["foot_l", "foot_r"]], ["sinister_gown", "sinister gown", "light_red", ["cotton"], ["arm_l", "arm_r", "leg_l", "leg_r", "torso"]], ["solarpack", "solar backpack (folded)", "light_gray", ["glass", "steel"], ["torso"]], ["solarpack_on", "solar backpack (unfolded)", "blue", ["glass", "steel"], ["torso"]], ["stab_plate", "soft stab panel", "dark_gray", ["kevlar", "nylon"], ["torso"]], ["steel_ballistic_plate", "steel ballistic plate", "dark_gray", ["qt_steel", "nylon"], ["torso"]], ["stethoscope", "stethoscope", "dark_gray", ["plastic", "aluminum"], ["torso"]], ["stock_mauser", "Mauser C96 stock", "brown", ["wood"], ["leg_l", "leg_r"]], ["straw_basket", "straw basket", "light_gray", ["paper"], ["arm_l", "arm_r", "hand_l", "hand_r"]], ["takedown_recurbow", "takedown recurve bow", "light_gray", ["steel", "fiberglass"], ["torso"]], ["tallit_gadol", "tallit gadol", "blue", ["wool"], ["arm_l", "arm_r", "torso"]], ["tefillin_hand_l", "tefillin (left arm)", "light_gray", ["leather"], ["arm_l", "hand_l"]], ["tefillin_hand_r", "tefillin (right arm)", "light_gray", ["leather"], ["arm_l", "hand_l"]], ["thermal_outfit", "thermal electric outfit", "light_gray", ["cotton"], ["arm_l", "arm_r", "foot_l", "foot_r", "hand_l", "hand_r", "head", "leg_l", "leg_r", "mouth", "torso"]], ["thermal_outfit_on", "thermal electric outfit (on)", "light_gray", ["cotton"], ["arm_l", "arm_r", "foot_l", "foot_r", "hand_l", "hand_r", "head", "leg_l", "leg_r", "mouth", "torso"]], ["thermal_shirt", "thermal shirt", "dark_gray", ["lycra"], ["arm_l", "arm_r", "torso"]], ["thermal_socks", "pair of thermal electric socks", "light_gray", ["cotton"], ["foot_l", "foot_r"]], ["thermal_socks_on", "pair of thermal electric socks (on)", "light_gray", ["cotton"], ["foot_l", "foot_r"]], ["thermal_suit", "thermal electric suit", "light_gray", ["cotton"], ["arm_l", "arm_r", "leg_l", "leg_r", "torso"]], ["thermal_suit_on", "thermal electric suit (on)", "light_gray", ["cotton"], ["arm_l", "arm_r", "leg_l", "leg_r", "torso"]], ["toecaps", "toecaps (pair)", "brown", ["plastic", "steel"], ["foot_l", "foot_r"]], ["trousers_eod_light", "tactical EOD trousers", "light_gray", ["kevlar", "nomex"], ["leg_l", "leg_r"]], ["tuba", "tuba", "yellow", ["brass"], ["torso"]], ["unitard", "unitard", "dark_gray", ["lycra"], ["leg_l", "leg_r", "torso"]], ["utility_exoskeleton_off", "battery powered utility exoskeleton", "dark_gray", ["steel", "plastic"], ["arm_l", "arm_r", "foot_l", "foot_r", "hand_l", "hand_r", "leg_l", "leg_r", "torso"]], ["vine_30", "long vine", "light_green", ["dry_plant"], ["torso"]], ["vine_6", "short vine", "light_green", ["dry_plant"], ["torso"]], ["wallet_travel", "travel wallet", "dark_gray", ["plastic", "leather"], ["torso"]], ["waterskin", "small waterskin", "brown", ["leather"], ["leg_l", "leg_r"]], ["waterskin2", "waterskin", "brown", ["leather"], ["torso"]], ["waterskin3", "large waterskin", "brown", ["leather"], ["torso"]], ["wearable_camera", "wearable camera", "blue", ["plastic", "steel"], ["torso"]], ["wearable_camera_pro", "wearable professional camera", "yellow", ["plastic", "steel"], ["torso"]], ["whistle", "whistle", "light_gray", ["steel", "cotton"], ["torso"]], ["wicker_backpack", "wicker backpack", "green", ["dry_plant"], ["torso"]], ["woodgreatbow", "wooden greatbow", "yellow", ["wood"], ["torso"]], ["woven_anklet", "woven anklet", "green", ["cotton"], ["foot_l", "foot_r"]], ["xl_cestus", "cestus", "light_gray", ["leather", "steel"], ["arm_l", "arm_r", "hand_l", "hand_r"]], ["xl_ch_chainmail_aventail", "hardened steel chainmail aventail", "light_red", ["lc_steel_chain"], ["arm_l", "arm_r", "head", "mouth"]], ["xl_hc_chainmail_aventail", "high steel chainmail aventail", "light_red", ["lc_steel_chain"], ["arm_l", "arm_r", "head", "mouth"]], ["xl_lc_chainmail_aventail", "mild steel chainmail aventail", "light_red", ["lc_steel_chain"], ["arm_l", "arm_r", "head", "mouth"]], ["xl_mc_chainmail_aventail", "medium steel chainmail aventail", "light_red", ["lc_steel_chain"], ["arm_l", "arm_r", "head", "mouth"]], ["xl_qt_chainmail_aventail", "tempered steel chainmail aventail", "light_red", ["lc_steel_chain"], ["arm_l", "arm_r", "head", "mouth"]], ["xl_shark_suit", "sharksuit", "light_red", ["lc_steel_chain"], ["arm_l", "arm_r", "foot_l", "foot_r", "hand_l", "hand_r", "head", "leg_l", "leg_r", "torso"]], ["xl_shark_suit_faraday", "faraday sharksuit", "light_red", ["lc_steel_chain"], ["arm_l", "arm_r", "foot_l", "foot_r", "hand_l", "hand_r", "head", "leg_l", "leg_r", "torso"]], ["xl_wetsuit", "wetsuit", "dark_gray", ["neoprene", "nylon"], ["arm_l", "arm_r", "leg_l", "leg_r", "torso"]], ["xs_cestus", "cestus", "light_gray", ["leather", "steel"], ["arm_l", "arm_r", "hand_l", "hand_r"]], ["xs_ch_chainmail_aventail", "hardened steel chainmail aventail", "light_red", ["lc_steel_chain"], ["arm_l", "arm_r", "head", "mouth"]], ["xs_hc_chainmail_aventail", "high steel chainmail aventail", "light_red", ["lc_steel_chain"], ["arm_l", "arm_r", "head", "mouth"]], ["xs_lc_chainmail_aventail", "mild steel chainmail aventail", "light_red", ["lc_steel_chain"], ["arm_l", "arm_r", "head", "mouth"]], ["xs_mc_chainmail_aventail", "medium steel chainmail aventail", "light_red", ["lc_steel_chain"], ["arm_l", "arm_r", "head", "mouth"]], ["xs_qt_chainmail_aventail", "tempered steel chainmail aventail", "light_red", ["lc_steel_chain"], ["arm_l", "arm_r", "head", "mouth"]], ["xs_shark_suit", "sharksuit", "light_red", ["lc_steel_chain"], ["arm_l", "arm_r", "foot_l", "foot_r", "hand_l", "hand_r", "head", "leg_l", "leg_r", "torso"]], ["xs_shark_suit_faraday", "faraday sharksuit", "light_red", ["lc_steel_chain"], ["arm_l", "arm_r", "foot_l", "foot_r", "hand_l", "hand_r", "head", "leg_l", "leg_r", "torso"]], ["xs_wetsuit", "wetsuit", "dark_gray", ["neoprene", "nylon"], ["arm_l", "arm_r", "leg_l", "leg_r", "torso"]], ["zentai", "zentai", "dark_gray", ["lycra"], ["arm_l", "arm_r", "eyes", "foot_l", "foot_r", "hand_l", "hand_r", "head", "leg_l", "leg_r", "mouth", "torso"]]]'''
ITEMS = json.loads(ITEMS_JSON)  # [sid, name, color, materials, covers]

# ---- templates: key -> (male path, female path) relative to BASE ----
T = {
 "tshirt": ("shirts/overlay_male_worn_tshirt.png", "shirts/overlay_female_worn_tshirt.png"),
 "longshirt": ("shirts/longshirt_m.png", "shirts/longshirt_f.png"),
 "compression": ("shirts/compression_top_m.png", "shirts/compression_top_f.png"),
 "jeans": ("trousers/jeans_m.png", "trousers/jeans_f.png"),
 "pants": ("trousers/pants_m.png", "trousers/pants_f.png"),
 "kevlar": ("armour_modern/kevlar_m.png", "armour_modern/kevlar_f.png"),
 "vest_light": ("armour_modern/overlay_male_worn_ballistic_vest_light.png", "armour_modern/overlay_female_worn_ballistic_vest_light.png"),
 "chestguard": ("armour_modern/overlay_male_worn_chestguard_hard.png", "armour_modern/overlay_female_worn_chestguard_hard.png"),
 "cuirass": ("armour_antique/cuirass_m.png", "armour_antique/cuirass_f.png"),
 "plate": ("armour_antique/plate_armor_m.png", "armour_antique/plate_armor_f.png"),
 "hauberk": ("armour_antique/chainmail_hauberk_m.png", "armour_antique/chainmail_hauberk_f.png"),
 "chain_suit": ("armour_antique/chainmail_suit_m.png", "armour_antique/chainmail_suit_f.png"),
 "coif": ("armour_antique/chainmail_coif_m.png", "armour_antique/chainmail_coif_f.png"),
 "samurai": ("armour_antique/armor_samurai_m.png", "armour_antique/armor_samurai_f.png"),
 "scrap_suit": ("armour_postapoc/scrap_suit_m.png", "armour_postapoc/scrap_suit_f.png"),
 "scrap_cuirass": ("armour_postapoc/scrap_cuirass_m.png", "armour_postapoc/scrap_cuirass_f.png"),
 "chitin_armor": ("armour_postapoc/overlay_male_worn_armor_chitin.png", "armour_postapoc/overlay_female_worn_armor_chitin.png"),
 "exo_light": ("armour_modern/overlay_male_worn_combat_exoskeleton_light.png", "armour_modern/overlay_female_worn_combat_exoskeleton_light.png"),
 "exo_medium": ("armour_modern/overlay_male_worn_combat_exoskeleton_medium.png", "armour_modern/overlay_female_worn_combat_exoskeleton_medium.png"),
 "exo_heavy": ("armour_modern/overlay_male_worn_combat_exoskeleton_heavy.png", "armour_modern/overlay_female_worn_combat_exoskeleton_heavy.png"),
 "jacket": ("jackets_coats/jacket_light_m.png", "jackets_coats/jacket_light_f.png"),
 "coat_winter": ("jackets_coats/coat_winter_m.png", "jackets_coats/coat_winter_f.png"),
 "coat_rain": ("jackets_coats/coat_rain_m.png", "jackets_coats/coat_rain_f.png"),
 "jacket_eod": ("armour_modern/overlay_worn_jacket_eod.png", "armour_modern/overlay_worn_jacket_eod.png"),
 "trousers_eod": ("armour_modern/overlay_worn_trousers_eod.png", "armour_modern/overlay_worn_trousers_eod.png"),
 "robe": ("robes/robe_m.png", "robes/robe_f.png"),
 "dress": ("dresses_skirts/dress_m.png", "dresses_skirts/dress_f.png"),
 "skirt": ("dresses_skirts/overlay_male_worn_skirt.png", "dresses_skirts/overlay_female_worn_skirt.png"),
 "cloak": ("capes-cloaks/cloak_m.png", "capes-cloaks/cloak_f.png"),
 "cape": ("capes-cloaks/cape_fp_m.png", "capes-cloaks/cape_fp_f.png"),
 "suit": ("bodysuits/suit_m.png", "bodysuits/suit_f.png"),
 "hazmat": ("bodysuits/hazmat_suit_m.png", "bodysuits/hazmat_suit_f.png"),
 "jumpsuit": ("bodysuits/jumpsuit_m.png", "bodysuits/jumpsuit_f.png"),
 "wolfsuit": ("bodysuits/overlay_worn_wolfsuit.png", "bodysuits/overlay_worn_wolfsuit.png"),
 "wetsuit": ("diving_gear/overlay_male_worn_wetsuit.png", "diving_gear/overlay_female_worn_wetsuit.png"),
 "backpack": ("backpacks/backpack_m.png", "backpacks/backpack_f.png"),
 "scuba": ("diving_gear/overlay_male_worn_scuba_tank.png", "diving_gear/overlay_female_worn_scuba_tank.png"),
 "holster": ("belts_and_strapped_items/holster_m.png", "belts_and_strapped_items/holster_f.png"),
 "belt": ("belts_and_strapped_items/leather_belt_mf.png", "belts_and_strapped_items/leather_belt_mf.png"),
 "chestrig": ("belts_and_strapped_items/overlay_male_worn_chestrig.png", "belts_and_strapped_items/overlay_female_worn_chestrig.png"),
 "legrig": ("belts_and_strapped_items/overlay_male_worn_legrig.png", "belts_and_strapped_items/overlay_female_worn_legrig.png"),
 "slingpack": ("belts_and_strapped_items/overlay_male_worn_slingpack.png", "belts_and_strapped_items/overlay_female_worn_slingpack.png"),
 "mbag": ("belts_and_strapped_items/overlay_male_worn_mbag.png", "belts_and_strapped_items/overlay_female_worn_mbag.png"),
 "leg_bag": ("belts_and_strapped_items/overlay_male_worn_leg_bag.png", "belts_and_strapped_items/overlay_female_worn_leg_bag.png"),
 "bandolier": ("belts_and_strapped_items/overlay_male_worn_grenadebandolier.png", "belts_and_strapped_items/overlay_female_worn_grenadebandolier.png"),
 "spearsling": ("belts_and_strapped_items/overlay_male_worn_spearsling.png", "belts_and_strapped_items/overlay_female_worn_spearsling.png"),
 "binoculars": ("scarf_and_neck/binoculars_mf.png", "scarf_and_neck/binoculars_mf.png"),
 "boots": ("boots/boots_m.png", "boots/boots_f.png"),
 "socks": ("undergarments/socks_m.png", "undergarments/socks_f.png"),
 "gloves": ("gloves/gloves_leather_m.png", "gloves/gloves_leather_f.png"),
 "arm_warmers": ("leg_and_arm_covers/arm_warmers_m.png", "leg_and_arm_covers/arm_warmers_f.png"),
 "armguard": ("armour_modern/armguard_hard_m.png", "armour_modern/armguard_hard_f.png"),
 "legguard": ("armour_modern/legguard_hard_m.png", "armour_modern/legguard_hard_f.png"),
 "scarf": ("scarf_and_neck/scarf_m.png", "scarf_and_neck/scarf_f.png"),
 "headscarf": ("by_vetal_l/overlay_male_worn_headscarf.png", "by_vetal_l/overlay_female_worn_headscarf.png"),
 "apron": ("belts_and_strapped_items/overlay_male_worn_apron_cotton.png", "belts_and_strapped_items/overlay_female_worn_apron_cotton.png"),
}
_cache = {}
def tpl(key, gender):
    p = BASE / T[key][0 if gender == "m" else 1]
    if p not in _cache:
        _cache[p] = Image.open(p).convert("RGBA")
    return _cache[p].copy()

COLORS = {
 "black": (38,38,44), "dark_gray": (72,74,82), "light_gray": (168,170,176),
 "white": (232,232,228), "brown": (122,84,50), "brown_yellow": (178,138,82),
 "red": (168,44,40), "light_red": (196,110,100), "pink": (222,140,168),
 "magenta": (176,64,150), "blue": (56,92,168), "light_blue": (120,168,214),
 "green": (70,128,66), "light_green": (140,196,110), "yellow": (222,188,64),
 "cyan": (80,190,200), "orange": (214,120,48), "purple": (128,84,168),
 None: (140,140,146),
}
STEEL = (172,178,186); DARKSTEEL = (96,102,112); BRASS = (196,158,72)
GOLD = (222,182,70); SILVER = (205,210,216); LEATHER = (128,88,54)
WOOD = (150,106,62); CARDBOARD = (186,148,94)

def lum(px): return 0.299*px[0] + 0.587*px[1] + 0.114*px[2]

def recolor(img, target, keep_dark=42):
    """Palette remap preserving luminance shading + dark outlines."""
    out = Image.new("RGBA", img.size, (0,0,0,0)); op = out.load(); ip = img.load()
    for y in range(img.height):
        for x in range(img.width):
            r,g,b,a = ip[x,y]
            if a == 0: continue
            L = lum((r,g,b))
            if L < keep_dark:  # outline: near-black tinted toward target
                f = L / max(keep_dark,1)
                op[x,y] = (int(target[0]*0.22*f+8), int(target[1]*0.22*f+8), int(target[2]*0.22*f+10), a)
            else:
                f = min(1.55, max(0.32, L/138.0))
                op[x,y] = (min(255,int(target[0]*f)), min(255,int(target[1]*f)), min(255,int(target[2]*f)), a)
    return out

def desat(img, factor=0.35, bright=0.8):
    out = img.copy(); op = out.load()
    for y in range(img.height):
        for x in range(img.width):
            r,g,b,a = op[x,y]
            if a == 0: continue
            L = int(lum((r,g,b)))
            op[x,y] = (int((L+(r-L)*factor)*bright), int((L+(g-L)*factor)*bright), int((L+(b-L)*factor)*bright), a)
    return out

def mask(img, fn):
    out = img.copy(); op = out.load()
    for y in range(H):
        for x in range(W):
            if op[x,y][3] and not fn(x,y): op[x,y] = (0,0,0,0)
    return out

def union(*imgs):
    out = Image.new("RGBA",(W,H),(0,0,0,0))
    for im in imgs: out.alpha_composite(im)
    return out

def shift(img, dx, dy):
    out = Image.new("RGBA",(W,H),(0,0,0,0)); out.alpha_composite(img,(dx,dy)); return out

def px(img, x, y, color, a=255):
    if 0 <= x < W and 0 <= y < H: img.load()[x,y] = (*color, a)

def line(img, x0,y0,x1,y1, color, a=255):
    d = ImageDraw.Draw(img); d.line([x0,y0,x1,y1], fill=(*color,a))

def rect(img, x0,y0,x1,y1, color, a=255, outline=None):
    d = ImageDraw.Draw(img); d.rectangle([x0,y0,x1,y1], fill=(*color,a),
                                         outline=(*outline,a) if outline else None)

def shade(c, f): return tuple(min(255,int(v*f)) for v in c)

# ---- region predicates (overlay space; verified vs template bboxes) ----
def r_head(x,y): return y <= 8
def r_torso(x,y): return 10 <= x <= 20 and 8 <= y <= 19
def r_arms(x,y): return (x <= 10 or x >= 20) and 8 <= y <= 18
def r_hands(x,y): return (x <= 10 or x >= 20) and 15 <= y <= 20
def r_legs(x,y): return 10 <= x <= 20 and 18 <= y <= 32
def r_feet(x,y): return y >= 29

def covers_mask(img, covers):
    regs = []
    if "head" in covers or "mouth" in covers or "eyes" in covers: regs.append(r_head)
    if "torso" in covers: regs.append(r_torso)
    if "arm_l" in covers or "arm_r" in covers: regs.append(r_arms)
    if "hand_l" in covers or "hand_r" in covers: regs.append(r_hands)
    if "leg_l" in covers or "leg_r" in covers: regs.append(r_legs)
    if "foot_l" in covers or "foot_r" in covers: regs.append(r_feet)
    return mask(img, lambda x,y: any(r(x,y) for r in regs))

# ---- deterministic material textures (only on existing alpha) ----
def texture(img, kind, sid):
    seed = int(hashlib.md5(sid.encode()).hexdigest()[:4], 16)
    out = img.copy(); op = out.load()
    for y in range(H):
        for x in range(W):
            r,g,b,a = op[x,y]
            if a == 0 or lum((r,g,b)) < 42: continue
            h = (x*73856093 ^ y*19349663 ^ seed) & 0xff
            f = None
            if kind == "rings":      f = 0.8 if (x+y) % 2 == 0 else 1.06
            elif kind == "plate":    f = 0.55 if y % 4 == 3 else (1.1 if y % 4 == 0 else None)
            elif kind == "fur":      f = 0.7 if (x + (y//3)) % 3 == 0 else (1.12 if h % 7 == 0 else None)
            elif kind == "scales":   f = 0.66 if (y % 3 == 2 or (x + (y//3)) % 4 == 0) else 1.08
            elif kind == "bark":     f = 0.6 if (x + (1 if y % 5 == 4 else 0)) % 3 == 0 else (1.1 if h % 9 == 0 else None)
            elif kind == "chitin":   f = 0.58 if y % 5 == 4 else (1.12 if y % 5 == 0 else None)
            elif kind == "feathers": f = 0.72 if (x - y) % 4 == 0 else (1.1 if (x+y) % 5 == 0 else None)
            elif kind == "weave":    f = 0.88 if (x+y) % 2 == 0 else 1.04
            elif kind == "net":      f = 0.62 if (x % 3 == 0 or y % 3 == 0) else 1.1
            elif kind == "ragged":   f = 0.75 if h % 5 == 0 else None
            if f: op[x,y] = (min(255,int(r*f)), min(255,int(g*f)), min(255,int(b*f)), a)
    return out

def patchwork(img, palette, sid):
    """Mismatched scrap panels: quadrant/block palette remap, shading kept."""
    seed = int(hashlib.md5(sid.encode()).hexdigest()[:4], 16)
    out = img.copy(); op = out.load()
    for y in range(H):
        for x in range(W):
            r,g,b,a = op[x,y]
            if a == 0 or lum((r,g,b)) < 42: continue
            blk = ((x//5) + (y//6)*3 + seed) % len(palette)
            t = palette[blk]; f = min(1.4, max(0.4, lum((r,g,b))/138.0))
            op[x,y] = (min(255,int(t[0]*f)), min(255,int(t[1]*f)), min(255,int(t[2]*f)), a)
    return out

def strap(img, color, x0=11,y0=9,x1=19,y1=17):
    line(img, x0,y0,x1,y1, shade(color,0.55)); line(img, x0+1,y0,x1+1,y1, color)
    return img

def pouch(img, x0,y0,x1,y1, color, flap=True):
    rect(img, x0,y0,x1,y1, color, outline=shade(color,0.45))
    if flap: line(img, x0,y0+2,x1,y0+2, shade(color,0.6))
    line(img, x0+1,y0+1,x1-1,y0+1, shade(color,1.25))
    return img

# ================= classification =================
def classify(sid, name, color, mats, covers):
    """Return (family, builder(gender)->Image)."""
    C = COLORS.get(color, COLORS[None]); M = set(mats or [])
    n = name.lower()
    def B(fn): return fn
    # --- combat exoskeleton pieces: mask the existing full exo template ---
    if sid.startswith("combat_exoskeleton_armor_"):
        part = sid.split("_")[3]; weight = sid.split("_")[4]
        reinforced = sid.endswith("_reinforced")
        def make(g, part=part, weight=weight, reinforced=reinforced):
            im = tpl("exo_"+weight, g)
            if part == "torso": im = mask(im, r_torso)
            elif part == "arm": im = mask(im, lambda x,y: r_arms(x,y) or r_hands(x,y))
            else: im = mask(im, lambda x,y: r_legs(x,y) or r_feet(x,y))
            if reinforced:
                im = desat(im, 0.5, 0.82)
                im = texture(im, "plate", sid)
            return im
        return ("exo_piece", B(make))
    if "exoskeleton" in sid:  # utility exoskeletons, full body minus head
        def make(g):
            im = mask(tpl("exo_medium", g), lambda x,y: y >= 8)
            return desat(im, 0.45, 0.85)
        return ("exo_full", B(make))
    # --- ryusei samurai pieces: mask armor_samurai, desaturate to dark kit ---
    if sid.startswith("armor_star_samurai"):
        def make(g):
            im = desat(tpl("samurai", g), 0.3, 0.62)
            if sid.endswith("_legs"): im = mask(im, r_legs)
            elif sid.endswith("_shoulder"): im = mask(im, r_arms)
            elif sid.endswith("_torso"): im = mask(im, lambda x,y: r_head(x,y) or r_torso(x,y))
            else: im = mask(im, r_torso)
            return texture(im, "plate", sid)
        return ("samurai_piece", B(make))
    # --- chainmail aventails (incl xl/xs) ---
    if "chainmail_aventail" in sid:
        def make(g):
            im = union(mask(tpl("hauberk", g), lambda x,y: y <= 12), tpl("coif", g))
            return texture(recolor(im, STEEL), "rings", sid)
        return ("chainmail_aventail", B(make))
    if "shark_suit" in sid:
        def make(g):
            return texture(recolor(tpl("chain_suit", g), STEEL), "rings", sid)
        return ("chainmail_suit", B(make))
    # --- integrated mutation armor ---
    if sid.startswith("integrated_"):
        if "shell" in sid:
            def make(g):
                im = mask(tpl("cuirass", g), lambda x,y: r_torso(x,y) and y <= 17)
                return texture(recolor(im, (176,96,150) if "nacreous" not in n else (214,190,205)), "chitin", sid)
            return ("integrated_shell", B(make))
        tex = ("bark" if "bark" in sid or "plantskin" in sid else
               "feathers" if "feathers" in sid else
               "fur" if "fur" in sid else
               "scales" if "scale" in sid else
               "chitin" if "chitin" in sid or "carapace" in sid else "ragged")
        base_c = C
        if "patchskin" in sid: base_c = (188,128,112)
        def make(g, tex=tex, base_c=base_c):
            im = tpl("suit", g)
            parts = [im]
            if "head" in covers: parts.append(tpl("headscarf", g))
            if "hand_l" in covers: parts.append(mask(tpl("gloves", g), r_hands))
            if "foot_l" in covers: parts.append(tpl("socks", g))
            im = union(*parts)
            im = covers_mask(im, covers | {"torso","arm_l","leg_l"})
            if "patchskin" in sid:
                im = patchwork(im, [(188,128,112),(150,110,80),(120,120,124),(210,190,170),(140,90,90)], sid)
            else:
                im = recolor(im, base_c)
            return texture(im, tex, sid)
        return ("integrated_mutation", B(make))
    # --- scrap / junk suits ---
    if "scrapsuit" in sid or sid == "armor_junk_plate":
        def make(g):
            im = tpl("scrap_suit", g)
            im = patchwork(im, [STEEL, DARKSTEEL, (150,120,90), (110,116,100), LEATHER], sid)
            return texture(im, "plate", sid)
        return ("scrap_suit", B(make))
    if sid == "armor_cardboard_cuirass":
        def make(g):
            im = texture(recolor(mask(tpl("cuirass", g), lambda x,y: r_torso(x,y) and y<=18), (228,194,142)), "weave", sid)
            line(im, 15,9,15,18, shade(CARDBOARD,0.6)); line(im, 11,13,19,13, shade(CARDBOARD,0.75))
            return im
        return ("cardboard_cuirass", B(make))
    # --- ballistic plate inserts / chest plates ---
    if ("plate" in sid and covers == {"torso"}) or sid in ("stab_plate",):
        side = "esbi" in sid or "sideplate" in sid
        def make(g, side=side):
            im = mask(tpl("kevlar", g), lambda x,y: (13 <= x <= 18 if side else 12 <= x <= 19) and 10 <= y <= 17)
            c = (150,120,110) if "migo" in sid and "naked" in sid else \
                (86,140,140) if "migo" in sid else DARKSTEEL
            im = recolor(im, c)
            if "migo" in sid and "naked" not in sid:
                op = im.load()
                for y in range(H):
                    for x in range(W):
                        r,gg,b,a = op[x,y]
                        if a and lum((r,gg,b)) >= 42 and (x+y) % 4 == 0:
                            op[x,y] = (min(255,r+30), gg, min(255,b+70), a)
            if "destroyed" in sid or "scrap" in sid:
                line(im, 13,10,17,16, (30,30,34)); line(im, 17,11,14,15, (30,30,34))
            if "overgrown" in sid: im = texture(im, "ragged", sid)
            return texture(im, "plate", sid) if "steel" in sid else im
        return ("plate_insert", B(make))
    if "chestguard_metal_sheets" in sid:
        def make(g):
            return texture(recolor(tpl("chestguard", g), STEEL), "plate", sid)
        return ("chestguard", B(make))
    if sid.startswith("ballistic_vest_light"):
        def make(g):
            im = recolor(tpl("vest_light", g), (120,124,120))
            if "operator" in sid: pouch(im, 12,10,14,13, (96,100,96))
            else: pouch(im, 13,14,18,17, (96,100,96))
            return im
        return ("ballistic_vest", B(make))
    # --- pauldrons / shoulder plates / deltoid ---
    if "pauldron" in n or sid in ("deltoid_plates","iotv_shoulder_plate"):
        def make(g):
            im = mask(tpl("armguard", g), lambda x,y: y <= 14)
            c = DARKSTEEL if "iotv" in sid or "deltoid" in sid else STEEL
            im = texture(recolor(im, c), "plate", sid)
            for x0 in (9,18):
                rect(im, x0,10,x0+3,13, c, outline=shade(c,0.45))
                line(im, x0,12,x0+3,12, shade(c,0.6))
                line(im, x0+1,10,x0+2,10, shade(c,1.25))
            return im
        return ("pauldrons", B(make))
    if sid == "cuffs":
        def make(g):
            im = recolor(mask(tpl("arm_warmers", g), lambda x,y: y >= 14), (220,220,214))
            for x0 in (8,20): rect(im, x0,17,x0+2,19, (226,226,220), outline=(150,150,144))
            return im
        return ("cuffs", B(make))
    if "cestus" in sid:
        def make(g):
            im = union(mask(tpl("armguard", g), lambda x,y: y >= 13), tpl("gloves", g))
            im = recolor(im, LEATHER)
            for (x,y) in [(9,16),(10,18),(21,16),(20,18)]: px(im,x,y,STEEL)
            return im
        return ("cestus", B(make))
    if sid.startswith("tefillin"):
        def make(g):
            im = mask(tpl("arm_warmers", g), lambda x,y: x <= 14)
            im = recolor(im, (52,44,40))
            for yy in (12,14,16): line(im, 8,yy,11,yy+1, (40,34,30))
            rect(im, 8,17,10,19, (30,26,24), outline=(12,10,10))
            if sid.endswith("_r"): im = im.transpose(Image.FLIP_LEFT_RIGHT)
            return im
        return ("tefillin", B(make))
    # --- hand-carried bags / bindle ---
    if sid in ("plastic_shopping_bag","hide_bag","hide_tainted_bag","straw_basket","bindle"):
        def make(g):
            if sid == "bindle":
                im = Image.new("RGBA",(W,H),(0,0,0,0))
                line(im, 9,20,23,8, WOOD); line(im, 9,21,23,9, shade(WOOD,0.7))
                rect(im, 20,8,24,12, (212,202,182), outline=shade((212,202,182),0.55))
                line(im, 20,8,24,12, shade((196,190,176),0.7))
                return im
            im = Image.new("RGBA",(W,H),(0,0,0,0))
            c = {"plastic_shopping_bag":(236,236,232),"hide_bag":(206,150,140),
                 "hide_tainted_bag":(170,120,116),"straw_basket":(206,178,110)}[sid]
            pouch(im, 21,18,26,25, c)
            line(im, 22,15,23,18, shade(c,0.6)); line(im, 25,15,25,18, shade(c,0.6))
            if sid == "straw_basket": im = texture(im, "weave", sid)
            return im
        return ("hand_bag", B(make))
    # --- feet: anklets, toe rings, socks, toe protection ---
    if "anklet" in sid or "toe_ring" in sid:
        def make(g):
            im = Image.new("RGBA",(W,H),(0,0,0,0))
            c = GOLD if "gold" in sid else SILVER if "silver" in sid else C
            ys = 33 if "toe" in sid else 30
            for x0 in (12,17):
                line(im, x0,ys,x0+2,ys, c); px(im, x0+1,ys+1, shade(c,1.2))
            return im
        return ("anklet_toering", B(make))
    if "thermal_socks" in sid:
        def make(g):
            im = recolor(tpl("socks", g), (150,152,158))
            if sid.endswith("_on"):
                for (x,y) in [(13,31),(18,31),(13,33),(18,33)]: px(im,x,y,(255,170,60))
            return im
        return ("socks", B(make))
    if sid in ("toecaps","foot_protectors_eod"):
        def make(g):
            im = mask(tpl("boots", g), lambda x,y: y >= (31 if sid=="toecaps" else 29))
            c = (96,84,72) if sid=="toecaps" else (104,110,104)
            im = texture(recolor(im, c), "plate", sid)
            for x0 in (11,17): rect(im, x0,32,x0+3,34, c, outline=shade(c,0.45))
            return im
        return ("foot_protectors", B(make))
    # --- aventail-like head+shoulders garments ---
    if sid in ("hijab","niqab"):
        def make(g):
            im = union(tpl("headscarf", g), mask(tpl("robe", g), lambda x,y: y <= 12))
            im = recolor(im, (66,68,76))
            if sid == "niqab": rect(im, 13,4,18,7, (44,46,54))
            return im
        return ("hijab_niqab", B(make))
    # --- legs family ---
    if covers <= {"leg_l","leg_r"} and covers:
        if "skirt" in sid or "skirt" in n:
            def make(g):
                c = (128,134,142) if "metal" in sid or "legguard" in sid else (70,74,84)
                im = texture(recolor(tpl("skirt", g), c), "plate", sid)
                if c[0] > 100:
                    for x in (13,16,19): line(im, x,19,x,25, shade(c,0.55))
                return im
            return ("skirt", B(make))
        if sid == "iotv_groin_plate":
            def make(g):
                im = mask(tpl("jeans", g), lambda x,y: 12 <= x <= 19 and 17 <= y <= 22)
                return recolor(im, (84,88,84))
            return ("groin_plate", B(make))
        if sid == "legrig_wetsuit":
            def make(g):
                im = recolor(tpl("legrig", g), (58,62,70))
                pouch(im, 11,20,14,25, (52,56,64)); pouch(im, 17,20,20,25, (52,56,64))
                return im
            return ("legrig", B(make))
        if sid == "trousers_eod_light":
            def make(g): return recolor(tpl("trousers_eod", g), (150,152,146))
            return ("trousers", B(make))
        if sid in ("canteen","flask_hip","waterskin","stock_mauser"):
            def make(g):
                im = Image.new("RGBA",(W,H),(0,0,0,0))
                line(im, 11,18,20,18, shade(LEATHER,0.7))
                if sid == "stock_mauser":
                    rect(im, 18,18,21,27, WOOD, outline=shade(WOOD,0.5))
                    rect(im, 18,18,21,20, DARKSTEEL)
                elif sid == "flask_hip":
                    pouch(im, 18,18,20,22, STEEL, flap=False); px(im,19,17,STEEL)
                else:
                    c = (84,116,72) if sid=="canteen" else LEATHER
                    pouch(im, 17,18,21,24, c); px(im,19,17,shade(c,0.7))
                return im
            return ("hip_carried", B(make))
        def make(g): return recolor(tpl("pants", g), C)
        return ("trousers", B(make))
    # --- torso+legs garments ---
    if sid == "denim_overalls":
        def make(g):
            im = union(tpl("jeans", g), mask(tpl("tshirt", g), lambda x,y: 13 <= x <= 18 and y >= 13))
            im = recolor(im, (78,108,152))
            rect(im, 13,13,18,17, (66,96,140), outline=(44,66,98))
            line(im, 13,9,13,13, (66,96,140)); line(im, 18,9,18,13, (66,96,140))
            return im
        return ("overalls", B(make))
    if sid == "unitard":
        def make(g):
            im = mask(tpl("suit", g), lambda x,y: r_torso(x,y) or r_legs(x,y))
            return recolor(im, (62,64,72))
        return ("unitard", B(make))
    if sid == "leotard":
        def make(g): return recolor(tpl("compression", g), (62,64,72))
        return ("leotard", B(make))
    # --- long garments torso+arms+legs ---
    if sid in ("abaya","sinister_gown"):
        def make(g):
            im = tpl("robe", g) if sid=="abaya" else tpl("dress", g)
            if sid == "sinister_gown":
                im = union(im, mask(tpl("robe", g), lambda x,y: y >= 20))
                im = recolor(im, (140,36,44))
                line(im, 15,10,15,26, (60,16,24))
                return im
            return recolor(im, (58,60,68))
        return ("long_garment", B(make))
    if "thermal_suit" in sid or "wetsuit" in sid:
        def make(g):
            if "wetsuit" in sid: return recolor(tpl("wetsuit", g), (52,56,64))
            im = union(tpl("longshirt", g), tpl("jeans", g))
            im = recolor(im, (202,204,208))
            if sid.endswith("_on"):
                for (x,y) in [(14,12),(17,15),(13,24),(18,28)]: px(im,x,y,(255,170,60))
            return im
        return ("bodysuit_garment", B(make))
    if sid == "jacket_ninja":
        def make(g):
            im = union(tpl("jacket", g), tpl("jeans", g), mask(tpl("gloves", g), r_hands))
            return recolor(im, (50,52,60))
        return ("bodysuit_garment", B(make))
    # --- full-body specials ---
    if sid == "debug_energy_shield":
        def make(g):
            im = tpl("hazmat", g); op = im.load()
            for y in range(H):
                for x in range(W):
                    if op[x,y][3]:
                        edge = any(not (0<=x+dx<W and 0<=y+dy<H) or im.getpixel((x+dx,y+dy))[3]==0
                                   for dx,dy in ((1,0),(-1,0),(0,1),(0,-1)))
                        op[x,y] = (140,210,255,200) if edge else (80,150,240,70)
            return im
        return ("energy_shield", B(make))
    if "blanket" in sid:
        def make(g):
            im = union(tpl("cloak", g), mask(tpl("robe", g), lambda x,y: y >= 12))
            im = covers_mask(im, covers)
            c = (150,116,84) if "electric" in sid else (196,200,206)
            im = recolor(im, c)
            if sid.endswith("_on"):
                for (x,y) in [(13,16),(18,20),(14,26)]: px(im,x,y,(255,170,60))
            return texture(im, "ragged", sid) if "emer" not in sid else texture(im, "weave", sid)
        return ("blanket", B(make))
    if sid == "fursuit":
        def make(g): return texture(recolor(tpl("wolfsuit", g), (196,192,188)), "fur", sid)
        return ("fursuit", B(make))
    if sid == "holo_cloak":
        def make(g):
            im = recolor(tpl("cloak", g), (140,224,240)); op = im.load()
            for y in range(H):
                for x in range(W):
                    r,gg,b,a = op[x,y]
                    if a: op[x,y] = (r,gg,b,185)
            return im
        return ("holo_cloak", B(make))
    if "thermal_outfit" in sid:
        def make(g):
            im = union(tpl("suit", g), tpl("headscarf", g),
                       mask(tpl("gloves", g), r_hands), tpl("socks", g))
            im = recolor(im, (202,204,208))
            if sid.endswith("_on"):
                for (x,y) in [(14,12),(17,16),(13,25),(18,30)]: px(im,x,y,(255,170,60))
            return im
        return ("thermal_outfit", B(make))
    if sid == "zentai":
        def make(g): return recolor(tpl("hazmat", g), (56,58,66))
        return ("zentai", B(make))
    # --- torso+arms garments ---
    if covers == {"torso","arm_l","arm_r"}:
        if sid == "cape_sci_fi":
            def make(g):
                im = mask(tpl("cape", g), lambda x,y: y <= 24)
                im = recolor(im, (64,96,180)); px(im,15,10,GOLD); px(im,16,10,GOLD)
                return im
            return ("cape", B(make))
        if "poncho" in sid:
            def make(g):
                im = mask(tpl("coat_rain", g), lambda x,y: 8 <= y <= 21 and 9 <= x <= 22)
                return recolor(im, (222,188,64) if "folding" in sid else (84,88,84))
            return ("poncho", B(make))
        if "mantle" in sid:
            def make(g):
                im = union(mask(tpl("cloak", g), lambda x,y: y <= 20),
                           mask(tpl("longshirt", g), lambda x,y: y <= 15))
                im = recolor(im, (70,74,84))
                return texture(im, "plate", sid)
            return ("mantle", B(make))
        if sid == "tallit_gadol":
            def make(g):
                im = mask(tpl("robe", g), lambda x,y: y <= 22)
                im = recolor(im, (232,230,222))
                for yy in (12,19): line(im, 9,yy,21,yy, (70,104,170))
                return im
            return ("tallit", B(make))
        if sid == "jacket_eod_light":
            def make(g): return recolor(tpl("jacket_eod", g), (150,152,146))
            return ("jacket", B(make))
        if sid == "jacket_varsity":
            def make(g):
                im = tpl("jacket", g); op = im.load()
                for y in range(H):
                    for x in range(W):
                        r,gg,b,a = op[x,y]
                        if a and lum((r,gg,b)) >= 42:
                            t = (232,228,218) if (x <= 11 or x >= 19) else (140,44,52)
                            f = min(1.4,max(0.4,lum((r,gg,b))/138.0))
                            op[x,y] = (min(255,int(t[0]*f)),min(255,int(t[1]*f)),min(255,int(t[2]*f)),a)
                return im
            return ("jacket", B(make))
        if sid.startswith("lame_"):
            def make(g): return texture(recolor(tpl("longshirt", g), STEEL), "weave", sid)
            return ("fencing_lame", B(make))
        def make(g): return recolor(tpl("longshirt", g), C)
        return ("longshirt_garment", B(make))
    if sid == "poncho_makeshift":
        def make(g):
            im = mask(tpl("coat_rain", g), lambda x,y: 8 <= y <= 21 and 9 <= x <= 22)
            return recolor(im, (84,88,84))
        return ("poncho", B(make))
    if sid == "lame_foil":
        def make(g): return texture(recolor(tpl("tshirt", g), STEEL), "weave", sid)
        return ("fencing_lame", B(make))
    if sid in ("plastron_cotton","plastron_plastic"):
        def make(g):
            im = mask(tpl("compression", g), lambda x,y: x >= 15)
            return recolor(im, (252,252,248))
        return ("plastron", B(make))
    # --- torso-only carried / strapped items ---
    if covers == {"torso"}:
        if "bow" in sid:
            def make(g):
                im = recolor(tpl("spearsling", g), LEATHER)
                # bow arc slung diagonally across the back, string chord
                pts = [(9,24),(9,18),(11,12),(15,8),(20,6)]
                for (x0,y0),(x1,y1) in zip(pts, pts[1:]):
                    line(im,x0,y0,x1,y1, shade(WOOD,0.62)); line(im,x0+1,y0,x1+1,y1, shade(WOOD,0.85))
                line(im, 10,24,21,7, (226,222,206))
                return im
            return ("slung_bow", B(make))
        if sid in ("bagpipes","saxophone","tuba"):
            def make(g):
                im = Image.new("RGBA",(W,H),(0,0,0,0)); strap(im, LEATHER)
                if sid == "bagpipes":
                    pouch(im, 12,13,16,18, (84,120,76))
                    for x in (18,20,22): line(im, x,12,x-1,6, WOOD)
                elif sid == "saxophone":
                    for (x,y) in [(16,9),(17,11),(17,14),(16,17),(14,18)]: rect(im,x,y,x+1,y+1,BRASS)
                    rect(im, 12,16,15,19, BRASS, outline=shade(BRASS,0.55))
                else:
                    rect(im, 12,8,19,11, BRASS, outline=shade(BRASS,0.55))
                    line(im, 14,11,14,18, BRASS); line(im, 17,11,17,18, BRASS)
                    line(im, 14,18,17,18, BRASS)
                return im
            return ("instrument", B(make))
        if "flamethrower" in sid:
            def make(g):
                im = recolor(tpl("scuba", g), (120,124,118))
                line(im, 19,14,23,18, DARKSTEEL); px(im,23,18,(200,80,40))
                return im
            return ("flamethrower_tank", B(make))
        if "backpack" in sid or sid == "solarpack" or sid == "solarpack_on":
            def make(g):
                im = tpl("backpack", g)
                bulge = Image.new("RGBA",(W,H),(0,0,0,0))
                rect(bulge, 7,9,10,17, (160,160,160), outline=(90,90,90))
                im = union(bulge, im)
                if "net" in sid: return texture(recolor(im, (96,130,84)), "net", sid)
                if "wicker" in sid: return texture(recolor(im, (170,140,88)), "weave", sid)
                im = recolor(im, (70,110,170) if sid.endswith("_on") else (140,146,152))
                if sid.endswith("_on"):
                    panel = Image.new("RGBA",(W,H),(0,0,0,0))
                    rect(panel, 5,8,9,18, (70,110,170), outline=(40,64,104))
                    rect(panel, 22,8,26,18, (70,110,170), outline=(40,64,104))
                    im = texture(union(panel, im), "weave", sid)
                return im
            return ("backpack", B(make))
        if "belt" in sid and ("ammo" in n or "shotshell" in n):
            def make(g):
                if "shotbelt" in sid:
                    im = Image.new("RGBA",(W,H),(0,0,0,0))
                    line(im, 11,17,20,17, LEATHER); line(im, 11,18,20,18, shade(LEATHER,0.7))
                    for x in range(12,20,2): px(im,x,17,(196,60,48)); px(im,x,18,BRASS)
                    return im
                im = recolor(tpl("bandolier", g), (96,88,70))
                for (x,y) in [(13,11),(15,13),(17,15),(19,17)]: px(im,x,y,BRASS)
                return im
            return ("ammo_belt", B(make))
        if sid in ("2lcanteen","canteen_wood","bottle_gourd","waterskin2","waterskin3"):
            def make(g):
                im = Image.new("RGBA",(W,H),(0,0,0,0)); strap(im, LEATHER)
                c = {"2lcanteen":(96,110,96),"canteen_wood":WOOD,"bottle_gourd":(196,164,96)}.get(sid, LEATHER)
                big = sid in ("2lcanteen","waterskin3")
                pouch(im, 16,14,21,20 if big else 19, c)
                px(im,18,13,shade(c,0.65))
                return im
            return ("canteen_slung", B(make))
        if sid.startswith("rope") or sid.startswith("vine"):
            def make(g):
                im = Image.new("RGBA",(W,H),(0,0,0,0))
                c = (140,180,96) if "vine" in sid or "makeshift" in sid else (196,178,140)
                strap(im, c, 11,9,19,16); strap(im, shade(c,0.85), 19,9,11,16)
                if "30" in sid: pouch(im, 13,15,18,19, c, flap=False)
                return im
            return ("rope_coil", B(make))
        if sid in ("seatbelt","shoulder_strap","shoulder_strap_front","shoulder_strap_simple","lanyard"):
            def make(g):
                im = Image.new("RGBA",(W,H),(0,0,0,0))
                c = (84,120,76) if "shoulder" in sid else (120,124,130) if sid=="seatbelt" else (232,232,228)
                strap(im, c)
                if sid == "seatbelt": rect(im, 14,13,16,15, STEEL, outline=DARKSTEEL)
                if sid == "lanyard": rect(im, 14,16,17,19, (200,210,220), outline=DARKSTEEL)
                return im
            return ("strap", B(make))
        if sid in ("whistle","stethoscope","makeshift_stethoscope","wearable_camera","wearable_camera_pro",
                   "heavy_flashlight","heavy_flashlight_on","grapnel","wallet_travel"):
            def make(g):
                im = Image.new("RGBA",(W,H),(0,0,0,0))
                if "stethoscope" in sid:
                    line(im, 12,9,14,15, (52,54,60)); line(im, 19,9,17,15, (52,54,60))
                    rect(im, 14,15,17,17, STEEL, outline=DARKSTEEL)
                elif "camera" in sid:
                    strap(im, (52,54,60))
                    c = (222,188,64) if sid.endswith("_pro") else (70,90,130)
                    rect(im, 13,13,18,17, c, outline=shade(c,0.5)); px(im,15,15,(30,40,60)); px(im,16,15,(120,180,220))
                elif "flashlight" in sid:
                    strap(im, (52,54,60))
                    rect(im, 16,13,19,17, (70,100,150), outline=DARKSTEEL)
                    px(im,17,13,(240,240,210) if sid.endswith("_on") else (160,170,180))
                elif sid == "grapnel":
                    strap(im, (150,140,120))
                    line(im, 17,13,19,17, STEEL); line(im, 19,17,21,15, STEEL); line(im, 19,17,17,19, STEEL)
                elif sid == "wallet_travel":
                    strap(im, (70,60,54)); pouch(im, 14,14,18,18, (90,74,60))
                else:  # whistle
                    line(im, 12,9,15,14, (180,60,50)); line(im, 19,9,16,14, (180,60,50))
                    rect(im, 14,14,17,16, STEEL, outline=DARKSTEEL)
                return im
            return ("chest_item", B(make))
        def make(g): return recolor(tpl("tshirt", g), C)
        return ("torso_garment_fallback", B(make))
    # generic fallback by covers
    def make(g):
        im = tpl("suit", g)
        return recolor(covers_mask(im, covers), C)
    return ("covers_fallback", B(make))

def main():
    OUT.mkdir(parents=True, exist_ok=True)
    entries, families = [], {}
    for sid, name, color, mats, covers in ITEMS:
        fam, build = classify(sid, name, color, mats, set(covers))
        families.setdefault(fam, []).append(sid)
        for gender, glabel in (("m","male"), ("f","female")):
            im = build(gender)
            assert im.size == (W,H), (sid, im.size)
            im.save(OUT / f"{sid}_worn_{gender}.png", optimize=False)
            entries.append({"id": f"overlay_{glabel}_worn_{sid}",
                            "fg": f"{sid}_worn_{gender}", "bg": ""})
    entries.sort(key=lambda e: e["id"])
    (OUT / "tier3_body.json").write_text(json.dumps(entries, indent=1) + "\n")
    print(f"items={len(ITEMS)} sprites={len(entries)}")
    for fam in sorted(families): print(f"{fam}: {len(families[fam])}")
    if "--preview" in sys.argv: preview()

def preview():
    dest = ROOT.parent / "your_files/tileset-overlay-completion-2026-12-23"
    dest.mkdir(parents=True, exist_ok=True)
    skins = {g: Image.open(SKIN / f"skin_brown_{g}.png").convert("RGBA") for g in "mf"}
    per, cols = 40, 8
    cw, ch = 150, 218
    for sheet_i in range((len(ITEMS)+per-1)//per):
        chunk = ITEMS[sheet_i*per:(sheet_i+1)*per]
        rows = (len(chunk)+cols-1)//cols
        sheet = Image.new("RGB", (cols*cw, rows*ch), (40,40,48))
        d = ImageDraw.Draw(sheet)
        for i,(sid,name,color,mats,covers) in enumerate(chunk):
            x,y = (i%cols)*cw, (i//cols)*ch
            gender = "f" if i % 8 == 7 else "m"  # female sample column
            comp = Image.new("RGBA",(32,48),(0,0,0,0))
            comp.alpha_composite(skins[gender],(0,0))
            comp.alpha_composite(Image.open(OUT/f"{sid}_worn_{gender}.png").convert("RGBA"),(0,8))
            big = comp.resize((128,192), Image.NEAREST)
            sheet.paste(big,(x+11,y+2),big)
            d.text((x+3,y+196), sid[:24], fill=(255,255,0))
            d.text((x+3,y+206), ",".join(covers)[:30], fill=(170,200,255))
        p = dest / f"preview_body_{sheet_i+1}.png"
        sheet.save(p); print(p)

if __name__ == "__main__":
    main()
