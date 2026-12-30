#!/bin/sh
# Build + run the Phase 3 fork harness (exporter core vs mock world).
set -e
cd "$(dirname "$0")"
ROOT=../..
CXX="${CXX:-g++}"
CXXFLAGS="-std=c++17 -O1 -Wall -Wextra -I$ROOT/fork/src/voxel_ipc -I$ROOT/tools/stub-server/third_party -I."
mkdir -p out
# F0: voxel_frontend.cpp depends on the UI serializer/shm TUs once
# they exist; include them when present so the harness links either
# side of Lane B landing.
UI_SRCS=""
for f in voxel_ui_exporter.cpp voxel_ui_shm.cpp; do
  [ -f "$ROOT/fork/src/voxel_ipc/$f" ] && UI_SRCS="$UI_SRCS $ROOT/fork/src/voxel_ipc/$f"
done
$CXX $CXXFLAGS \
  fork_harness.cpp mock_world.cpp \
  $ROOT/fork/src/voxel_ipc/voxel_exporter.cpp \
  $ROOT/fork/src/voxel_ipc/voxel_refs.cpp \
  $ROOT/fork/src/voxel_ipc/voxel_server.cpp \
  $ROOT/fork/src/voxel_ipc/voxel_input.cpp \
  $ROOT/fork/src/voxel_ipc/voxel_frontend.cpp \
  $ROOT/fork/src/voxel_ipc/voxel_ui_main_menu.cpp \
  $ROOT/fork/src/voxel_ipc/voxel_ui_world.cpp \
  $ROOT/fork/src/voxel_ipc/voxel_ui_chargen.cpp \
  $UI_SRCS \
  -o out/fork-harness
./out/fork-harness out/snapshot.bin
echo "--- Rust proto-crate decode check ---"
export PATH="$HOME/.cargo/bin:$PATH"
if [ -f rust-decode/Cargo.toml ] && command -v cargo >/dev/null 2>&1; then
  (cd rust-decode && cargo run --quiet -- ../out/snapshot.bin)
else
  echo "RUST-DECODE SKIP: cargo not found"
fi

# --- F0 UI serializer + shm round-trip (fork Modern-UI publish) ---
# Guarded skip until Lane B's module TUs exist. When they land, this
# section must be replaced by the real round-trip (exact steps in
# README.md "F0 UI round-trip integration TODO") — it warns loudly
# rather than passing silently, and FORK_HARNESS_REQUIRE_UI=1 turns
# present-but-unwired into a failure for the F0 exit gate.
UI_DIR="$ROOT/fork/src/voxel_ipc"
UI_MISSING=""
for f in voxel_ui_types.h voxel_ui_exporter.h voxel_ui_exporter.cpp \
         voxel_ui_shm.h voxel_ui_shm.cpp; do
  [ -f "$UI_DIR/$f" ] || UI_MISSING="$UI_MISSING $f"
done
if [ -n "$UI_MISSING" ]; then
  echo "UI-ROUNDTRIP SKIP: Lane B UI module incomplete, missing:$UI_MISSING"
elif [ -f ui_roundtrip.cpp ]; then
  echo "--- UI serializer + shm round-trip ---"
  $CXX $CXXFLAGS \
    ui_roundtrip.cpp \
    $UI_DIR/voxel_ui_exporter.cpp \
    $UI_DIR/voxel_ui_shm.cpp \
    $UI_DIR/voxel_server.cpp \
    -o out/ui-roundtrip
  ./out/ui-roundtrip out
  if [ -f rust-decode/Cargo.toml ] && command -v cargo >/dev/null 2>&1; then
    (cd rust-decode && cargo run --quiet -- --ui ../out)
  else
    echo "UI RUST-DECODE SKIP: cargo not found"
  fi
else
  echo "UI-ROUNDTRIP NOT WIRED: Lane B UI module present but ui_roundtrip.cpp"
  echo "does not exist yet — F0 round-trip gate is NOT covered. See README.md"
  echo "'F0 UI round-trip integration TODO'."
  if [ "${FORK_HARNESS_REQUIRE_UI:-0}" = "1" ]; then
    echo "UI-ROUNDTRIP FAIL: FORK_HARNESS_REQUIRE_UI=1 and round-trip unwired"
    exit 1
  fi
fi
