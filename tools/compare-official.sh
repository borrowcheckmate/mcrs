#!/usr/bin/env bash
# Compares this firmware with the official MeshCore repeater on the simulated
# mesh, and prints a Markdown table. It downloads the official code and the
# encryption library that uses, and builds both unchanged. Needs git, curl and
# a C++ compiler. With `play` it only writes `target/mesh.html`, which plays both back.
# With `load` it measures spam and throughput instead, and with `chart` only
# writes the chart of the README and its table in `docs/src/`. `capacity` finds the
# highest rate at which 90% and 75% of the messages still arrive.
set -eu
cd "$(dirname "$0")/.."
shim=$PWD/crates/terp-repeater/tests/mesh/official
work=$PWD/target/official-source
mkdir -p "$work/include" "$work/ed25519" "$work/objects" "$work/spiffs-objects"

fetch() { # directory, repository, commit
    [ "$(git -C "$work/$1" rev-parse HEAD 2>/dev/null)" = "$3" ] && return
    rm -rf "${work:?}/$1"
    git init --quiet "$work/$1"
    git -C "$work/$1" fetch --quiet --depth 1 "$2" "$3"
    git -C "$work/$1" checkout --quiet FETCH_HEAD
}
# repeater-v1.19.0
fetch meshcore https://github.com/meshcore-dev/MeshCore.git a2921870ce519bc05db29e1a8aa6d717ba19624c
fetch arduinolibs https://github.com/rweather/arduinolibs.git 37a76b8f7516568e1c575b6dc9268da1ccaac6b6
# The filesystem it uses on ESP32 boards, from the ESP-IDF 4.4.7 it is built with.
fetch spiffs https://github.com/pellepl/spiffs.git 0dbb3f71c5f6fae3747a9d935372773762baf852
# The filesystem it uses on nRF boards, from the version it is built with.
nrf=https://raw.githubusercontent.com/meshcore-dev/Adafruit_nRF52_Arduino/d541301665b40959682252911e57b11df3ee651a
mkdir -p "$work/littlefs1"
for file in lfs.c lfs.h lfs_util.c lfs_util.h; do
    curl -fsSL "$nrf/libraries/Adafruit_LittleFS/src/littlefs/$file" -o "$work/littlefs1/$file"
done

for header in Arduino Stream FS LittleFS RTClib CayenneLPP; do
    echo "#include \"$shim/arduino.h\"" > "$work/include/$header.h"
done
# Its configuration includes these two headers of its own tests.
printf '#include <stdint.h>\ntypedef int32_t s32_t;\ntypedef uint32_t u32_t;\ntypedef int16_t s16_t;\ntypedef uint16_t u16_t;\ntypedef int8_t s8_t;\ntypedef uint8_t u8_t;\n' > "$work/include/params_test.h"
: > "$work/include/testrunner.h"
core=$work/meshcore/src
crypto=$work/arduinolibs/libraries/Crypto
rm -f "$work"/objects/* "$work"/ed25519/* "$work"/spiffs-objects/*
# As ESP-IDF configures it, where that differs from its own defaults. It writes
# some unset bytes of its stack, which would differ between images.
(cd "$work/spiffs-objects" && cc -c -O2 -w -fPIC -ftrivial-auto-var-init=zero -I"$work/include" -I"$work/spiffs/src" -I"$work/spiffs/src/default" \
    -DSPIFFS_OBJ_META_LEN=4 -DSPIFFS_USE_MAGIC=1 -DSPIFFS_USE_MAGIC_LENGTH=1 -DSPIFFS_HAL_CALLBACK_EXTRA=1 \
    "$work"/spiffs/src/*.c "$shim/spiffs.c")
# Apart, as it has a sha512 and the other library a SHA512.
(cd "$work/ed25519" && cc -c -O2 -w -fPIC "$work"/meshcore/lib/ed25519/*.c)
(
    cd "$work/objects"
    cc -c -O2 -w -fPIC -I"$work/littlefs1" -DLFS_NO_ASSERT=1 -DLFS_NO_WARN -DLFS_NO_ERROR \
        "$work"/littlefs1/*.c "$shim/littlefs1.c"
    c++ -c -O2 -w -fPIC -std=c++17 -I"$work/include" -I"$crypto" \
        "$crypto"/{AES128,AESCommon,BigNumberUtil,BlockCipher,Crypto,Curve25519,Ed25519,Hash,SHA256,SHA512}.cpp
    # Our radio settings, which both need to share a mesh. The rest is its own
    # default build. The platform only decides which files and chip features it looks for.
    c++ -c -O2 -w -fPIC -std=c++17 -DRP2040_PLATFORM -DMAX_NEIGHBOURS=50 \
        -DLORA_FREQ=869.618 -DLORA_BW=62.5 -DLORA_SF=7 -DLORA_CR=5 \
        -I"$work/include" -I"$shim" -I"$core" -I"$work/meshcore/examples/simple_repeater" \
        -I"$work/meshcore/lib/ed25519" -I"$crypto" \
        "$core"/{Dispatcher,Identity,Mesh,Packet,Utils}.cpp \
        "$core"/helpers/{AdvertDataHelpers,ClientACL,CommonCLI,CommonGpsPrefs,CommonRadioPrefs,ConfigSerializer,DynamicConfigSerializer,IdentityStore,RegionMap,StaticPoolPacketManager,TransportKeyStore,TxtDataHelpers}.cpp \
        "$work/meshcore/examples/simple_repeater/MyMesh.cpp" "$shim/shim.cpp"
)
rm -f "$work/libofficial.a"
ar rcs "$work/libofficial.a" "$work"/ed25519/*.o "$work"/objects/*.o "$work"/spiffs-objects/*.o

case $(uname) in Darwin) runtime=c++ ;; *) runtime=stdc++ ;; esac
export RUSTFLAGS="--cfg official -L $work -l static=official -l $runtime"
export CARGO_TARGET_DIR=$PWD/target/official
run() {
    # Cargo doesn't notice a new library.
    rm -f "$CARGO_TARGET_DIR"/release/deps/mesh-*
    cargo test --quiet --release --locked -p terp-repeater --test mesh -- "$@" >&2
}
if [ "${1:-}" = play ]; then
    run --ignored write_viewer
    exit
fi
if [ "${1:-}" = load ]; then
    MESH_AFTER=$work/load run --ignored load::table::table
    cat "$work/load"
    exit
fi
if [ "${1:-}" = capacity ]; then
    MESH_AFTER=$work/capacity run --ignored load::capacity::
    cat "$work/capacity"
    exit
fi
if [ "${1:-}" = chart ]; then
    MESH_AFTER=$PWD/docs/src run --ignored load::table::write_chart
    exit
fi
run official::
MESH_AFTER=$work/defaults run --ignored official_table
MCRS_PROFILE=$shim/settings.conf MESH_AFTER=$work/settings run --ignored official_table

echo "| Mesh | Firmware | Delivered | Time to cross | Collisions | Airtime |"
echo "| --- | --- | --- | --- | --- | --- |"
sort "$work/defaults" "$work/settings"
