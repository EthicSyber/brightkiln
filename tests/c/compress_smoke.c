/* Compression and zip archives C API smoke test (0.34): DEFLATE round trips in the three wrappers and the
 * checksums, an archive written with a stored mimetype first, a deflated entry with options, a directory and a
 * comment, read back entry by entry, a raw copy renamed, a damaged CRC with its kind, a safe path, the _ctl forms
 * with a control (0.36: the same bytes, then BK_ERR_CANCELLED once it is cancelled), and no handle left behind. */
#include "brightkiln.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define CHECK(x)                                                                     \
    do {                                                                             \
        int32_t r_ = (x);                                                            \
        if (r_ < 0) {                                                                \
            char m_[256];                                                            \
            size_t n_ = bk_last_error_message((uint8_t *)m_, sizeof m_ - 1);        \
            m_[n_ < sizeof m_ ? n_ : sizeof m_ - 1] = 0;                             \
            fprintf(stderr, "%s:%d: %s -> %d (%s)\n", __FILE__, __LINE__, #x, r_, m_); \
            exit(1);                                                                 \
        }                                                                            \
    } while (0)
#define EXPECT(c)                                                            \
    do {                                                                     \
        if (!(c)) {                                                          \
            fprintf(stderr, "%s:%d: expected %s\n", __FILE__, __LINE__, #c); \
            exit(1);                                                         \
        }                                                                    \
    } while (0)

static void add(BkZipWriter *w, const char *name, const void *data, size_t len, const char *opts) {
    CHECK(bk_zip_writer_add(w, name, strlen(name), data, len, opts, opts ? strlen(opts) : 0));
}

int main(void) {
    /* whole buffers */
    static uint8_t text[20000];
    for (size_t i = 0; i < sizeof text; i++) text[i] = (uint8_t)("brightkiln "[i % 11] ^ (i / 1000));
    EXPECT(bk_crc32(0, (const uint8_t *)"123456789", 9) == 0xCBF43926u);
    EXPECT(bk_adler32(1, (const uint8_t *)"Wikipedia", 9) == 0x11E60398u);
    uint32_t formats[3] = {BK_COMPRESS_RAW, BK_COMPRESS_ZLIB, BK_COMPRESS_GZIP};
    for (int f = 0; f < 3; f++) {
        uint8_t *z = NULL, *back = NULL;
        size_t zn = 0, bn = 0;
        CHECK(bk_deflate(text, sizeof text, formats[f], 6, &z, &zn));
        EXPECT(zn < sizeof text / 4);
        CHECK(bk_inflate(z, zn, f == 0 ? BK_COMPRESS_RAW : BK_COMPRESS_AUTO, 0, &back, &bn));
        EXPECT(bn == sizeof text && memcmp(back, text, bn) == 0);
        bk_buffer_free(z, zn);
        bk_buffer_free(back, bn);
    }

    /* with a control: the same bytes, then cancelled */
    {
        BkControl *c = NULL;
        CHECK(bk_control_new(&c));
        uint8_t *z1 = NULL, *z2 = NULL;
        size_t n1 = 0, n2 = 0;
        CHECK(bk_deflate(text, sizeof text, BK_COMPRESS_GZIP, 6, &z1, &n1));
        CHECK(bk_deflate_ctl(text, sizeof text, BK_COMPRESS_GZIP, 6, c, &z2, &n2));
        EXPECT(n1 == n2 && memcmp(z1, z2, n1) == 0);
        bk_buffer_free(z2, n2);
        CHECK(bk_control_cancel(c));
        EXPECT(bk_control_cancelled(c) == 1);
        EXPECT(bk_inflate_ctl(z1, n1, BK_COMPRESS_AUTO, 0, c, &z2, &n2) == BK_ERR_CANCELLED);
        uint32_t kind = 0;
        uint64_t at = 0;
        CHECK(bk_compress_error(&kind, &at));
        EXPECT(kind == BK_COMPRESS_E_CANCELLED);
        BkZipWriter *cw = NULL;
        CHECK(bk_zip_writer_new(&cw));
        EXPECT(bk_zip_writer_add_ctl(cw, "a", 1, text, sizeof text, NULL, 0, c) == BK_ERR_CANCELLED);
        CHECK(bk_control_reset(c));
        CHECK(bk_zip_writer_add_ctl(cw, "a", 1, text, sizeof text, NULL, 0, c));
        CHECK(bk_zip_writer_free(cw));
        bk_buffer_free(z1, n1);
        CHECK(bk_control_free(c));
        EXPECT(bk_control_live_handles() == 0);
    }

    /* an archive */
    BkZipWriter *w = NULL;
    CHECK(bk_zip_writer_new(&w));
    add(w, "mimetype", "image/openraster", 16, "{\"method\": \"stored\"}");
    add(w, "data/text.txt", text, sizeof text, "{\"level\": 9, \"time\": [2026, 11, 26, 12, 0, 0], \"comment\": \"hi\"}");
    CHECK(bk_zip_writer_add_dir(w, "Thumbnails", 10, NULL, 0));
    CHECK(bk_zip_writer_set_comment(w, (const uint8_t *)"C", 1));
    EXPECT(bk_zip_writer_add(w, "mimetype", 8, NULL, 0, NULL, 0) == BK_ERR_INVALID); /* names are unique */
    uint8_t *zip = NULL;
    size_t zip_len = 0;
    CHECK(bk_zip_writer_finish(w, &zip, &zip_len));
    CHECK(bk_zip_writer_free(w));
    EXPECT(memcmp(zip + 30, "mimetypeimage/openraster", 24) == 0); /* stored first, as OpenRaster needs */

    BkZipReader *r = NULL;
    CHECK(bk_zip_reader_from_bytes(zip, zip_len, NULL, 0, &r));
    BkZipArchive a;
    CHECK(bk_zip_reader_info(r, &a));
    EXPECT(a.count == 3 && a.zip64 == 0 && a.comment_len == 1 && a.comment[0] == 'C');
    BkZipEntry e;
    CHECK(bk_zip_reader_entry(r, 1, &e));
    EXPECT(strcmp(e.name, "data/text.txt") == 0 && e.method == BK_ZIP_DEFLATED && e.size == sizeof text);
    EXPECT(e.dos_date == (uint32_t)(((2026 - 1980) << 9) | (11 << 5) | 26) && e.dos_time == (12u << 11));
    EXPECT(e.comment_len == 2 && strcmp(e.comment, "hi") == 0 && e.crc32 == bk_crc32(0, text, sizeof text));
    CHECK(bk_zip_reader_entry(r, 2, &e));
    EXPECT(e.is_dir == 1 && strcmp(e.name, "Thumbnails/") == 0);
    size_t idx = 0;
    EXPECT(bk_zip_reader_find(r, "data/text.txt", 13, &idx) == 1 && idx == 1);
    EXPECT(bk_zip_reader_find(r, "nope", 4, &idx) == 0);
    uint8_t *got = NULL;
    size_t got_len = 0;
    CHECK(bk_zip_reader_read(r, 1, &got, &got_len));
    EXPECT(got_len == sizeof text && memcmp(got, text, got_len) == 0);
    bk_buffer_free(got, got_len);

    /* a raw copy, renamed */
    CHECK(bk_zip_writer_new(&w));
    CHECK(bk_zip_writer_add_raw(w, r, 1, "copy.txt", 8));
    uint8_t *copy = NULL;
    size_t copy_len = 0;
    CHECK(bk_zip_writer_finish(w, &copy, &copy_len));
    CHECK(bk_zip_writer_free(w));
    BkZipReader *c = NULL;
    CHECK(bk_zip_reader_from_bytes(copy, copy_len, NULL, 0, &c));
    CHECK(bk_zip_reader_read(c, 0, &got, &got_len));
    EXPECT(got_len == sizeof text && memcmp(got, text, got_len) == 0);
    bk_buffer_free(got, got_len);
    CHECK(bk_zip_reader_free(c));
    bk_buffer_free(copy, copy_len);
    CHECK(bk_zip_reader_free(r));

    /* a damaged CRC in the central directory: the second central header is the text's */
    size_t at = 0;
    int seen = 0;
    for (size_t i = 0; i + 4 <= zip_len; i++) {
        if (memcmp(zip + i, "PK\x01\x02", 4) == 0 && ++seen == 2) {
            at = i;
            break;
        }
    }
    EXPECT(seen == 2);
    zip[at + 16] ^= 1;
    CHECK(bk_zip_reader_from_bytes(zip, zip_len, NULL, 0, &r));
    EXPECT(bk_zip_reader_read(r, 1, &got, &got_len) == BK_ERR_DECODE);
    uint32_t kind = 0;
    uint64_t offset = 0;
    CHECK(bk_compress_error(&kind, &offset));
    EXPECT(kind == BK_COMPRESS_E_CHECKSUM && offset > 0);
    EXPECT(bk_zip_reader_read(r, 0, &got, &got_len) == BK_OK);
    bk_buffer_free(got, got_len);
    CHECK(bk_zip_reader_free(r));
    bk_buffer_free(zip, zip_len);

    /* safe paths */
    char path[32];
    size_t plen = 0;
    CHECK(bk_zip_safe_path("./data//layer.png", 17, (uint8_t *)path, sizeof path, &plen));
    EXPECT(plen == 14 && memcmp(path, "data/layer.png", 14) == 0);
    EXPECT(bk_zip_safe_path("../x", 4, (uint8_t *)path, sizeof path, &plen) == BK_ERR_INVALID);

    EXPECT(bk_zip_reader_live_handles() == 0 && bk_zip_writer_live_handles() == 0);
    printf("compress smoke ok\n");
    return 0;
}
