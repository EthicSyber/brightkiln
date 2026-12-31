/* Numerics' C API smoke test: the basic functions, arrays made, sliced, changed and counted with, and NumPy's files. */
#include "brightkiln.h"
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define CHECK(x)                                                                                   \
    do {                                                                                           \
        int32_t r_ = (x);                                                                          \
        if (r_ < 0) {                                                                              \
            char m_[256];                                                                          \
            size_t n_ = bk_last_error_message((uint8_t *)m_, sizeof m_ - 1);                       \
            m_[n_ < sizeof m_ ? n_ : sizeof m_ - 1] = 0;                                           \
            fprintf(stderr, "%s:%d: %s -> %d (%s)\n", __FILE__, __LINE__, #x, r_, m_);             \
            exit(1);                                                                               \
        }                                                                                          \
    } while (0)
#define EXPECT(c)                                                                                  \
    do {                                                                                           \
        if (!(c)) {                                                                                \
            fprintf(stderr, "%s:%d: expected %s\n", __FILE__, __LINE__, #c);                       \
            exit(1);                                                                               \
        }                                                                                          \
    } while (0)

int main(void) {
    EXPECT(bk_num_sin(0.0) == 0.0 && bk_num_gamma(5.0) == 24.0 && isnan(bk_num_ln(-1.0)));

    /* a table, less the mean of each column */
    const double numbers[6] = {1, 2, 3, 4, 5, 6};
    const size_t shape[2] = {2, 3};
    const int64_t down = 0;
    BkArray *table = NULL, *means = NULL, *off = NULL;
    CHECK(bk_array_new(BK_DTYPE_F64, shape, 2, numbers, &table));
    CHECK(bk_array_reduce(BK_ARRAY_MEAN, table, &down, 0, &means));
    CHECK(bk_array_binary(BK_ARRAY_SUB, table, means, &off));
    double got[6];
    CHECK(bk_array_read(off, got, sizeof got));
    for (int i = 0; i < 6; i++) EXPECT(got[i] == (i < 3 ? -1.5 : 1.5));

    /* its last column, backwards; a change to it does not show in the table */
    const BkSlice last[2] = {{BK_SLICE_RANGE, BK_SLICE_OPEN, BK_SLICE_OPEN, -1}, {BK_SLICE_AT, -1, 0, 0}};
    BkArray *column = NULL, *nine = NULL;
    const double v = 9;
    CHECK(bk_array_slice(table, last, 2, &column));
    CHECK(bk_array_full(BK_DTYPE_F64, NULL, 0, &v, &nine));
    CHECK(bk_array_assign(column, last, 1, nine));
    BkArrayInfo info;
    CHECK(bk_array_info(column, &info));
    EXPECT(info.dtype == BK_DTYPE_F64 && info.ndim == 1 && info.shape[0] == 2 && info.len == 2 && info.element_size == 8);
    CHECK(bk_array_assign(table, last, 2, nine));
    CHECK(bk_array_read(table, got, sizeof got));
    EXPECT(got[0] == 1 && got[2] == 9 && got[5] == 9);

    /* whole numbers that do not fit are an error, unless they may wrap */
    const uint8_t start = 250, stop = 255, step = 1;
    BkArray *small = NULL, *sum = NULL;
    CHECK(bk_array_arange(BK_DTYPE_U8, &start, &stop, &step, &small));
    EXPECT(bk_array_binary(BK_ARRAY_ADD, small, small, &sum) == BK_ERR_LIMIT && sum == NULL);
    CHECK(bk_array_binary(BK_ARRAY_WRAPPING_ADD, small, small, &sum));
    char text[64];
    size_t n = 0;
    CHECK(bk_array_text(sum, (uint8_t *)text, sizeof text, &n));
    EXPECT(n == 21 && memcmp(text, "[244 246 248 250 252]", n) == 0);

    /* files */
    uint8_t *bytes = NULL;
    size_t len = 0;
    BkArray *back = NULL, *read = NULL;
    CHECK(bk_npy_write(table, &bytes, &len));
    CHECK(bk_npy_read(bytes, len, &back));
    EXPECT(len == 128 + 48 && bk_array_same(table, back) == 1);
    CHECK(bk_buffer_free(bytes, len));
    const char *names[2] = {"table", "sum"};
    const BkArray *both[2] = {table, sum};
    CHECK(bk_npz_write(names, both, 2, 1, &bytes, &len));
    BkNpz *npz = NULL;
    CHECK(bk_npz_from_bytes(bytes, len, 0, &npz));
    CHECK(bk_buffer_free(bytes, len));
    CHECK(bk_npz_count(npz, &n));
    EXPECT(n == 2);
    CHECK(bk_npz_name(npz, 1, (uint8_t *)text, sizeof text, &n));
    EXPECT(n == 3 && memcmp(text, "sum", 3) == 0);
    CHECK(bk_npz_read(npz, "sum", 3, &read));
    EXPECT(bk_array_same(read, sum) == 1);
    CHECK(bk_npz_free(npz));

    BkArray *all[] = {table, means, off, column, nine, small, sum, back, read};
    for (size_t i = 0; i < sizeof all / sizeof *all; i++) CHECK(bk_array_free(all[i]));
    EXPECT(bk_array_live_handles() == 0 && bk_npz_live_handles() == 0);
    puts("numerics C smoke test ok");
    return 0;
}
