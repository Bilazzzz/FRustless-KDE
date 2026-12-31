// Exercise the actual FFmpeg index lookup without a GPU or a particular video.
#include "../src/linux/va_texture.c"
#include <assert.h>

static int direct_maps, read_maps, reject, malformed;
static int fake_map(AVFrame *dst, const AVFrame *src, int flags) {
    assert(src && dst->format == AV_PIX_FMT_NV12);
    assert(flags & AV_HWFRAME_MAP_READ);
    int direct = flags & AV_HWFRAME_MAP_DIRECT;
    if (direct) {
        direct_maps++;
    } else {
        read_maps++;
    }
    if (reject && (direct || reject == 2)) {
        return -1;
    }
    static uint8_t bytes[96];
    dst->data[0] = bytes;
    dst->data[1] = bytes + 64;
    dst->linesize[0] = dst->width;
    dst->linesize[1] = dst->width - (direct && malformed);
    return 0;
}

static void check_mapping(void) {
    AVFrame *mapped = av_frame_alloc();
    AVFrame src = {0};
    assert(mapped);
    Decoder d = {.frame = &src, .mapped = mapped, .width = 32, .height = 2, .direct = 1, .duration = 1};
    p_av_hwframe_map = fake_map;
    p_av_frame_unref = av_frame_unref;
    assert(map_surface(&d) == 1 && d.direct && direct_maps == 1 && !read_maps);
    assert(fr_va_at(&d, 0.) == -1); // no second map while the output is outstanding
    assert(fr_va_read(&d, mapped->data[0], 63) == -1); // truncated destination
    av_frame_unref(mapped);
    malformed = 1;
    assert(map_surface(&d) == 1 && !d.direct && direct_maps == 2 && read_maps == 1);
    av_frame_unref(mapped);
    assert(map_surface(&d) == 1 && direct_maps == 2 && read_maps == 2);
    av_frame_unref(mapped);
    d.direct = 1;
    reject = 1;
    assert(map_surface(&d) == 1 && !d.direct && direct_maps == 3 && read_maps == 3);
    av_frame_unref(mapped);
    reject = 2;
    assert(map_surface(&d) == -1 && !mapped->data[0]);
    av_frame_free(&mapped);
}

int main(void) {
    check_mapping();
    AVFormatContext *fmt = avformat_alloc_context();
    assert(fmt);
    AVStream *stream = avformat_new_stream(fmt, NULL);
    assert(stream);
    AVCodecContext codec = {0};
    Decoder d = {.fmt = fmt, .codec = &codec, .tick = 1.0 / 1000, .interval = 0.04, .pts = 0.4};
    const double epsilon = 0.00001;
    p_avformat_index_get_entry_from_timestamp = avformat_index_get_entry_from_timestamp;

    assert(!need_seek(&d, 0.44, epsilon)); // regular playback, even without an index
    assert(need_seek(&d, 1.25, epsilon));  // no evidence that the current GOP covers it
    assert(av_add_index_entry(stream, 0, 0, 1, 0, AVINDEX_KEYFRAME) >= 0);
    assert(av_add_index_entry(stream, 1, 1000, 1, 0, 0) >= 0);
    assert(av_add_index_entry(stream, 2, 2000, 1, 0, AVINDEX_KEYFRAME) >= 0);
    assert(!need_seek(&d, 1.25, epsilon)); // continue from 0.4 instead of starting over
    assert(need_seek(&d, 2.0, epsilon));   // a new keyframe
    assert(need_seek(&d, 0.0, epsilon));   // backward jump or loop
    codec.has_b_frames = 1;
    assert(need_seek(&d, 1.25, epsilon));  // can't compare DTS to PTS
    d.pts = 1.72;
    assert(!need_seek(&d, 2.04, epsilon)); // reordered stream, preserve sequential decoding
    codec.has_b_frames = 0;
    assert(!need_seek(&d, 1.96, epsilon)); // no newer key in this short jump
    assert(need_seek(&d, 2.04, epsilon));  // skip seven frames to a confirmed keyframe
    d.pts = 1.96;
    assert(!need_seek(&d, 2.04, epsilon)); // don't flush on an ordinary frame boundary
    d.pts = 2.0;
    assert(!need_seek(&d, 3.0, epsilon));
    assert(need_seek(&d, 15.0, epsilon));  // exceeds the bounded decode loop
    d.pts = -1;
    assert(need_seek(&d, 3.0, epsilon));   // unopened GOP after a long pause
    avformat_free_context(fmt);
    return 0;
}
