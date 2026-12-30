#!/usr/bin/env bash
# Optional real-GPU regression: VA-API H.264, libmpv, AVX2 and FFmpeg with libx264.
set -euo pipefail
cd "$(dirname "$0")/../.."
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
# Only the test links FFmpeg directly; the portable worker still uses dlopen.
read -ra ffmpeg_flags <<< "$(pkg-config --cflags --libs libavformat libavcodec libavutil)"
cc -O2 -Wall -Wextra -Werror crates/render/tests/va_seek.c "${ffmpeg_flags[@]}" \
    -pthread -ldl -lm -o "$tmp/test-seek"
"$tmp/test-seek"
export FRAME_VA_TEST_MP4=$tmp/regular.mp4 FRAME_VA_TEST_VFR=$tmp/gap.mp4
# Red for 12 frames, then blue. One keyframe forces decoding across the gap.
pattern='color=black:s=3840x2160:r=12:d=2,geq=lum=if(lt(N\,12)\,63\,32):cb=if(lt(N\,12)\,102\,240):cr=if(lt(N\,12)\,240\,118)'
for output in "$FRAME_VA_TEST_MP4" "$FRAME_VA_TEST_VFR"; do
    filter=$pattern
    if [[ $output == "$FRAME_VA_TEST_VFR" ]]; then
        filter+=',setpts=PTS+gte(N\,6)'
    fi
    ffmpeg -nostdin -v error -f lavfi -i "$filter" -pix_fmt yuv420p -fps_mode passthrough \
        -c:v libx264 -x264-params colormatrix=bt709:scenecut=0 -g 24 -preset ultrafast "$output"
done
cargo test --locked -p frame-render --lib va_texture_ -- --ignored --test-threads=1 | tee "$tmp/result"
# No false green when built without the optional headers.
grep -q 'test result: ok. 2 passed;' "$tmp/result"
