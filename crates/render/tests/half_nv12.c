// No GPU, FFmpeg, copyrighted clips or Rust harness required. From the repository root:
// cc -O2 -fsanitize=address,undefined crates/render/tests/half_nv12.c -lm -o /tmp/test-half &&
// /tmp/test-half
#include "../src/linux/half_nv12.h"
#include <math.h>
#include <stdio.h>
#include <stdlib.h>

static double sinc(double x) { return x == 0 ? 1 : sin(M_PI * x) / (M_PI * x); }

static void weights(double *w, int step, double phase) {
    double sum = 0;
    for (int i = 0; i < 6 * step; ++i) {
        double x = (i - 3 * step + 1 - phase) / step;
        w[i] = sinc(x) * sinc(x / 3);
        sum += w[i];
    }
    for (int i = 0; i < 6 * step; ++i) {
        w[i] /= sum;
    }
}

static int clip(int i, int n) { return i < 0 ? 0 : i >= n ? n - 1 : i; }
static void check(int width, int height, int pad, int left) {
    const int stride = width + pad;
    uint8_t *y = malloc(height * stride), *uv = malloc(height * stride / 2),
            *rgba = malloc(width * height);
    for (int i = 0; i < height * stride; ++i) {
        y[i] = (uint8_t)(i * 73 + (i / 7) * 29);
    }
    for (int i = 0; i < height * stride / 2; ++i) {
        uv[i] = (uint8_t)(i * 51 + (i / 13) * 23);
    }
    half_nv12(y, stride, uv, stride, width, height, left, rgba);
    double l[12], c[6];
    weights(l, 2, 0.5);
    weights(c, 1, left ? 0.25 : 0);
    for (int j = 0; j < height / 2; j++) {
        for (int i = 0; i < width / 2; i++) {
            double gray = -16, u = -128, v = -128;
            for (int r = 0; r < 12; r++) {
                for (int k = 0; k < 12; k++) {
                    int x = clip(2 * i + k - 5, width), h = clip(2 * j + r - 5, height);
                    gray += l[r] * l[k] * y[h * stride + x];
                }
            }
            gray *= 255. / 219.;
            for (int k = 0; k < 6; k++) {
                int x = 2 * clip(i + k - 2, width / 2);
                u += c[k] * uv[j * stride + x];
                v += c[k] * uv[j * stride + x + 1];
            }
            double rgb[] = {gray + 1.79274107 * v, gray - .21324861 * u - .53290933 * v,
                            gray + 2.11240179 * u};
            const uint8_t *p = rgba + 4 * (j * width / 2 + i);
            for (int k = 0; k < 3; k++) {
                if (abs(p[k] - clip((int)round(rgb[k]), 256)) > 1 || p[3] != 255) {
                    fprintf(stderr, "NV12 mismatch at (%d,%d) channel %d: %d, wanted %.2f\n", i, j,
                            k, p[k], rgb[k]);
                    abort();
                }
            }
        }
    }
    free(y);
    free(uv);
    free(rgba);
}
int main(void) {
    if (!__builtin_cpu_supports("avx2")) {
        puts("SKIP: AVX2 unavailable");
        return 0;
    }
    for (int pad = 0; pad < 4; pad++) {
        for (int phase = 0; phase < 2; phase++) {
            check(32, 2, pad, phase);
            check(4096, 6, pad, phase);
            check(96, 98, pad, phase);
        }
    }
    puts("PASS: AVX2 agrees with double precision to one code value");
}
