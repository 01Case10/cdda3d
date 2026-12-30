#!/usr/bin/env python3
"""Add the voxel_ipc module to the fork's src/CMakeLists.txt.

The pinned upstream file (CDDA 0.I-1, release tag 0.I-1) collects game sources
with a NON-recursive glob:

    file(GLOB CATACLYSM_DDA_SOURCES
        ${CMAKE_CURRENT_SOURCE_DIR}/*.cpp
        ${CMAKE_CURRENT_SOURCE_DIR}/cata_allocator_c.c)

so src/voxel_ipc/*.cpp would silently not build. This patch appends the
module's sources right after that glob, and gives ONLY those sources
src/voxel_ipc as an extra include directory -- that is what lets their
quoted "flatbuffers/flatbuffers.h" resolve to the flatbuffers 24.3.25
headers staged inside src/voxel_ipc/flatbuffers, while every game TU
keeps resolving <flatbuffers/...> to upstream's vendored 1.12.0 under
src/third-party.

On Windows the voxel_ipc server uses Winsock AF_UNIX (afunix.h), so
the patch also appends a ws2_32 link for the two common OBJECT
libraries (cataclysm-common / cataclysm-tiles-common) at end of file
-- the targets do not exist yet at the glob anchor, and linking the
OBJECT libraries propagates ws2_32 to cataclysm, cataclysm-tiles and
cata_test, which all link one of them. POSIX needs no extra library.

Idempotent, in three independent pieces (module sources, ws2_32
link, SKIP_PRECOMPILE_HEADERS): each is applied only if its marker
is absent, so a checkout patched by an older version of this
script gains the missing blocks on re-run instead of being left
silently unlinked / PCH-poisoned. The PCH skip mirrors
tools/fork-apply/apply_fork.py's supplement: pch/main-pch.hpp
reaches upstream's flatbuffers 1.12.0, which guard-collides with
the staged 24.3.25 headers in module TUs (F0's voxel_ui_* TUs
included; the glob picks them up with no list edit).

Fails loudly (exit 1) if the anchor glob is not found verbatim, so a
future upstream rebase surfaces here instead of silently dropping the
module from the build.

Usage: patch_cmake.py <path-to-src/CMakeLists.txt>
"""
import sys

MARKER = "# cdda-voxel: voxel_ipc module (tools/pc-build)"
WS2_MARKER = "# cdda-voxel: voxel_ipc ws2_32 (tools/pc-build)"
PCH_MARKER = "# cdda-voxel: voxel_ipc PCH skip (tools/pc-build)"

# 0.I-1's glob is a single line (the master pin's multi-line form with
# cata_allocator_c.c does not exist on this base — verified against
# 0.I-1 src/CMakeLists.txt:16, 2026-11-23).
ANCHOR = """file(GLOB CATACLYSM_DDA_SOURCES ${CMAKE_CURRENT_SOURCE_DIR}/*.cpp)
"""

INSERT = ANCHOR + """
# cdda-voxel: voxel_ipc module (tools/pc-build) -- non-recursive glob
# above misses src/voxel_ipc/*.cpp; append it explicitly. The include
# dir is per-source so game TUs never see the flatbuffers 24.3.25
# headers staged under src/voxel_ipc/flatbuffers (upstream vendors
# 1.12.0 for its own TUs; the generated IPC header asserts 24.3.25).
file(GLOB VOXEL_IPC_SOURCES ${CMAKE_CURRENT_SOURCE_DIR}/voxel_ipc/*.cpp)
list(APPEND CATACLYSM_DDA_SOURCES ${VOXEL_IPC_SOURCES})
foreach(_voxel_src IN LISTS VOXEL_IPC_SOURCES)
    set_source_files_properties(${_voxel_src} PROPERTIES
        INCLUDE_DIRECTORIES "${CMAKE_CURRENT_SOURCE_DIR}/voxel_ipc")
endforeach()
"""


# Appended at end of src/CMakeLists.txt, where both OBJECT-library
# targets (if their build flavour is enabled) already exist.
WS2_INSERT = (
    "\n" + WS2_MARKER + " -- Winsock AF_UNIX\n"
    "# transport in voxel_ipc/voxel_server.cpp. PUBLIC on the OBJECT\n"
    "# libraries so every consumer (cataclysm, cataclysm-tiles, cata_test)\n"
    "# links it; guarded by TARGET because only one flavour may be on.\n"
    "if(WIN32)\n"
    "    foreach(_voxel_tgt cataclysm-common cataclysm-tiles-common)\n"
    "        if(TARGET ${_voxel_tgt})\n"
    "            target_link_libraries(${_voxel_tgt} PUBLIC ws2_32)\n"
    "        endif()\n"
    "    endforeach()\n"
    "endif()\n"
)


# Appended at end of src/CMakeLists.txt (same placement as the
# ws2_32 block; source properties are directory-scoped).
PCH_INSERT = (
    "\n" + PCH_MARKER + " -- pch/main-pch.hpp\n"
    "# includes upstream flatbuffers 1.12.0 flexbuffers; force-\n"
    "# including it into voxel_ipc TUs guard-collides with the\n"
    "# staged 24.3.25 headers. Mirrors apply_fork.py supplement.\n"
    "file(GLOB VOXEL_IPC_SOURCES_PCH ${CMAKE_CURRENT_SOURCE_DIR}/voxel_ipc/*.cpp)\n"
    "foreach(_voxel_src IN LISTS VOXEL_IPC_SOURCES_PCH)\n"
    "    set_source_files_properties(${_voxel_src} PROPERTIES\n"
    "        SKIP_PRECOMPILE_HEADERS ON)\n"
    "endforeach()\n"
)


def main() -> int:
    if len(sys.argv) != 2:
        print("usage: patch_cmake.py <path-to-src/CMakeLists.txt>", file=sys.stderr)
        return 2
    path = sys.argv[1]
    with open(path, "r", encoding="utf-8") as f:
        text = f.read()
    changed = []
    if MARKER not in text:
        if ANCHOR not in text:
            print("patch_cmake: ANCHOR NOT FOUND in %s" % path, file=sys.stderr)
            print("expected verbatim:\n" + ANCHOR, file=sys.stderr)
            return 1
        text = text.replace(ANCHOR, INSERT, 1)
        changed.append("voxel_ipc sources")
    if WS2_MARKER not in text:
        if not text.endswith("\n"):
            text += "\n"
        text += WS2_INSERT
        changed.append("ws2_32 link (Windows)")
    if PCH_MARKER not in text:
        if not text.endswith("\n"):
            text += "\n"
        text += PCH_INSERT
        changed.append("SKIP_PRECOMPILE_HEADERS")
    if not changed:
        print("patch_cmake: already applied, leaving %s unchanged" % path)
        return 0
    with open(path, "w", encoding="utf-8", newline="") as f:
        f.write(text)
    print("patch_cmake: %s added to %s" % (" + ".join(changed), path))
    return 0


if __name__ == "__main__":
    sys.exit(main())
