// Exercise the actual FFmpeg index lookup without a GPU or a particular video.
#include "../src/linux/va_texture.c"
#include <assert.h>

int main(void) {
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
    codec.has_b_frames = 0;
    d.pts = 2.0;
    assert(!need_seek(&d, 3.0, epsilon));
    assert(need_seek(&d, 15.0, epsilon));  // exceeds the bounded decode loop
    d.pts = -1;
    assert(need_seek(&d, 3.0, epsilon));   // unopened GOP after a long pause
    avformat_free_context(fmt);
    return 0;
}
