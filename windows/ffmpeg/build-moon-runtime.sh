#!/usr/bin/env bash
# Linux/WSL, llvm-mingw, NASM, Meson, Ninja, pkg-config, Make. Builds in a
# fresh directory. Existing FFmpeg source/runtime and installed files stay intact.
# Usage: bash build-moon-runtime.sh FFmpegSource.tar.gz dav1d-1.5.5.tar.xz /path/to/bin/x86_64-w64-mingw32- NEW_OUTPUT_DIR
set -euo pipefail
if [[ $# != 4 ]]; then echo "usage: $0 FFMPEG_SOURCE_TAR DAV1D_TAR LLVM_MINGW_CROSS_PREFIX NEW_OUTPUT_DIR" >&2; exit 2; fi
ff=$(realpath -- "$1"); dav=$(realpath -- "$2"); cross=$(realpath -m -- "$3"); out=$(realpath -m -- "$4")
here=$(cd -- "$(dirname -- "$0")" && pwd); jobs=${JOBS:-4}; nasm=$(command -v "${NASM:-nasm}")
[[ ! -e "$out" && -x "${cross}clang" && -x "${cross}dlltool" && -x "$nasm" && "$jobs" =~ ^[1-9][0-9]*$ ]] || { echo 'A fresh output directory, working llvm-mingw cross-prefix (clang and dlltool) and NASM are required' >&2; exit 2; }
printf '%s  %s\n' b00416cc99f775f834752cf7afb5af51adc3f8c64f883486a13314cfd4dd7561 "$ff" ca96b1d0ba3f01f55de7231d775892b64994ba061aaeeaaa4f662a390b3abf9e "$dav" | sha256sum --check --strict
mkdir -p -- "$(dirname -- "$out")"; work=$(mktemp -d "${TMPDIR:-/tmp}/mirrorage-moon.XXXXXXXX")
echo "Build workspace (preserved for inspection): $work"
tar -xf "$ff" -C "$work";tar -xf "$dav" -C "$work"
for f in dxva2.c dxva2_hevc.c dxva2_internal.h; do cp -- "$here/patches/$f" "$work/FFmpegSource/libavcodec/$f"; done
cat > "$work/cross.meson" <<EOF
[binaries]
c='${cross}clang'
ar='${cross}ar'
strip='${cross}strip'
windres='${cross}windres'
nasm='$nasm'
[host_machine]
system='windows'
cpu_family='x86_64'
cpu='x86_64'
endian='little'
EOF
meson setup "$work/dav-build" "$work/dav1d-1.5.5" --cross-file "$work/cross.meson" --prefix "$work/dav-install" --libdir lib --buildtype release --default-library static -Denable_tools=false -Denable_examples=false -Denable_tests=false
ninja -C "$work/dav-build" -j"$jobs"; ninja -C "$work/dav-build" install
mkdir "$work/ff-build"; cd "$work/ff-build";export PKG_CONFIG_LIBDIR="$work/dav-install/lib/pkgconfig" PKG_CONFIG_PATH=''
"$work/FFmpegSource/configure" --prefix="$work/ff-install" --arch=x86_64 --target-os=mingw32 --enable-cross-compile --cross-prefix="$cross" \
 --x86asmexe="$nasm" --enable-shared --disable-static --disable-autodetect --disable-all --pkg-config=pkg-config --pkg-config-flags=--static \
 --enable-avcodec --enable-avformat --enable-avutil --enable-dxva2 --enable-d3d11va --enable-libdav1d \
 --enable-decoder=hevc,aac,h264,av1,libdav1d --enable-parser=h264,hevc,av1 \
 --enable-hwaccel=hevc_d3d11va,hevc_d3d11va2,hevc_dxva2,h264_d3d11va,h264_d3d11va2,h264_dxva2,av1_d3d11va,av1_d3d11va2,av1_dxva2
make -j"$jobs"; make install
mkdir -- "$out";mkdir "$out/bin" "$out/lib"
cp -- "$work/ff-install/bin/"*.dll "$out/bin/";cp -- "$work/ff-install/lib/"*.a "$out/lib/";cp -r -- "$work/ff-install/include" "$out/"
# Export COFF import libraries usable by MSVC CMake/Visual Studio; .dll.a
# alone is not a portable Windows SDK contract.
for pair in "avcodec 63" "avutil 61"; do
    read -r component major <<< "$pair"
    "${cross}dlltool" -m i386:x86-64 -D "$component-$major.dll" \
      -d "$work/ff-install/lib/$component-$major.def" -l "$out/lib/$component.lib"
done
cp -- config_components.h "$out/";cp -- "$work/dav1d-1.5.5/COPYING" "$out/dav1d-COPYING"
sha256sum "$out/bin/"*.dll

