/* Numerics' C API smoke test: the basic functions, arrays made, sliced, changed and counted with, NumPy's files,
 * linear algebra, transforms, random numbers, statistics, searches, integrals, curves, sparse matrices,
 * points, shapes and signals. */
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

static int near(double a, double b) { return fabs(a - b) <= 1e-12 * (1 + fabs(b)); }

/* x^2 less the number that `user` points to */
static double square_less(double x, void *user) { return x * x - *(const double *)user; }

/* a valley whose lowest place is (3, -1) */
static double valley(const double *x, size_t n, double *slope, void *user) {
    (void)user;
    if (n != 2) return 0;
    const double a = x[0] - 3, b = x[1] + 1;
    if (slope) {
        slope[0] = 2 * a;
        slope[1] = 8 * b;
    }
    return a * a + 4 * b * b;
}

/* a wall with a window, and the points around it */
static void shapes(void) {
    const double corners[] = {0, 0, 6, 0, 6, 3, 0, 3, 1, 1, 2, 1, 2, 2, 1, 2};
    const int64_t fours[] = {4, 4};
    const size_t table[] = {8, 2}, two = 2;
    BkArray *all = NULL, *counts = NULL, *more = NULL, *numbers = NULL, *t = NULL;
    CHECK(bk_array_new(BK_DTYPE_F64, table, 2, corners, &all));
    CHECK(bk_array_new(BK_DTYPE_I64, &two, 1, fours, &counts));
    double area = 0;
    CHECK(bk_geometry_grow(all, counts, 0.5, BK_CORNERS_SHARP, &more, &numbers));
    EXPECT(bk_geometry_area(more, numbers, &area) == BK_OK && area == 7 * 4);
    BkArrayInfo info;
    CHECK(bk_geometry_triangulate_outlines(all, counts, &t));
    CHECK(bk_array_info(t, &info));
    EXPECT(info.dtype == BK_DTYPE_I64 && info.len == 8 * 3);
    bk_array_free(t);
    CHECK(bk_geometry_hull(all, &t));
    int64_t hull[4];
    CHECK(bk_array_read(t, hull, sizeof hull));
    EXPECT(hull[0] == 0 && hull[3] == 3);
    bk_array_free(t);
    BkNeighbours *n = NULL;
    BkTriangulation *joined = NULL;
    CHECK(bk_neighbours_new(all, &n));
    CHECK(bk_neighbours_nearest(n, all, 1, &t, NULL));
    CHECK(bk_triangulation_new(all, NULL, &joined));
    EXPECT(bk_geometry_live_handles() == 2);
    EXPECT(bk_geometry_combine(all, counts, all, NULL, 0, &more, &numbers) == BK_ERR_NULL);
    EXPECT(bk_geometry_untangle(all, counts, 9, &more, &numbers) == BK_ERR_INVALID);
    int32_t left = 0;
    EXPECT(bk_geometry_turn(corners, corners + 2, corners + 4, &left) == BK_OK && left == 1);
    bk_neighbours_free(n);
    bk_triangulation_free(joined);
    bk_array_free(t);
    bk_array_free(all);
    bk_array_free(counts);
    bk_array_free(more);
    bk_array_free(numbers);
}

/* a wave, without the faster one on it */
static void signals(void) {
    double x[400], y[400];
    for (int i = 0; i < 400; i++) x[i] = sin(i * 0.1) + sin(i * 2.5);
    const size_t n = 400;
    BkArray *a = NULL, *b = NULL, *at = NULL;
    CHECK(bk_array_new(BK_DTYPE_F64, &n, 1, x, &a));
    BkFilter *f = NULL;
    BkRunningFilter *live = NULL;
    CHECK(bk_filter_new(BK_DESIGN_BUTTERWORTH, 4, 0, BK_BAND_LOW, 0.05, 0, 1, &f));
    CHECK(bk_filter_apply(f, a, 1, &b));
    CHECK(bk_array_read(b, y, sizeof y));
    EXPECT(fabs(y[200] - sin(20.0)) < 1e-2);
    CHECK(bk_signal_peaks(b, 0.5, NAN, NAN, 0, &at, NULL));
    BkArrayInfo info;
    CHECK(bk_array_info(at, &info));
    EXPECT(info.len == 7);
    bk_array_free(b);
    CHECK(bk_filter_apply(f, a, 0, &b));
    CHECK(bk_array_read(b, y, sizeof y));
    CHECK(bk_running_filter_new(f, &live));
    CHECK(bk_running_filter_push(live, x, 400, x)); /* in its own place */
    EXPECT(memcmp(x, y, sizeof x) == 0);
    bk_array_free(b);
    const BkPieces pieces = {.length = 100};
    BkArray *back = NULL;
    CHECK(bk_signal_stft(a, &pieces, &b));
    CHECK(bk_signal_istft(b, &pieces, 400, &back));
    CHECK(bk_array_read(back, y, sizeof y));
    EXPECT(fabs(y[200] - sin(20.0) - sin(500.0)) < 1e-12);
    BkKalman *k = NULL;
    CHECK(bk_kalman_motion(1, 1, 0.1, 0.5, &k));
    double likelihood = 1;
    CHECK(bk_kalman_follow(k, a, 1, NULL, NULL, &likelihood));
    EXPECT(likelihood < 0 && bk_signal_live_handles() == 3);
    bk_kalman_free(k);
    bk_filter_free(f);
    bk_running_filter_free(live);
    bk_array_free(a);
    bk_array_free(b);
    bk_array_free(at);
    bk_array_free(back);
}

/* a hundred springs in a row, as a matrix that is nearly all 0 */
static void sparse(void) {
    const size_t n = 100;
    const double side = -1, middle = 2, pull = 1;
    const int64_t which[3] = {-1, 0, 1};
    BkArray *s = NULL, *m = NULL, *b = NULL, *x = NULL, *y = NULL;
    CHECK(bk_array_full(BK_DTYPE_F64, NULL, 0, &side, &s));
    CHECK(bk_array_full(BK_DTYPE_F64, NULL, 0, &middle, &m));
    CHECK(bk_array_full(BK_DTYPE_F64, &n, 1, &pull, &b));
    const BkArray *diagonals[3] = {s, m, s};
    BkSparse *a = NULL;
    CHECK(bk_sparse_from_diagonals(n, n, which, diagonals, 3, &a));
    BkSparseInfo info;
    CHECK(bk_sparse_info(a, &info));
    EXPECT(info.rows == n && info.columns == n && info.stored == 298 && info.dtype == BK_DTYPE_F64);
    double got[100], im = 7;
    CHECK(bk_sparse_get(a, 4, 5, &got[0], &im));
    EXPECT(got[0] == -1 && im == 0);
    /* at once, step by step, and with the triangle kept: spring i gives (i + 1) (100 - i) / 2 */
    BkSolved how;
    const BkSteps steps = {.tolerance = 1e-12, .help = BK_HELP_INCOMPLETE};
    BkSparseFactors *f = NULL;
    CHECK(bk_sparse_cholesky(a, &f));
    for (int k = 0; k < 3; k++) {
        if (k == 0) CHECK(bk_sparse_solve(a, b, &x));
        if (k == 1) CHECK(bk_sparse_conjugate_gradients(a, b, NULL, &steps, &x, &how));
        if (k == 2) CHECK(bk_sparse_factors_solve(f, b, &x));
        CHECK(bk_array_read(x, got, sizeof got));
        for (int i = 0; i < 100; i++) EXPECT(fabs(got[i] - (i + 1) * (100.0 - i) / 2) < 1e-6);
        CHECK(bk_sparse_matmul(a, x, &y));
        CHECK(bk_array_read(y, got, sizeof got));
        EXPECT(fabs(got[50] - 1) < 1e-8);
        bk_array_free(x);
        bk_array_free(y);
    }
    EXPECT(how.steps < 5 && how.residual <= 1e-12);
    EXPECT(bk_sparse_add(a, NULL, &a) == BK_ERR_NULL);
    bk_array_free(s);
    bk_array_free(m);
    bk_array_free(b);
    bk_sparse_free(a);
    bk_sparse_factors_free(f);
    EXPECT(bk_sparse_live_handles() == 0);
}

/* linear algebra, transforms, random numbers, statistics, and functions of the program's own */
static void methods(void) {
    const size_t square[2] = {2, 2}, two = 2, five = 5;
    const double m[4] = {2, 1, 1, 3}, v[2] = {3, 5}, places[5] = {0, 1, 2, 3, 4}, values[5] = {1, 3, 2, 5, 4};
    BkArray *a = NULL, *b = NULL, *x = NULL, *q = NULL, *r = NULL, *wave = NULL, *at = NULL, *y = NULL;
    CHECK(bk_array_new(BK_DTYPE_F64, square, 2, m, &a));
    CHECK(bk_array_new(BK_DTYPE_F64, &two, 1, v, &b));
    CHECK(bk_linalg_solve(a, b, &x));
    double got[5];
    CHECK(bk_array_read(x, got, 2 * sizeof *got));
    EXPECT(near(got[0], 0.8) && near(got[1], 1.4));
    CHECK(bk_linalg_qr(a, 0, &q, &r));
    CHECK(bk_linalg_cond(a, &got[0]));
    EXPECT(near(got[0], (5 + sqrt(5)) / (5 - sqrt(5))));
    CHECK(bk_array_new(BK_DTYPE_F64, &five, 1, places, &at));
    CHECK(bk_array_new(BK_DTYPE_F64, &five, 1, values, &y));
    CHECK(bk_fft_axis(BK_FFT_REAL, y, 0, 0, &wave));
    double sums[6];
    CHECK(bk_array_read(wave, sums, sizeof sums));
    EXPECT(sums[0] == 15 && sums[1] == 0);

    BkGenerator *g = NULL;
    const BkDistribution normal = {BK_DIST_NORMAL, 0, 1};
    CHECK(bk_random_new(42, &g));
    CHECK(bk_random_fraction(g, &got[0]));
    EXPECT(got[0] == 0.7739560485559633); /* as NumPy's default_rng(42) */
    CHECK(bk_dist_at(&normal, BK_DIST_QUANTILE, 0.975, &got[0]));
    EXPECT(near(got[0], 1.959963984540054));
    BkLinearFit fit;
    CHECK(bk_stats_linear_fit(at, y, &fit));
    EXPECT(near(fit.slope, 0.8) && near(fit.intercept, 1.4) && near(fit.r, 0.8));

    double c = 2;
    BkFound root;
    CHECK(bk_root(square_less, &c, 0, 2, &root));
    EXPECT(near(root.x, sqrt(2)) && root.calls > 2);
    EXPECT(bk_root(square_less, &c, 2, 3, &root) == BK_ERR_INVALID);
    double place[2] = {0, 0}, least = 9;
    CHECK(bk_minimize(valley, NULL, 1, place, 2, NULL, &least, NULL));
    EXPECT(fabs(place[0] - 3) < 1e-7 && fabs(place[1] + 1) < 1e-7 && least < 1e-13);
    BkIntegral area;
    CHECK(bk_quad(square_less, &c, 0, 3, 0, &area));
    EXPECT(near(area.value, 3));

    BkSpline *spline = NULL;
    CHECK(bk_spline_cubic(at, y, BK_SPLINE_NATURAL, 0, 0, &spline));
    CHECK(bk_spline_at(spline, 0, 2, &got[0]));
    EXPECT(got[0] == 2);
    const double four[8] = {0, 0, 0, 1, 1, 1, 1, 0};
    BkBezierPath *path = NULL;
    CHECK(bk_bezier_new(four, 1, 2, &path));
    CHECK(bk_bezier_length(path, &got[0]));
    EXPECT(near(got[0], 2));

    BkArray *all[] = {a, b, x, q, r, wave, at, y};
    for (size_t i = 0; i < sizeof all / sizeof *all; i++) CHECK(bk_array_free(all[i]));
    CHECK(bk_random_free(g));
    CHECK(bk_spline_free(spline));
    CHECK(bk_bezier_free(path));
    EXPECT(bk_random_live_handles() == 0 && bk_spline_live_handles() == 0);
}

/* a chart, its layout, and smooth shapes */
/* a curve that gets its slopes from a tape: how hot something is that cools down */
static double cooling(double t, const double *p, size_t n, double *slope, void *user) {
    BkTape *tape = user;
    BkVar x[2], y, minus = {-t, BK_VAR_CONSTANT};
    bk_tape_clear(tape);
    for (size_t i = 0; i < n; i++) bk_tape_variable(tape, p[i], &x[i]);
    bk_tape_binary(tape, BK_ARRAY_MUL, x[1], minus, &y);
    bk_tape_unary(tape, BK_ARRAY_EXP, y, &y);
    bk_tape_binary(tape, BK_ARRAY_MUL, x[0], y, &y);
    if (slope && bk_tape_slopes(tape, y, x, n, slope)) return NAN;
    return y.value;
}

static double volume(const double *b, size_t n, double *slope, void *user) {
    (void)n, (void)slope, (void)user;
    return -b[0] * b[0] * b[1];
}

static double sheet(const double *b, size_t n, double *slope, void *user) {
    (void)n, (void)user;
    if (slope) slope[0] = 4 * b[0] + 4 * b[1], slope[1] = 4 * b[0];
    return 2 * b[0] * b[0] + 4 * b[0] * b[1];
}

static void ball(double t, const double *y, size_t n, double *change, void *user) {
    (void)t, (void)n, (void)user;
    change[0] = y[1];
    change[1] = -9.81 - 0.01 * y[1] * fabs(y[1]);
}

static double height(double t, const double *y, size_t n, void *user) {
    (void)t, (void)n, (void)user;
    return y[0];
}

static void spring(double t, const double *x, size_t n, double *push, void *user) {
    (void)t, (void)user;
    for (size_t i = 0; i < n; i++) push[i] = -x[i];
}

/* fitting, limits and differential equations */
static void solve(void) {
    BkTape *tape = NULL;
    CHECK(bk_tape_new(&tape));
    const double times[7] = {0, 5, 10, 15, 20, 25, 30}, heat[7] = {902, 548, 331, 200, 123, 73, 46};
    double p[2] = {500, 0.05};
    BkFit fit;
    CHECK(bk_fit(cooling, tape, 1, times, heat, 7, p, 2, NULL, &fit));
    EXPECT(fabs(p[0] - 902.3) < 0.1 && fabs(p[1] - 0.1001) < 1e-4);
    double errors[2];
    CHECK(bk_array_read(fit.errors, errors, sizeof errors));
    EXPECT(fabs(errors[0] - 1.03) < 0.01);
    CHECK(bk_fit_free(&fit));
    EXPECT(fit.errors == NULL);
    /* an error on the way is kept until the slopes are asked for */
    BkVar v;
    bk_tape_unary(tape, BK_ARRAY_GAMMA, (BkVar){2, BK_VAR_CONSTANT}, &v);
    bk_tape_variable(tape, 1, &v);
    EXPECT(bk_tape_slopes(tape, v, &v, 1, errors) == BK_ERR_INVALID);
    CHECK(bk_tape_free(tape));

    /* the largest box from 12 of sheet metal, no taller than 3 */
    const double low[2] = {0, 0}, high[2] = {INFINITY, 3};
    const BkCondition metal = {sheet, NULL, 1, -INFINITY, 12};
    const BkLimits limits = {.low = low, .high = high, .conditions = &metal, .n_conditions = 1};
    double box[2] = {1, 1}, value;
    CHECK(bk_minimize_within(volume, NULL, 0, box, 2, &limits, NULL, &value, NULL));
    EXPECT(fabs(box[0] - sqrt(2)) < 1e-6 && fabs(box[1] - sqrt(2)) < 1e-6);

    /* when a ball lands */
    const BkEvent lands = {height, NULL, BK_EVENT_FALLING, 1};
    const BkSolving how = {.events = &lands, .n_events = 1};
    const double start[2] = {0, 20};
    BkSolution *s = NULL;
    CHECK(bk_ode_solve(ball, NULL, 0, 60, start, 2, &how, &s));
    BkSolutionInfo info;
    CHECK(bk_solution_info(s, &info));
    EXPECT(info.stopped && info.events == 1 && fabs(info.end - 3.735) < 1e-3);
    double y[2];
    CHECK(bk_solution_at(s, 1, y));
    EXPECT(y[0] > 13 && y[0] < 15);
    CHECK(bk_solution_free(s));

    const double one = 1, zero = 0;
    BkArray *places = NULL;
    CHECK(bk_motion(spring, NULL, 0, 100, &one, &zero, 1, 1000, 1000, NULL, &places, NULL));
    CHECK(bk_array_read(places, y, sizeof y));
    EXPECT(fabs(y[1] - cos(100)) < 1e-6);
    CHECK(bk_array_free(places));
    EXPECT(bk_tape_live_handles() == 0 && bk_solution_live_handles() == 0);
}

static void charts(void) {
    const double x[] = {1, 10, 100}, y[] = {3, 5, 4}, off[] = {1, 1, 1};
    BkChart *chart = NULL;
    BkChartSeries s;
    CHECK(bk_chart_new(&chart));
    CHECK(bk_chart_series_defaults(&s));
    EXPECT(s.struct_size == sizeof s);
    s.kind = BK_CHART_LINE;
    s.x = x, s.y = y, s.n = 3, s.y_error = off;
    s.label = "speed", s.label_len = 5;
    CHECK(bk_chart_add(chart, &s));
    CHECK(bk_chart_set_scale(chart, BK_CHART_AXIS_X, BK_CHART_SCALE_LOG));
    CHECK(bk_chart_set_range(chart, BK_CHART_AXIS_X, 1, 100));
    CHECK(bk_chart_set_legend(chart, BK_CHART_LEGEND_ON));
    CHECK(bk_chart_set_theme(chart, BK_CHART_THEME_DARK));
    BkChartLayout at;
    double px = 0, py = 0;
    CHECK(bk_chart_layout(chart, 800, 500, &at));
    CHECK(bk_chart_position(chart, 800, 500, 10, 4, &px, &py));
    EXPECT(fabs(px - (at.plot[0] + at.plot[2]) / 2) < 1e-9 && py > at.plot[1] && py < at.plot[3]);
    uint8_t *svg = NULL;
    size_t len = 0;
    CHECK(bk_chart_to_svg(chart, &svg, &len));
    EXPECT(len > 1000 && memcmp(svg, "<svg ", 5) == 0);
    CHECK(bk_buffer_free(svg, len));
    BkSurface *picture = NULL;
    uint32_t pixel = 0;
    CHECK(bk_chart_to_surface(chart, 0.5, &picture));
    EXPECT(bk_surface_width(picture) == 400 && bk_surface_height(picture) == 250);
    const float box[] = {10, 10, 20.5f, 10, 20.5f, 20, 10, 20};
    CHECK(bk_draw_smooth_polygon(picture, box, 4, 0xff0000ffu));
    CHECK(bk_draw_smooth_line(picture, box, 4, 1, 2.5f, 0xff0000ffu));
    CHECK(bk_draw_smooth_ellipse(picture, 40, 40, 9.5f, 9.5f, 0x00ff00ffu));
    CHECK(bk_surface_get_pixel(picture, 15, 15, &pixel));
    EXPECT(pixel == 0xff0000ffu);
    CHECK(bk_surface_free(picture));
    CHECK(bk_chart_free(chart));
    EXPECT(bk_chart_live_handles() == 0);
}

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
    methods();
    sparse();
    shapes();
    signals();
    solve();
    charts();
    puts("numerics C smoke test ok");
    return 0;
}
