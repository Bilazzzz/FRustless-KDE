#include <immintrin.h>
#include <stdint.h>
#include <string.h>
// 12-tap, 2:1 Lanczos-3. Source samples sit at offsets ±0.5, ±1.5, ... ±5.5.
// sinc(x/2) * sinc(x/6), normalized and rounded to Q14. Sum = 16384.
static const int16_t coeff[] = {7314, 2220, -1092, -557, 247, 60};

#define AVX2 __attribute__((target("avx2")))
typedef __m256i V;
#define SPLAT _mm256_set1_epi16

// Filter 8 output columns. Each multiply-add handles two adjacent taps.
static AVX2 inline V horizontal(const uint8_t *src) {
    V sum = _mm256_set1_epi32(256);
    for (int i = 0; i < 12; i += 2) {
        int a = coeff[i < 6 ? 5 - i : i - 6];
        int b = coeff[i < 6 ? 4 - i : i - 5];
        V weights = _mm256_set1_epi32((uint16_t)a | ((uint32_t)b << 16));
        V pixels = _mm256_cvtepu8_epi16(_mm_loadu_si128((const __m128i *)(src + i)));
        sum = _mm256_add_epi32(sum, _mm256_madd_epi16(pixels, weights));
    }
    return _mm256_srai_epi32(sum, 9); // retain 5 fractional bits
}

static AVX2 inline V scale(V value, int coefficient) {
    return _mm256_mulhrs_epi16(value, SPLAT(coefficient));
}

// Left-sited 4:2:0: the output pixel center is 1/4 chroma sample to
// the right of the stored UV pair. Evaluate Lanczos-3 at that phase.
// One padded row handles both edges; no speculative read past the plane.
static AVX2 inline V left_chroma(const uint8_t *uv, int component) {
    static const int16_t phase[] = {987, -4367, 29254, 8880, -2228, 242};
    V sum = _mm256_setzero_si256();
    for (int k = 0; k < 6; ++k) {
        V pair = _mm256_loadu_si256((const V *)(uv + 2 * k));
        V value = component ? _mm256_srli_epi16(pair, 8) : _mm256_and_si256(pair, SPLAT(255));
        value = _mm256_slli_epi16(_mm256_sub_epi16(value, SPLAT(128)), 6);
        sum = _mm256_add_epi16(sum, scale(value, phase[k]));
    }
    return sum;
}

static AVX2 void half_nv12(const uint8_t *y, int sy, const uint8_t *uv, int suv, int width,
                           int height, int left, uint8_t *dst) {
    // One input row padded for edge replication. Keep only 12 filtered rows.
    uint8_t row[4096 + 10];
    V ring[12][2048 / 16];
    const int columns = width / 32;
    for (int r = -5; r < height + 5; ++r) {
        const uint8_t *line = y + (size_t)sy * (r < 0 ? 0 : r >= height ? height - 1 : r);
        memset(row, line[0], 5);
        memcpy(row + 5, line, width);
        memset(row + 5 + width, line[width - 1], 5);
        for (int x = 0; x < columns; ++x) {
            V a = horizontal(row + x * 32), b = horizontal(row + x * 32 + 16);
            ring[(r + 5) % 12][x] = _mm256_permute4x64_epi64(_mm256_packs_epi32(a, b), 0xd8);
        }
        if (r < 6 || (r & 1)) {
            continue;
        }
        if (left) {
            memcpy(row, uv, 2);
            memcpy(row + 2, uv, 2);
            memcpy(row + 4, uv, width);
            for (int i = 0; i < 3; ++i) {
                memcpy(row + 4 + width + i * 2, uv + width - 2, 2);
            }
        }
        V *lines[12];
        for (int i = 0; i < 12; ++i) {
            lines[i] = ring[(r - 6 + i) % 12];
        }
        for (int x = 0; x < columns; ++x) {
            V luma = SPLAT(-16 * 32);
            for (int i = 0; i < 6; ++i) {
                V pair = _mm256_add_epi16(lines[i][x], lines[11 - i][x]);
                luma = _mm256_add_epi16(luma, scale(pair, 2 * coeff[5 - i]));
            }
            // Limited range BT.709 at the target pixel center.
            V u, v;
            if (left) {
                u = left_chroma(row + x * 32, 0);
                v = left_chroma(row + x * 32, 1);
            } else {
                V chroma = _mm256_loadu_si256((const V *)(uv + x * 32));
                u = _mm256_sub_epi16(_mm256_and_si256(chroma, SPLAT(255)), SPLAT(128));
                v = _mm256_sub_epi16(_mm256_srli_epi16(chroma, 8), SPLAT(128));
                u = _mm256_slli_epi16(u, 6);
                v = _mm256_slli_epi16(v, 6);
            }
            V gray = _mm256_add_epi16(scale(luma, 19077), SPLAT(8));
            V red = _mm256_srai_epi16(_mm256_add_epi16(gray, scale(v, 14686)), 4);
            V green = _mm256_srai_epi16(
                _mm256_add_epi16(gray, _mm256_add_epi16(scale(u, -1747), scale(v, -4366))), 4);
            V blue = _mm256_srai_epi16(_mm256_add_epi16(gray, scale(u, 17305)), 4);
            V rb = _mm256_packus_epi16(red, blue), ga = _mm256_packus_epi16(green, SPLAT(255));
            V rg = _mm256_unpacklo_epi8(rb, ga), ba = _mm256_unpackhi_epi8(rb, ga);
            V lo = _mm256_unpacklo_epi16(rg, ba), hi = _mm256_unpackhi_epi16(rg, ba);
            _mm256_storeu_si256((V *)dst, _mm256_permute2x128_si256(lo, hi, 0x20));
            _mm256_storeu_si256((V *)(dst + 32), _mm256_permute2x128_si256(lo, hi, 0x31));
            dst += 64;
        }
        if (r < height + 4) {
            uv += suv;
        }
    }
}
