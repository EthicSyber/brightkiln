/* Bouncing ball on the GPU window.
 *
 *     cargo build --release --features gpu
 *     cc -O2 -ffp-contract=off -DBK_GPU -Iinclude demos/windows/bounce_gpu.c -Ltarget/release -lbrightkiln -lm \
 *        -o bounce_gpu
 *     ./bounce_gpu           # callback loop: keeps drawing while you hold or drag the window (macOS)
 *     ./bounce_gpu --poll    # the polling loop, for comparison: freezes on macOS while you hold the window
 *
 * Arrow keys nudge the ball, a click teleports it, Esc quits. See demo_common.h for --frames, --log-stalls and
 * --out FOLDER (no window: pictures and a log). */
#ifndef BK_GPU
#define BK_GPU 1
#endif
#include "../common/ball.h"

int main(int argc, char **argv) {
  Options o = read_options(argc, argv);
  o.gpu = 1;
  if (o.out) {
    Golden golden = golden_new(o.out);
    BkGpuContext *context = NULL; /* no window: a canvas read back into a surface */
    check(bk_gpu_context_new(&context), "no GPU");
    Target canvas = new_offscreen(context, BALL_WIDTH, BALL_HEIGHT);
    ball_play(&golden, &canvas);
    free_target(&canvas);
    bk_gpu_context_free(context);
    golden_close(&golden);
    return 0;
  }
  ball_window(&o, "brightkiln GPU bounce");
  return 0;
}
