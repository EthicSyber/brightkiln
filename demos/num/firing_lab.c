/* firing_lab: the log of a kiln, twelve hours of three thermometers, worked through from numbers to charts, with no window.
 *
 *     cc -Iinclude demos/num/firing_lab.c -Ltarget/release -lbrightkiln -lm -o firing_lab
 *     LD_LIBRARY_PATH=target/release ./firing_lab OUT_FOLDER    (DYLD_LIBRARY_PATH on macOS)
 *
 * The log is made up here, with the noise and faults that a real one has, and saved as readings.npy, which NumPy reads too. Then only the
 * readings are used: does one thermometer read too high (a paired t test)? Does the temperature swing, and how often (a Fourier transform)?
 * How fast did the kiln cool, and when may it be opened (a regression and a root)? How much heat did the pots get (an integral)? And how
 * even is the temperature on a shelf (140 linear equations)? The answers are in summary.txt, and in five charts. firing_lab.rs (Rust) and
 * firing_lab.py (Python) do the same work and write the same files, byte for byte (python/tests/test_firing_lab.py checks it).
 * POSIX only (mkdir). */
#include <errno.h>
#include <math.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include "brightkiln.h"

enum { MINUTES = 720, FIRED = 480, ROWS = 10, COLS = 14 }; /* one reading a minute; the heating ends at minute 480 */
#define ROOM 20.0
#define S(t) (t), strlen(t)

static const char *out_dir;
static FILE *summary;

static void fail(const char *what) {
    fprintf(stderr, "firing_lab: %s\n", what);
    exit(1);
}

/* Stops with the library's message when a call fails. */
static void check(int32_t code) {
    if (code >= 0) return;
    char m[512];
    size_t n = bk_last_error_message((uint8_t *)m, sizeof m - 1);
    m[n < sizeof m - 1 ? n : sizeof m - 1] = 0;
    fail(m);
}

/* A line of the summary. */
static void say(const char *fmt, ...) __attribute__((format(printf, 1, 2)));
static void say(const char *fmt, ...) {
    va_list a;
    for (int i = 0; i < 2; i++) {
        va_start(a, fmt);
        vfprintf(i ? summary : stdout, fmt, a);
        va_end(a);
        fputc('\n', i ? summary : stdout);
    }
}

/* ---- arrays: each is kept in a list, and all are freed at the end, so that calls can stand inside one another */

static BkArray *all[256];
static size_t made;

static BkArray *keep(int32_t code, BkArray *a) {
    check(code);
    if (made == sizeof all / sizeof *all) fail("too many arrays");
    return all[made++] = a;
}

/* An array from numbers in memory (NULL: zeros), of `cols` numbers, or of `rows` rows of them. */
static BkArray *table(const double *v, size_t rows, size_t cols) {
    BkArray *a = NULL;
    const size_t shape[2] = {rows, cols};
    int32_t code = bk_array_new(BK_DTYPE_F64, rows ? shape : shape + 1, rows ? 2 : 1, v, &a);
    return keep(code, a);
}
static BkArray *list(const double *v, size_t n) { return table(v, 0, n); }

/* The numbers from `from` up to but not including `to`. */
static BkArray *count(double from, double to) {
    BkArray *a = NULL;
    const double one = 1;
    int32_t code = bk_array_arange(BK_DTYPE_F64, &from, &to, &one, &a);
    return keep(code, a);
}

/* `a` and `b`, element by element, and `a` with one number. */
static BkArray *both(uint32_t op, const BkArray *a, const BkArray *b) {
    BkArray *r = NULL;
    int32_t code = bk_array_binary(op, a, b, &r);
    return keep(code, r);
}
static BkArray *with(uint32_t op, const BkArray *a, double b) { return both(op, a, list(&b, 1)); }

static BkArray *each(uint32_t op, const BkArray *a) {
    BkArray *r = NULL;
    int32_t code = bk_array_unary(op, a, &r);
    return keep(code, r);
}

/* What the three rows come to at each minute. */
static BkArray *down(uint32_t op, const BkArray *a, size_t ddof) {
    BkArray *r = NULL;
    const int64_t axis = 0;
    int32_t code = bk_array_reduce(op, a, &axis, ddof, &r);
    return keep(code, r);
}

/* What the whole array comes to. */
static double whole(uint32_t op, const BkArray *a, size_t ddof) {
    BkArray *r = NULL;
    double v = 0;
    int32_t code = bk_array_reduce(op, a, NULL, ddof, &r);
    check(bk_array_read(keep(code, r), &v, sizeof v));
    return v;
}

static BkArray *part(const BkArray *a, BkSlice at) {
    BkArray *r = NULL;
    int32_t code = bk_array_slice(a, &at, 1, &r);
    return keep(code, r);
}
static BkSlice range(int64_t from, int64_t to, int64_t step) {
    BkSlice s = {BK_SLICE_RANGE, from, to, step};
    return s;
}
static BkSlice at(int64_t place) {
    BkSlice s = {BK_SLICE_AT, place, 0, 0};
    return s;
}

/* The numbers of an array, `n` of them, for a chart. The next call but three writes over them. */
static const double *numbers(const BkArray *a, size_t n) {
    static double room[4][MINUTES + 1];
    static int next;
    double *v = room[next++ % 4];
    if (n > MINUTES + 1) fail("too many numbers");
    check(bk_array_read(a, v, n * sizeof *v));
    return v;
}

/* ---- charts */

static BkChart *chart(const char *title, const char *x, const char *y, uint32_t w, uint32_t h) {
    BkChart *c = NULL;
    check(bk_chart_new(&c));
    check(bk_chart_set_title(c, S(title)));
    check(bk_chart_set_label(c, BK_CHART_AXIS_X, S(x)));
    check(bk_chart_set_label(c, BK_CHART_AXIS_Y, S(y)));
    check(bk_chart_set_size(c, w, h));
    return c;
}

static BkChartSeries series(uint32_t kind, const double *x, const double *y, size_t n, const char *label) {
    BkChartSeries s;
    check(bk_chart_series_defaults(&s));
    s.kind = kind, s.x = x, s.y = y, s.n = n;
    s.label = label, s.label_len = strlen(label);
    return s;
}

static const char *in_out(const char *name) {
    static char path[4096];
    if (snprintf(path, sizeof path, "%s/%s", out_dir, name) >= (int)sizeof path) fail("the folder's name is too long");
    return path;
}

static void save(BkChart *c, const char *name) { check(bk_chart_save(c, S(in_out(name)))); }

/* ---- the firing */

/* The temperature that the kiln was set to, as a curve: up slowly while the pots dry, then faster, then held. */
static BkSpline *program(void) {
    const double minutes[] = {0, 120, 240, 380, 420, FIRED}, degrees[] = {ROOM, 120, 600, 1000, 1040, 1040};
    BkSpline *s = NULL;
    check(bk_spline_monotone(list(minutes, 6), list(degrees, 6), &s));
    return s;
}

static BkArray *planned_at(const BkSpline *plan, const BkArray *t) {
    BkArray *a = NULL;
    int32_t code = bk_spline_array(plan, 0, t, &a);
    return keep(code, a);
}

/* What the three thermometers said: rows of readings, one a minute. */
static BkArray *measure(const BkSpline *plan) {
    BkArray *hot = count(0, FIRED), *late = count(FIRED, MINUTES);
    /* the controller switches on and off every 16 minutes */
    BkArray *waves = with(BK_ARRAY_MUL, each(BK_ARRAY_SIN_PI, with(BK_ARRAY_DIV, hot, 8)), 6);
    BkArray *faster = each(BK_ARRAY_EXP, with(BK_ARRAY_DIV, with(BK_ARRAY_SUB, late, FIRED), -130));
    const BkArray *two[] = {both(BK_ARRAY_ADD, planned_at(plan, hot), waves), with(BK_ARRAY_ADD, with(BK_ARRAY_MUL, faster, 1020), ROOM)};
    BkArray *truth = NULL, *noise = NULL;
    int32_t code = bk_array_concat(two, 2, 0, &truth);
    keep(code, truth);

    BkGenerator *rng = NULL;
    const size_t shape[2] = {3, MINUTES};
    const BkDistribution normal = {BK_DIST_NORMAL, 0, 2};
    check(bk_random_new(1040, &rng));
    code = bk_random_array(rng, shape, 2, &normal, &noise);
    keep(code, noise);
    bk_random_free(rng);
    const double fault[] = {0, 0, 3.5}; /* and the third reads too high */
    return both(BK_ARRAY_ADD, both(BK_ARRAY_ADD, truth, noise), table(fault, 3, 1));
}

/* Is one of them off? Takes its fault out. */
static BkArray *thermometers(const BkArray *readings) {
    BkArray *others = down(BK_ARRAY_MEAN, part(readings, range(0, 2, 1)), 0), *third = part(readings, at(2));
    BkArray *more = both(BK_ARRAY_SUB, third, others), *fixed = NULL;
    BkTest test;
    double low, high;
    check(bk_stats_t_test_pairs(third, others, BK_SIDE_BOTH, &test));
    check(bk_stats_mean_interval(more, 0.95, &low, &high));
    say("thermometer 3 reads %.2f to %.2f degrees above the others (p %s)", low, high, test.p < 0.001 ? "< 0.001" : "not small");
    int32_t code = bk_array_clone(readings, &fixed);
    keep(code, fixed);
    const BkSlice row = at(2);
    check(bk_array_assign(fixed, &row, 1, with(BK_ARRAY_SUB, third, whole(BK_ARRAY_MEAN, more, 0))));
    return fixed;
}

/* How the temperature swings about the program, by the strength of each period. */
static void swing(const BkArray *mean, const BkSpline *plan) {
    BkArray *off = both(BK_ARRAY_SUB, part(mean, range(0, FIRED, 1)), planned_at(plan, count(0, FIRED))), *waves = NULL, *often = NULL;
    int32_t code = bk_fft_axis(BK_FFT_REAL, off, 0, 0, &waves);
    keep(code, waves);
    code = bk_fft_freq(FIRED, 1.0 / 60, 1, &often);
    keep(code, often);
    const double *strength = numbers(with(BK_ARRAY_MUL, each(BK_ARRAY_ABS, waves), 2.0 / FIRED), FIRED / 2 + 1);
    int best = 1;
    for (int i = 1; i <= FIRED / 2; i++) {
        if (strength[i] > strength[best]) best = i;
    }
    say("it swings every %.1f minutes, %.1f degrees up and down", (double)FIRED / best, strength[best]);
    BkChart *c = chart("What swings", "swings an hour", "degrees", 640, 400);
    BkChartSeries s = series(BK_CHART_LINE, numbers(often, FIRED / 2 + 1) + 1, strength + 1, 120, "");
    check(bk_chart_set_scale(c, BK_CHART_AXIS_Y, BK_CHART_SCALE_LOG));
    check(bk_chart_add(c, &s));
    save(c, "swing.svg");
    bk_chart_free(c);
}

/* How far the fitted line is above 40 degrees over the room. (The product has a line of its own: some compilers
 * would else round it and the sum as one, and the last digits would not be Rust's and Python's.) */
static double above_40(double x, void *user) {
    const BkLinearFit *fit = user;
    volatile double grown = fit->slope * x;
    return bk_num_exp(fit->intercept + grown) - 40;
}

/* Cooling is a straight line in the logarithm. Where does it reach 60 degrees? */
static void cooling(const BkArray *mean) {
    BkArray *t = count(FIRED, MINUTES), *above = with(BK_ARRAY_SUB, part(mean, range(FIRED, BK_SLICE_OPEN, 1)), ROOM);
    BkLinearFit fit;
    BkFound open;
    check(bk_stats_linear_fit(t, each(BK_ARRAY_LN, above), &fit));
    check(bk_root(above_40, &fit, FIRED, 5000, &open));
    say("it cools by half every %.1f minutes (r squared %.5f)", -bk_num_ln(2) / fit.slope, fit.r * fit.r);
    say("it can be opened after %.1f hours, at 60 degrees", open.x / 60);
    const double ends[] = {FIRED, open.x};
    BkArray *line = each(BK_ARRAY_EXP, with(BK_ARRAY_ADD, with(BK_ARRAY_MUL, list(ends, 2), fit.slope), fit.intercept));
    BkChart *c = chart("Cooling", "minutes", "degrees above the room", 640, 400);
    check(bk_chart_set_scale(c, BK_CHART_AXIS_Y, BK_CHART_SCALE_LOG));
    BkSlice tenth = range(BK_SLICE_OPEN, BK_SLICE_OPEN, 10);
    BkChartSeries s = series(BK_CHART_SCATTER, numbers(part(t, tenth), 24), numbers(part(above, tenth), 24), 24, "measured");
    check(bk_chart_add(c, &s));
    s = series(BK_CHART_LINE, ends, numbers(line, 2), 2, "fit");
    s.dashed = 1;
    check(bk_chart_add(c, &s));
    save(c, "cooling.svg");
    bk_chart_free(c);
}

/* How much a minute at a temperature does to clay, against one at 1040 degrees. */
static double work(double celsius) { return bk_num_exp(30000 * (1 / 1313.15 - 1 / (celsius + 273.15))); }

static double planned_work(double t, void *plan) {
    double celsius = NAN;
    bk_spline_at(plan, 0, t, &celsius);
    return work(celsius);
}

/* The heat work of the firing: planned, and as it was. */
static void heat(const BkArray *mean, BkSpline *plan) {
    BkIntegral planned;
    BkArray *had = NULL;
    double each_minute[MINUTES], sum;
    check(bk_quad(planned_work, plan, 0, FIRED, 1e-9, &planned));
    check(bk_array_read(mean, each_minute, sizeof each_minute));
    for (int i = 0; i < MINUTES; i++) each_minute[i] = work(each_minute[i]);
    int32_t code = bk_integrate_trapezoid(list(each_minute, MINUTES), count(0, MINUTES), 0, &had);
    check(bk_array_read(keep(code, had), &sum, sizeof sum));
    say("heat work: %.1f minutes at 1040 degrees, %.1f planned", sum, planned.value);
}

/* The temperature on a shelf between its edges, where each place has the mean of its four neighbours. */
static void shelf(void) {
    enum { N = ROWS * COLS };
    static double a[N][N];
    double b[N] = {0};
    for (int r = 0; r < ROWS; r++) {
        for (int c = 0; c < COLS; c++) {
            const int near[4][2] = {{r - 1, c}, {r + 1, c}, {r, c - 1}, {r, c + 1}};
            int here = r * COLS + c;
            a[here][here] = 1;
            for (int i = 0; i < 4; i++) {
                int y = near[i][0], x = near[i][1];
                if (y >= 0 && y < ROWS && x >= 0 && x < COLS)
                    a[here][y * COLS + x] = -0.25;
                else /* the back, the door, and the heating at both sides */
                    b[here] += 0.25 * (y < 0 ? 1042 : y == ROWS ? 1030 : 1048);
            }
        }
    }
    BkArray *x = NULL;
    int32_t code = bk_linalg_solve(table(a[0], N, N), list(b, N), &x);
    keep(code, x);
    say("on the shelf it is %.1f to %.1f degrees", whole(BK_ARRAY_MIN, x, 0), whole(BK_ARRAY_MAX, x, 0));
    BkChart *c = chart("The shelf from above", "heating at both sides, the door in front", "", 640, 420);
    check(bk_chart_set_label(c, BK_CHART_AXIS_COLOR, S("degrees")));
    BkChartSeries s = series(BK_CHART_HEAT_MAP, NULL, numbers(x, N), 0, "");
    s.rows = ROWS, s.cols = COLS;
    check(bk_chart_add(c, &s));
    save(c, "shelf.svg");
    bk_chart_free(c);
}

/* What is left is noise. Is it a normal distribution? */
static void noise(const BkArray *fixed, const BkArray *mean) {
    enum { BINS = 24 };
    const int64_t flat = -1;
    BkArray *left = NULL, *counts = NULL, *edges = NULL, *x = NULL, *bell = NULL;
    int32_t code = bk_array_reshape(both(BK_ARRAY_SUB, fixed, mean), &flat, 1, &left);
    keep(code, left);
    double std = whole(BK_ARRAY_STD, left, 1);
    const BkDistribution normal = {BK_DIST_NORMAL, 0, std};
    BkTest test;
    check(bk_stats_ks_test(left, &normal, &test));
    say("the noise: %.2f degrees%s", std, test.p > 0.05 ? ", as a normal distribution has it" : "");

    const double ends[2] = {-6, 6};
    int64_t n[BINS], total = 0;
    double density[BINS];
    code = bk_stats_histogram(left, NULL, BINS, ends, &counts, &edges);
    keep(code, counts);
    keep(code, edges);
    check(bk_array_read(counts, n, sizeof n));
    const double *e = numbers(edges, BINS + 1);
    for (int i = 0; i < BINS; i++) total += n[i];
    for (int i = 0; i < BINS; i++) density[i] = (double)n[i] / (double)total / (e[i + 1] - e[i]);
    BkChart *c = chart("Noise", "degrees off the mean", "density", 640, 400);
    BkChartSeries s = series(BK_CHART_HISTOGRAM, e, density, BINS, "readings");
    check(bk_chart_add(c, &s));
    code = bk_array_linspace(BK_DTYPE_F64, -6, 6, 121, &x);
    keep(code, x);
    code = bk_dist_array(&normal, BK_DIST_PDF, x, &bell);
    keep(code, bell);
    s = series(BK_CHART_LINE, numbers(x, 121), numbers(bell, 121), 121, "normal");
    check(bk_chart_add(c, &s));
    save(c, "noise.svg");
    bk_chart_free(c);
}

/* The whole firing: what was measured, the program, and how far apart the three are, ten times as large. */
static void firing(const BkArray *fixed, const BkArray *mean, const BkSpline *plan) {
    BkArray *hours = with(BK_ARRAY_DIV, count(0, MINUTES), 60), *some = part(hours, range(0, FIRED, 20));
    BkChart *c = chart("A firing", "hours", "degrees", 800, 450);
    BkChartSeries s = series(BK_CHART_LINE, numbers(hours, MINUTES), numbers(mean, MINUTES), MINUTES, "measured");
    check(bk_chart_add(c, &s));
    s = series(BK_CHART_LINE, numbers(some, 24), numbers(planned_at(plan, with(BK_ARRAY_MUL, some, 60)), 24), 24, "program");
    s.dashed = 1;
    check(bk_chart_add(c, &s));
    const BkSlice marks = range(30, BK_SLICE_OPEN, 60);
    BkArray *spread = with(BK_ARRAY_MUL, down(BK_ARRAY_STD, fixed, 1), 10);
    s = series(BK_CHART_SCATTER, numbers(part(hours, marks), 12), numbers(part(mean, marks), 12), 12, "spread x 10");
    s.y_error = numbers(part(spread, marks), 12);
    check(bk_chart_add(c, &s));
    save(c, "firing.svg");
    save(c, "firing.png");
    bk_chart_free(c);
}

/* Makes a folder and those that it is in. */
static void make_folder(const char *path) {
    char p[4096];
    if (snprintf(p, sizeof p, "%s", path) >= (int)sizeof p) fail("the folder's name is too long");
    for (char *c = p + 1;; c++) {
        if (*c && *c != '/') continue;
        char was = *c;
        *c = 0;
        if (mkdir(p, 0777) && errno != EEXIST) fail("cannot make the folder");
        if (!(*c = was)) return;
    }
}

int main(int argc, char **argv) {
    if (argc != 2 || !*argv[1]) {
        fprintf(stderr, "usage: %s OUT_FOLDER\n", argv[0]);
        return 2;
    }
    out_dir = argv[1];
    make_folder(out_dir);
    if (!(summary = fopen(in_out("summary.txt"), "wb"))) fail("cannot write summary.txt");

    BkSpline *plan = program();
    BkArray *readings = measure(plan);
    check(bk_npy_save(readings, S(in_out("readings.npy"))));

    BkArray *fixed = thermometers(readings), *mean = down(BK_ARRAY_MEAN, fixed, 0);
    swing(mean, plan);
    cooling(mean);
    heat(mean, plan);
    shelf();
    noise(fixed, mean);
    firing(fixed, mean, plan);

    bk_spline_free(plan);
    while (made) bk_array_free(all[--made]);
    if (fclose(summary)) fail("cannot write summary.txt");
    if (bk_array_live_handles() || bk_chart_live_handles() || bk_spline_live_handles() || bk_random_live_handles()) fail("something was not freed");
    printf("wrote %s\n", out_dir);
    return 0;
}
