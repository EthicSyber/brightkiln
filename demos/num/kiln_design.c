/* kiln_design: plans a kiln before it is built: its wall, its first firing and what it costs to run, with no window.
 *
 *     cc -ffp-contract=off -Iinclude demos/num/kiln_design.c -Ltarget/release -lbrightkiln -lm -o kiln_design
 *     LD_LIBRARY_PATH=target/release ./kiln_design OUT_FOLDER    (DYLD_LIBRARY_PATH on macOS)
 *
 * The wall is made of shapes: a block of brick, less the chamber and the grooves for the heating wire. Points scattered over it are joined to
 * triangles, and how the heat goes through them is a few thousand sparse equations. What the wall loses goes into two differential equations, the
 * chamber and the brick, in which a controller switches the heating at two temperatures. A thermometer with noise and faults writes a log of
 * that. Then only the log is used: a filter and its peaks say how often the controller switched, and a curve is fitted to the cooling. Last comes the
 * cheapest wall of two materials that does not get too hot to touch. The answers are in summary.txt, and in four charts. kiln_design.rs (Rust)
 * and kiln_design.py (Python) do the same work and write the same files, byte for byte (python/tests/test_kiln_design.py checks it): for that, the
 * compiler must not round a product and a sum as one, which is what -ffp-contract=off says. POSIX only (mkdir). */
#include <errno.h>
#include <math.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include "brightkiln.h"

#define WIDE 90.0 /* the kiln from above, in centimetres */
#define DEEP 80.0
#define ROOM 20.0 /* degrees */
#define HOT 1040.0
#define BRICK 0.0025   /* watts through a centimetre of brick, for each degree */
#define INSIDE 0.02    /* watts into a square centimetre of it, for each degree */
#define OUTSIDE 0.0012 /* and out of it */
#define TALL 70.0      /* how high the chamber is */
#define S(t) (t), strlen(t)
enum { MOST = 8192, MINUTES = 600, FIRED = 300, CELLS = 81 }; /* points, triangles and edges at most; the log; a table of costs */
#define WHITE 0xffffffffu
#define BLACK 0x000000ffu

static const char *out_dir;
static FILE *summary;

static void fail(const char *what) {
    fprintf(stderr, "kiln_design: %s\n", what);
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

static BkArray *all[64];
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

static BkArray *whole(const int64_t *v, size_t rows, size_t cols) {
    BkArray *a = NULL;
    const size_t shape[2] = {rows, cols};
    int32_t code = bk_array_new(BK_DTYPE_I64, rows ? shape : shape + 1, rows ? 2 : 1, v, &a);
    return keep(code, a);
}

/* How many numbers an array has, or rows if it is a table. */
static size_t size(const BkArray *a) {
    BkArrayInfo info;
    check(bk_array_info(a, &info));
    return info.shape[0];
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


/* ---- the wall */

/* A shape: the corners of all its outlines, and how many each outline has. */
typedef struct {
    BkArray *corners, *counts;
} Shape;

static void square(double *v, double x0, double y0, double x1, double y1) {
    const double corners[8] = {x0, y0, x1, y0, x1, y1, x0, y1};
    memcpy(v, corners, sizeof corners);
}

static Shape shape_of(const double *corners, size_t outlines) {
    const int64_t four[8] = {4, 4, 4, 4, 4, 4, 4, 4};
    Shape s = {table(corners, outlines * 4, 2), whole(four, 0, outlines)};
    return s;
}

static Shape combine(Shape a, Shape b, uint32_t how) {
    Shape s = {NULL, NULL};
    int32_t code = bk_geometry_combine(a.corners, a.counts, b.corners, b.counts, how, &s.corners, &s.counts);
    keep(code, s.corners);
    keep(code, s.counts);
    return s;
}

/* The wall from above: a block less the chamber, with four grooves for the wire at each side. */
static Shape wall(void) {
    double block[8], chamber[8], grooves[8][8];
    square(block, 0, 0, WIDE, DEEP);
    square(chamber, 16, 16, WIDE - 16, DEEP - 16);
    for (int i = 0; i < 4; i++) {
        double y = 22 + 10.0 * i;
        square(grooves[2 * i], 13, y, 17, y + 4);
        square(grooves[2 * i + 1], WIDE - 17, y, WIDE - 13, y + 4);
    }
    Shape hollow = combine(shape_of(chamber, 1), shape_of(grooves[0], 8), BK_COMBINE_JOIN);
    return combine(shape_of(block, 1), hollow, BK_COMBINE_SUBTRACT);
}

/* Points, the sides between them that lie on the outlines, and the triangles. */
static double points[MOST][2];
static int64_t edges[MOST][2], triangles[MOST][3];
static size_t n_points, n_edges, n_triangles;

static void add_point(double x, double y) {
    if (n_points == MOST) fail("too many points");
    points[n_points][0] = x;
    points[n_points++][1] = y;
}

/* Which of some places are inside a shape: 1, on it: 0, or outside: -1. */
static void are_inside(Shape s, const double *at, size_t n, int8_t *out) {
    BkArray *a = NULL;
    int32_t code = bk_geometry_inside(s.corners, s.counts, table(at, n, 2), &a);
    check(bk_array_read(keep(code, a), out, n * sizeof *out));
}

/* Points on the outlines, a centimetre apart or less, and within; and the triangles between them that are brick. */
static void mesh(Shape shape) {
    static double corners[256][2], some[2 * MOST][2];
    static int8_t where[2 * MOST];
    static int64_t found[2 * MOST][3];
    int64_t counts[16];
    size_t outlines = size(shape.counts);
    if (outlines > 16 || size(shape.corners) > 256) fail("too many corners");
    check(bk_array_read(shape.counts, counts, outlines * sizeof *counts));
    check(bk_array_read(shape.corners, corners, size(shape.corners) * sizeof *corners));
    for (size_t o = 0, at = 0; o < outlines; at += (size_t)counts[o++]) {
        size_t first = n_points, n = (size_t)counts[o];
        for (size_t i = 0; i < n; i++) {
            const double *a = corners[at + i], *b = corners[at + (i + 1) % n];
            double parts = ceil(fmax(fabs(b[0] - a[0]), fabs(b[1] - a[1]))); /* (all sides go along an axis) */
            for (double k = 0; k < parts; k++) add_point(a[0] + (b[0] - a[0]) * k / parts, a[1] + (b[1] - a[1]) * k / parts);
        }
        for (size_t k = first; k < n_points; k++, n_edges++) {
            edges[n_edges][0] = (int64_t)k;
            edges[n_edges][1] = (int64_t)(k + 1 < n_points ? k + 1 : first);
        }
    }

    Shape deep = {NULL, NULL}; /* not too near to the outlines */
    int32_t code = bk_geometry_grow(shape.corners, shape.counts, -0.6, BK_CORNERS_SHARP, &deep.corners, &deep.counts);
    keep(code, deep.corners);
    keep(code, deep.counts);
    BkGenerator *rng = NULL;
    BkArray *scattered = NULL;
    const double low[2] = {0, 0}, high[2] = {WIDE, DEEP};
    check(bk_random_new(1040, &rng));
    code = bk_geometry_scatter(rng, low, high, 2, 1.2, &scattered);
    bk_random_free(rng);
    size_t n = size(keep(code, scattered));
    if (n > 2 * MOST) fail("too many points");
    check(bk_array_read(scattered, some, n * sizeof *some));
    are_inside(deep, some[0], n, where);
    for (size_t i = 0; i < n; i++) {
        if (where[i] > 0) add_point(some[i][0], some[i][1]);
    }

    BkTriangulation *net = NULL;
    BkArray *all_of_them = NULL;
    check(bk_triangulation_new(table(points[0], n_points, 2), whole(edges[0], n_edges, 2), &net));
    code = bk_triangulation_arrays(net, &all_of_them, NULL, NULL);
    bk_triangulation_free(net);
    n = size(keep(code, all_of_them));
    if (n > 2 * MOST) fail("too many triangles");
    check(bk_array_read(all_of_them, found, n * sizeof *found));
    for (size_t i = 0; i < n; i++) {
        const double *a = points[found[i][0]], *b = points[found[i][1]], *c = points[found[i][2]];
        for (int k = 0; k < 2; k++) some[i][k] = (a[k] + b[k] + c[k]) / 3;
    }
    are_inside(shape, some[0], n, where);
    for (size_t i = 0; i < n; i++) {
        if (where[i] <= 0) continue;
        if (n_triangles == MOST) fail("too many triangles");
        memcpy(triangles[n_triangles++], found[i], sizeof *found);
    }
}

/* Numbers of the matrix, and where they are. */
static int64_t rows[10 * MOST], columns[10 * MOST];
static double values[10 * MOST];
static size_t n_values;

static void add(int64_t row, int64_t column, double value) {
    if (n_values == 10 * MOST) fail("too many numbers");
    rows[n_values] = row, columns[n_values] = column, values[n_values++] = value;
}

static int outer(const double *p) { return p[0] == 0 || p[0] == WIDE || p[1] == 0 || p[1] == DEEP; }

static double length_of(const int64_t *edge) {
    const double *p = points[edge[0]], *q = points[edge[1]];
    return fabs(q[0] - p[0]) + fabs(q[1] - p[1]);
}

/* The temperature at each point. Gives the watts that go out through each centimetre of height. */
static double heat(double *t) {
    static double b[MOST];
    for (size_t j = 0; j < n_triangles; j++) { /* the heat that goes through a triangle */
        const int64_t *at = triangles[j];
        const double *p = points[at[0]], *q = points[at[1]], *r = points[at[2]];
        const double side[3][2] = {{q[1] - r[1], r[0] - q[0]}, {r[1] - p[1], p[0] - r[0]}, {p[1] - q[1], q[0] - p[0]}};
        double twice = side[2][1] * side[1][0] - side[1][1] * side[2][0];
        for (int i = 0; i < 3; i++) {
            for (int k = 0; k < 3; k++) add(at[i], at[k], BRICK * (side[i][0] * side[k][0] + side[i][1] * side[k][1]) / (2 * fabs(twice)));
        }
    }
    for (size_t e = 0; e < n_edges; e++) { /* into the brick from the chamber, and out to the room */
        int out = outer(points[edges[e][0]]);
        double each = (out ? OUTSIDE : INSIDE) * length_of(edges[e]) / 2;
        for (int k = 0; k < 2; k++) {
            add(edges[e][k], edges[e][k], each);
            b[edges[e][k]] += each * (out ? ROOM : HOT);
        }
    }
    BkSparse *a = NULL;
    BkSparseFactors *f = NULL;
    BkArray *x = NULL;
    check(bk_sparse_from_triplets(n_points, n_points, whole(rows, 0, n_values), whole(columns, 0, n_values), list(values, n_values), &a));
    check(bk_sparse_cholesky(a, &f));
    int32_t code = bk_sparse_factors_solve(f, list(b, n_points), &x);
    check(bk_array_read(keep(code, x), t, n_points * sizeof *t));
    bk_sparse_factors_free(f);
    bk_sparse_free(a);
    double lost = 0;
    for (size_t e = 0; e < n_edges; e++) {
        const int64_t *edge = edges[e];
        if (outer(points[edge[0]])) lost += OUTSIDE * length_of(edge) * ((t[edge[0]] + t[edge[1]]) / 2 - ROOM);
    }
    return lost;
}

/* A table as a heat map, or its contours at some levels. */
static BkChartSeries cells(uint32_t kind, const double *table, size_t rows, size_t cols, double x0, double x1, double y0, double y1, const char *label) {
    BkChartSeries s = series(kind, NULL, table, 0, label);
    s.rows = rows, s.cols = cols, s.has_extent = 1;
    s.extent[0] = x0, s.extent[1] = x1, s.extent[2] = y0, s.extent[3] = y1;
    return s;
}

/* The temperatures as colours, with lines of equal heat and the outlines of the wall. */
static void draw_wall(Shape shape, const double *t) {
    enum { ACROSS = 181, ALONG = 161 };
    static double grid[ALONG][ACROSS];
    BkArray *x = NULL, *y = NULL, *on_grid = NULL;
    BkScattered *surface = NULL;
    int32_t code = bk_array_linspace(BK_DTYPE_F64, 0, WIDE, ACROSS, &x);
    keep(code, x);
    code = bk_array_linspace(BK_DTYPE_F64, 0, DEEP, ALONG, &y);
    keep(code, y);
    check(bk_scattered_new(table(points[0], n_points, 2), list(t, n_points), 0, &surface));
    code = bk_scattered_grid(surface, x, y, &on_grid);
    bk_scattered_free(surface);
    check(bk_array_read(keep(code, on_grid), grid, sizeof grid));

    BkChart *c = chart("The wall from above", "centimetres", "", 720, 600);
    check(bk_chart_set_label(c, BK_CHART_AXIS_COLOR, S("degrees")));
    BkChartSeries s = cells(BK_CHART_HEAT_MAP, grid[0], ALONG, ACROSS, -0.25, WIDE + 0.25, -0.25, DEEP + 0.25, "");
    check(bk_chart_add(c, &s));
    const double levels[5] = {200, 400, 600, 800, 1000};
    s = cells(BK_CHART_CONTOURS, grid[0], ALONG, ACROSS, -0.25, WIDE + 0.25, -0.25, DEEP + 0.25, "");
    s.x = levels, s.n = 5, s.color = WHITE;
    check(bk_chart_add(c, &s));
    double corners[256][2], along[2][257];
    int64_t counts[16];
    check(bk_array_read(shape.counts, counts, size(shape.counts) * sizeof *counts));
    check(bk_array_read(shape.corners, corners, size(shape.corners) * sizeof *corners));
    for (size_t o = 0, at = 0; o < size(shape.counts); at += (size_t)counts[o++]) {
        size_t n = (size_t)counts[o];
        for (size_t i = 0; i <= n; i++) {
            for (int k = 0; k < 2; k++) along[k][i] = corners[at + i % n][k];
        }
        s = series(BK_CHART_LINE, along[0], along[1], n + 1, "");
        s.color = BLACK, s.width = 1.5;
        check(bk_chart_add(c, &s));
    }
    save(c, "wall.svg");
    bk_chart_free(c);
}

/* ---- the firing */

typedef struct {
    double watts, through; /* watts for a degree: into the middle of the brick, and out of it */
} Kiln;

static void change(double time, const double *y, size_t n, double *by, void *user) {
    /* the joules for a degree: of the chamber with its pots, and of the brick */
    const double chamber = 50000, body = 150000;
    const Kiln *kiln = user;
    (void)time, (void)n;
    double flow = kiln->through * (y[0] - y[1]);
    by[0] = 60 * (kiln->watts - flow) / chamber;
    by[1] = 60 * (flow - kiln->through * (y[1] - ROOM)) / body;
}

/* How far the chamber is above the level at which the controller switches. */
static double above(double time, const double *y, size_t n, void *level) {
    (void)time, (void)n;
    return y[0] - *(const double *)level;
}

/* Ten hours: five with the heating on or held between two temperatures, and five of cooling. Writes the temperature each minute, and gives
 * how often the heating was switched off. */
static int fire(double loss, double *log) {
    double state[2] = {ROOM, ROOM}, minute = 0, off_at = HOT + 20, on_at = HOT - 20;
    int on = 1, switched = 0, n = 0;
    for (double end = FIRED; end <= MINUTES; end += FIRED) { /* the heating is on for the first five hours */
        while (minute < end) {
            Kiln kiln = {on ? 14000 : 0, 2 * loss};
            const BkEvent event = {above, on ? &off_at : &on_at, on ? BK_EVENT_RISING : BK_EVENT_FALLING, 1};
            const BkSolving how = {.events = &event, .n_events = end == FIRED};
            BkSolution *part = NULL;
            BkSolutionInfo info;
            double y[2];
            check(bk_ode_solve(change, &kiln, minute, end, state, 2, &how, &part));
            check(bk_solution_info(part, &info));
            for (; n < info.end; log[n++] = y[0]) check(bk_solution_at(part, n, y));
            minute = info.end;
            check(bk_solution_at(part, minute, state));
            bk_solution_free(part);
            if (info.stopped) {
                switched += on;
                on = !on;
            }
        }
        on = 0;
    }
    return switched;
}

/* What the thermometer says: with noise, and three times nothing, as its plug is loose. */
static void measure(double *log) {
    BkGenerator *rng = NULL;
    BkArray *noise = NULL;
    const size_t n = MINUTES;
    const BkDistribution normal = {BK_DIST_NORMAL, 0, 4};
    double off[MINUTES];
    check(bk_random_new(7, &rng));
    int32_t code = bk_random_array(rng, &n, 1, &normal, &noise);
    bk_random_free(rng);
    check(bk_array_read(keep(code, noise), off, sizeof off));
    for (int i = 0; i < MINUTES; i++) log[i] += off[i];
    log[322] = log[395] = log[481] = 0;
}

/* How often did the controller switch the heating off? Each time is a peak, once the noise is out. */
static void holding(const double *said, int switched) {
    BkFilter *f = NULL;
    BkArray *smooth = NULL, *peaks = NULL;
    double clean[FIRED], t[100];
    int64_t at[FIRED];
    check(bk_filter_new(BK_DESIGN_BUTTERWORTH, 3, 0, BK_BAND_LOW, 0.15, 0, 1, &f));
    int32_t code = bk_filter_apply(f, list(said, FIRED), 1, &smooth);
    bk_filter_free(f);
    check(bk_array_read(keep(code, smooth), clean, sizeof clean));
    code = bk_signal_peaks(smooth, HOT, 15, NAN, 0, &peaks, NULL);
    size_t n = size(keep(code, peaks));
    check(bk_array_read(peaks, at, n * sizeof *at));
    say("it is hot after %.1f hours, and then heats every %.1f minutes: %zu peaks in the log, switched off %d times",
        (double)at[0] / 60, (double)(at[n - 1] - at[0]) / (double)(n - 1), n, switched);
    for (int i = 0; i < 100; i++) t[i] = 200 + i;
    BkChart *c = chart("Holding the temperature", "minutes", "degrees", 720, 400);
    BkChartSeries s = series(BK_CHART_SCATTER, t, said + 200, 100, "thermometer");
    check(bk_chart_add(c, &s));
    s = series(BK_CHART_LINE, t, clean + 200, 100, "filtered");
    check(bk_chart_add(c, &s));
    save(c, "holding.svg");
    bk_chart_free(c);
}

/* Two parts cool down, the chamber quickly and the brick slowly: two curves in one. */
static double model(double t, const double *p, size_t n, double *slope, void *user) {
    (void)n, (void)slope, (void)user;
    return bk_num_exp(-p[1] * t) * p[0] + bk_num_exp(-p[3] * t) * p[2] + ROOM;
}

static double above_60(double t, void *p) { return model(t, p, 4, NULL, NULL) - 60; }

/* The curve of the cooling, whatever the thermometer says now and then. */
static void cooling(const double *said) {
    enum { N = MINUTES - FIRED };
    const double low[4] = {0, 0, 0, 0}, high[4] = {2000, 50, 2000, 50};
    double hours[N], weights[N], line[N], some[2][N / 5], p[4] = {500, 3, 500, 0.3}, half = bk_num_ln(2);
    const BkFitting how = {.low = low, .high = high, .outliers = BK_OUTLIERS_IGNORE};
    BkFit fit;
    BkFound opened;
    int left_out = 0;
    for (int i = 0; i < N; i++) hours[i] = i / 60.0;
    check(bk_fit(model, NULL, 0, hours, said, N, p, 4, &how, &fit));
    check(bk_array_read(fit.weights, weights, sizeof weights));
    bk_fit_free(&fit);
    for (int i = 0; i < N; i++) left_out += weights[i] == 0;
    say("it cools by half in %.0f minutes at first and in %.2f hours later; %d readings are wrong", half / p[1] * 60, half / p[3], left_out);
    check(bk_root(above_60, p, 0, 100, &opened));
    say("it can be opened %.1f hours after the firing, at 60 degrees", opened.x);
    for (int i = 0; i < N; i++) line[i] = model(hours[i], p, 4, NULL, NULL);
    for (int i = 0; i < N / 5; i++) some[0][i] = hours[5 * i], some[1][i] = said[5 * i];
    BkChart *c = chart("Cooling", "hours", "degrees", 720, 400);
    BkChartSeries s = series(BK_CHART_SCATTER, some[0], some[1], N / 5, "thermometer");
    check(bk_chart_add(c, &s));
    s = series(BK_CHART_LINE, hours, line, N, "fit");
    check(bk_chart_add(c, &s));
    save(c, "cooling.svg");
    bk_chart_free(c);
}

/* ---- the cheapest wall */

/* Watts through a square metre of a wall of w[0] centimetres of brick and w[1] of fibre. */
static double flow(const double *w) { return (HOT - ROOM) / (0.005 + w[0] / 25 + w[1] / 12 + 1 / 12.0); }

static double cost(const double *w, size_t n, double *slope, void *user) {
    (void)n, (void)slope, (void)user;
    return 9 * w[0] + 6 * w[1] + 0.3 * flow(w);
}
static double skin(const double *w, size_t n, double *slope, void *user) {
    (void)n, (void)slope, (void)user;
    return ROOM + flow(w) / 12;
}
static double behind(const double *w, size_t n, double *slope, void *user) {
    (void)n, (void)slope, (void)user;
    return HOT - flow(w) * (0.005 + w[0] / 25);
}

/* One of them for walls from 5 to 25 centimetres of both. */
static BkChartSeries walls(uint32_t kind, BkFunctionN of, const char *label) {
    static double tables[3][CELLS][CELLS];
    static int next;
    double(*v)[CELLS] = tables[next++ % 3];
    for (int i = 0; i < CELLS; i++) {
        for (int k = 0; k < CELLS; k++) {
            const double w[2] = {5 + 0.25 * k, 5 + 0.25 * i};
            v[i][k] = of(w, 2, NULL, NULL);
        }
    }
    return cells(kind, v[0], CELLS, CELLS, 4.875, 25.125, 4.875, 25.125, label);
}

/* How many centimetres of brick, and of fibre behind it, for the least money in five years? The fibre stands 850 degrees, and a hand 60. */
static void cheapest(void) {
    const double low[2] = {2, 0}, high[2] = {40, 40}, safe = 60, stands = 850;
    const BkCondition conditions[2] = {{.f = skin, .low = 0, .high = 60}, {.f = behind, .low = 0, .high = 850}};
    const BkLimits limits = {.low = low, .high = high, .conditions = conditions, .n_conditions = 2};
    double w[2] = {10, 10}, money;
    check(bk_minimize_within(cost, NULL, 0, w, 2, &limits, NULL, &money, NULL));
    say("cheapest wall: %.1f cm of brick and %.1f cm of fibre, %.0f a square metre in five years", w[0], w[1], money);
    say("its skin gets to %.0f degrees, and the fibre to %.0f", skin(w, 2, NULL, NULL), behind(w, 2, NULL, NULL));
    BkChart *c = chart("What a wall costs", "centimetres of brick", "centimetres of fibre", 640, 560);
    check(bk_chart_set_label(c, BK_CHART_AXIS_COLOR, S("a square metre in five years")));
    BkChartSeries s = walls(BK_CHART_HEAT_MAP, cost, "");
    check(bk_chart_add(c, &s));
    s = walls(BK_CHART_CONTOURS, skin, "skin at 60");
    s.x = &safe, s.n = 1, s.color = 0xffa028ff;
    check(bk_chart_add(c, &s));
    s = walls(BK_CHART_CONTOURS, behind, "fibre at 850");
    s.x = &stands, s.n = 1, s.color = BLACK;
    check(bk_chart_add(c, &s));
    s = series(BK_CHART_SCATTER, &w[0], &w[1], 1, "cheapest");
    s.color = 0xd62728ff, s.width = 10;
    check(bk_chart_add(c, &s));
    save(c, "cost.svg");
    save(c, "cost.png");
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
    static double t[MOST], log[MINUTES];
    if (argc != 2 || !*argv[1]) {
        fprintf(stderr, "usage: %s OUT_FOLDER\n", argv[0]);
        return 2;
    }
    out_dir = argv[1];
    make_folder(out_dir);
    if (!(summary = fopen(in_out("summary.txt"), "wb"))) fail("cannot write summary.txt");

    Shape shape = wall();
    double area;
    mesh(shape);
    check(bk_geometry_area(shape.corners, shape.counts, &area));
    say("%.0f square centimetres of brick, in %zu triangles between %zu points", area, n_triangles, n_points);
    double lost = heat(t);
    draw_wall(shape, t);
    double watts = lost * TALL * 1.8; /* the floor and the lid lose about as much again, less the corners */
    say("the wall loses %.1f watts for a centimetre of height, the kiln %.1f kilowatts", lost, watts / 1000);

    int switched = fire(watts / (HOT - ROOM), log);
    measure(log);
    check(bk_npy_save(list(log, MINUTES), S(in_out("log.npy"))));
    holding(log, switched);
    cooling(log + FIRED);
    cheapest();

    while (made) bk_array_free(all[--made]);
    if (fclose(summary)) fail("cannot write summary.txt");
    if (bk_array_live_handles() || bk_chart_live_handles() || bk_sparse_live_handles() || bk_geometry_live_handles() || bk_solution_live_handles()) fail("something was not freed");
    printf("wrote %s\n", out_dir);
    return 0;
}
