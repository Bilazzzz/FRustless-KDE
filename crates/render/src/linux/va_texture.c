// Optional VA-API fast path for progressive, limited-range BT.709 H.264.
// Compile against the distro headers, resolve only their matching ABI at runtime.
#include "half_nv12.h"
#include <dlfcn.h>
#include <math.h>
#include <pthread.h>
#include <libavformat/avformat.h>
#include <libavcodec/avcodec.h>
#include <libavutil/hwcontext.h>

// clang-format off
#define API(X) \
    X(avformat_open_input) X(avformat_close_input) X(av_find_input_format) \
    X(avcodec_find_decoder) X(avcodec_alloc_context3) X(avcodec_parameters_to_context) \
    X(avcodec_free_context) X(avcodec_open2) X(avcodec_send_packet) \
    X(avcodec_receive_frame) X(avcodec_flush_buffers) X(av_read_frame) \
    X(av_seek_frame) X(av_dict_set) X(av_dict_free) X(avformat_index_get_entry_from_timestamp) \
    X(av_hwdevice_ctx_create) X(av_hwframe_map) X(av_frame_alloc) \
    X(av_frame_free) X(av_frame_unref) X(av_packet_alloc) X(av_packet_free) \
    X(av_packet_unref)
// clang-format on
#define DECL(f) static __typeof__(&f) p_##f;
API(DECL)
#define STR1(n) #n
#define STR(n) STR1(n)
static pthread_once_t once = PTHREAD_ONCE_INIT;
static int available;
static void load(void) {
    // Pin the symbols for the lifetime of the worker process.
    void *fmt = dlopen("libavformat.so." STR(LIBAVFORMAT_VERSION_MAJOR), RTLD_LOCAL | RTLD_NOW);
    if (!fmt) {
        return;
    }
    // Check dependencies of this exact library, not a different libav* in the process.
    unsigned (*codec_version)(void) = dlsym(fmt, "avcodec_version");
    unsigned (*util_version)(void) = dlsym(fmt, "avutil_version");
    if (!codec_version || !util_version || codec_version() >> 16 != LIBAVCODEC_VERSION_MAJOR ||
        util_version() >> 16 != LIBAVUTIL_VERSION_MAJOR) {
        return;
    }
#define LOAD(f)                                                                                    \
    if (!(p_##f = dlsym(fmt, #f)))                                                                 \
        return;
    API(LOAD)
    available = 1;
}

typedef struct {
    AVFormatContext *fmt;
    AVCodecContext *codec;
    AVPacket *pkt;
    AVFrame *frame, *mapped;
    int index, draining, direct;
    int width, height;
    double tick, duration, interval, pts;
} Decoder;

void fr_va_close(Decoder *d) {
    if (!d) {
        return;
    }
    p_av_frame_free(&d->mapped);
    p_av_frame_free(&d->frame);
    p_av_packet_free(&d->pkt);
    p_avcodec_free_context(&d->codec);
    p_avformat_close_input(&d->fmt);
    free(d);
}

static enum AVPixelFormat va_only(AVCodecContext *ctx, const enum AVPixelFormat *fmts) {
    (void)ctx;
    for (; *fmts != AV_PIX_FMT_NONE; ++fmts) {
        if (*fmts == AV_PIX_FMT_VAAPI) {
            return *fmts;
        }
    }
    return AV_PIX_FMT_NONE;
}

Decoder *fr_va_open(int fd, const char *node, int width, int height, double *duration, int direct) {
    pthread_once(&once, load);
    if (!available || width < 32 || width > 4096 || width % 32 || height < 2 || height > 4096 ||
        height % 2) {
        return NULL;
    }
    const AVInputFormat *mov = p_av_find_input_format("mov");
    const AVCodec *codec = p_avcodec_find_decoder(AV_CODEC_ID_H264);
    if (!mov || !codec) {
        return NULL;
    }
    Decoder *d = calloc(1, sizeof(*d));
    if (!d) {
        return NULL;
    }
    char path[64];
    snprintf(path, sizeof(path), "/proc/self/fd/%d", fd);
    // Only the supplied memfd. Never follow MOV data references or open network protocols.
    AVDictionary *opts = NULL;
    int ok = p_av_dict_set(&opts, "protocol_whitelist", "file", 0) >= 0 &&
             p_av_dict_set(&opts, "enable_drefs", "0", 0) >= 0 &&
             p_avformat_open_input(&d->fmt, path, mov, &opts) >= 0;
    p_av_dict_free(&opts);
    if (!ok) {
        goto fail;
    }
    AVStream *s = NULL;
    for (unsigned i = 0; i < d->fmt->nb_streams; ++i) {
        AVStream *st = d->fmt->streams[i];
        if (st->codecpar->codec_type != AVMEDIA_TYPE_VIDEO) {
            continue;
        }
        if (s) {
            goto fail;
        }
        s = st;
    }
    if (!s || s->codecpar->codec_id != AV_CODEC_ID_H264 || s->codecpar->width != width ||
        s->codecpar->height != height || (s->start_time != 0 && s->start_time != AV_NOPTS_VALUE) ||
        s->duration <= 0 || s->duration > INT64_MAX / 2 || s->nb_frames <= 0 ||
        s->time_base.den <= 0 || s->time_base.num <= 0) {
        goto fail;
    }
    // Rotated/anamorphic streams need the mpv presentation transform.
    if (s->sample_aspect_ratio.num && s->sample_aspect_ratio.num != s->sample_aspect_ratio.den) {
        goto fail;
    }
#if LIBAVCODEC_VERSION_MAJOR >= 61
    for (int i = 0; i < s->codecpar->nb_coded_side_data; i++) {
        if (s->codecpar->coded_side_data[i].type == AV_PKT_DATA_DISPLAYMATRIX) {
            goto fail;
        }
    }
#else
    for (int i = 0; i < s->nb_side_data; i++) {
        if (s->side_data[i].type == AV_PKT_DATA_DISPLAYMATRIX) {
            goto fail;
        }
    }
#endif
    d->direct = direct;
    d->width = width;
    d->height = height;
    d->index = s->index;
    d->tick = av_q2d(s->time_base);
    d->duration = s->duration * d->tick;
    d->interval = d->duration / s->nb_frames;
    if (d->interval < 1.0 / 120 || d->interval > 0.25) {
        goto fail;
    }
    d->pts = -1;
    d->pkt = p_av_packet_alloc();
    d->frame = p_av_frame_alloc();
    d->mapped = p_av_frame_alloc();
    d->codec = p_avcodec_alloc_context3(codec);
    if (!d->pkt || !d->frame || !d->mapped || !d->codec ||
        p_avcodec_parameters_to_context(d->codec, s->codecpar) < 0) {
        goto fail;
    }
    d->codec->thread_count = 1;
    d->codec->max_pixels = 4096 * 4096;
    d->codec->get_format = va_only;
    if (p_av_hwdevice_ctx_create(&d->codec->hw_device_ctx, AV_HWDEVICE_TYPE_VAAPI, node, NULL, 0) <
            0 ||
        p_avcodec_open2(d->codec, codec, NULL) < 0) {
        goto fail;
    }
    *duration = d->duration;
    return d;
fail:
    fr_va_close(d);
    return NULL;
}

static int next_frame(Decoder *d) {
    // Bound work even for malformed streams containing only non-video packets.
    for (int packets = 0; packets < 1024; ++packets) {
        int r = p_avcodec_receive_frame(d->codec, d->frame);
        if (r != AVERROR(EAGAIN) || d->draining) {
            return r;
        }
        r = p_av_read_frame(d->fmt, d->pkt);
        if (r == AVERROR_EOF) {
            d->draining = 1;
            r = p_avcodec_send_packet(d->codec, NULL);
        } else if (r >= 0) {
            if (d->pkt->stream_index == d->index) {
                r = p_avcodec_send_packet(d->codec, d->pkt);
            }
            p_av_packet_unref(d->pkt);
        }
        if (r < 0) {
            return r;
        }
    }
    return AVERROR_INVALIDDATA;
}

// A forward jump within one GOP is cheaper to finish from the live decoder
// than to seek back and decode the same reference pictures a second time.
// MP4 indexes decode timestamps. Only compare them to PTS without reordering.
static int need_seek(Decoder *d, double seconds, double epsilon) {
    if (seconds + epsilon < d->pts) {
        return 1;
    }
    double delta = seconds - fmax(0, d->pts);
    // For short jumps only flush when there is a verified keyframe at
    // least four frames ahead. Avoid probing the index on normal playback.
    int short_jump = delta <= 0.5;
    if (short_jump && delta < 4 * d->interval) {
        return 0;
    }
    if (d->pts < 0 || d->codec->has_b_frames || delta >= 255 * d->interval) {
        return !short_jump;
    }
    const AVIndexEntry *key = p_avformat_index_get_entry_from_timestamp(
        d->fmt->streams[d->index], (int64_t)(seconds / d->tick), AVSEEK_FLAG_BACKWARD);
    if (!key || !(key->flags & AVINDEX_KEYFRAME) || key->timestamp < 0) {
        return !short_jump;
    }
    double key_pts = key->timestamp * d->tick;
    if (short_jump) {
        return key_pts <= seconds + epsilon && key_pts + epsilon >= d->pts + 4 * d->interval;
    }
    return key_pts > d->pts + epsilon;
}

// A direct mapping avoids Mesa's additional linear NV12 image on AMD.
// It is optional even on a supported GPU: reject unexpected layouts before
// dereferencing either plane and retry the same surface via the copying map.
static int map_nv12(Decoder *d, int flags) {
    AVFrame *cpu = d->mapped;
    cpu->format = AV_PIX_FMT_NV12;
    cpu->width = d->width;
    cpu->height = d->height;
    if (p_av_hwframe_map(cpu, d->frame, AV_HWFRAME_MAP_READ | flags) < 0 ||
        cpu->format != AV_PIX_FMT_NV12 || cpu->width != d->width || cpu->height != d->height ||
        cpu->linesize[0] < d->width || cpu->linesize[1] < d->width || !cpu->data[0] ||
        !cpu->data[1]) {
        p_av_frame_unref(cpu);
        return 0;
    }
    return 1;
}

static int map_surface(Decoder *d) {
    if (d->direct) {
        if (map_nv12(d, AV_HWFRAME_MAP_DIRECT)) {
            return 1;
        }
        d->direct = 0;
    }
    return map_nv12(d, 0) ? 1 : -1;
}

// Return 1 for a mapped frame (must call fr_va_read), 0 if the previous frame
// still covers the clock, -1 to switch to libmpv. No output storage needed yet.
int fr_va_at(Decoder *d, double seconds) {
    if (d->mapped->data[0] || !(seconds >= 0 && seconds < d->duration)) {
        return -1;
    }
    // The renderer supplies f32 seconds. Tolerate rounding, but not a full
    // timebase tick (some streams have one tick per frame).
    const double epsilon = 0.00001;
    if (need_seek(d, seconds, epsilon)) {
        int64_t pos = (int64_t)(seconds / d->tick);
        if (p_av_seek_frame(d->fmt, d->index, pos, AVSEEK_FLAG_BACKWARD) < 0) {
            return -1;
        }
        p_avcodec_flush_buffers(d->codec);
        d->draining = 0;
        d->pts = -1;
    }
    if (d->pts >= 0 && (seconds + epsilon < d->pts + d->interval ||
                        d->pts + d->interval + epsilon >= d->duration)) {
        return 0;
    }
    for (int count = 0; count < 256; ++count) {
        if (next_frame(d) < 0) {
            return -1;
        }
        AVFrame *f = d->frame;
        if (f->width != d->width || f->height != d->height || f->format != AV_PIX_FMT_VAAPI ||
            !f->hw_frames_ctx ||
            ((AVHWFramesContext *)f->hw_frames_ctx->data)->sw_format != AV_PIX_FMT_NV12 ||
            (f->colorspace != AVCOL_SPC_BT709 && f->colorspace != AVCOL_SPC_UNSPECIFIED) ||
            (f->color_trc != AVCOL_TRC_BT709 && f->color_trc != AVCOL_TRC_UNSPECIFIED) ||
            (f->color_primaries != AVCOL_PRI_BT709 &&
             f->color_primaries != AVCOL_PRI_UNSPECIFIED) ||
            (f->sample_aspect_ratio.num &&
             f->sample_aspect_ratio.num != f->sample_aspect_ratio.den) ||
            (f->chroma_location != AVCHROMA_LOC_LEFT && f->chroma_location != AVCHROMA_LOC_CENTER &&
             f->chroma_location != AVCHROMA_LOC_UNSPECIFIED) ||
            f->color_range == AVCOL_RANGE_JPEG || f->pts < 0 ||
#if LIBAVUTIL_VERSION_MAJOR >= 59
            (f->flags & AV_FRAME_FLAG_INTERLACED) ||
#else
            f->interlaced_frame ||
#endif
            f->decode_error_flags)
            return -1;
        double pts = f->pts * d->tick;
        if (pts > seconds + epsilon ||
            (d->pts >= 0 && fabs(pts - d->pts - d->interval) > epsilon)) {
            return -1;
        }
        d->pts = pts;
        if (seconds + epsilon >= pts + d->interval && pts + d->interval + epsilon < d->duration) {
            continue;
        }
        return map_surface(d);
    }
    return -1;
}

// Release the mapping and our own surface reference immediately after conversion.
// Reference pictures in the codec's DPB remain entirely codec-owned.
int fr_va_read(Decoder *d, uint8_t *out, size_t len) {
    AVFrame *cpu = d->mapped;
    if (!cpu->data[0] || !out || len != (size_t)d->width * d->height) {
        return -1;
    }
    half_nv12(cpu->data[0], cpu->linesize[0], cpu->data[1], cpu->linesize[1], d->width,
              d->height, d->frame->chroma_location == AVCHROMA_LOC_LEFT, out);
    p_av_frame_unref(cpu);
    p_av_frame_unref(d->frame);
    return 0;
}
