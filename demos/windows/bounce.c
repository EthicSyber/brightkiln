/* Bouncing ball on the software window.
 *
 *     cc -O2 -ffp-contract=off -Iinclude demos/windows/bounce.c -Ltarget/release -lbrightkiln -lm -o bounce
 *     ./bounce           # callback loop: keeps drawing while you hold or drag the window (macOS)
 *     ./bounce --poll    # the polling loop, for comparison: freezes on macOS while you hold the window
 *
 * Arrow keys nudge the ball, a click teleports it, Esc quits. See demo_common.h for --frames, --log-stalls and
 * --out FOLDER (no window: pictures and a log). */
#include "../common/ball.h"

int main(int argc, char **argv) {
  Options o = read_options(argc, argv);
  o.gpu = 0;
  if (o.out) {
    Golden golden = golden_new(o.out);
    Target surface = new_offscreen(NULL, BALL_WIDTH, BALL_HEIGHT);
    ball_play(&golden, &surface);
    free_target(&surface);
    golden_close(&golden);
    return 0;
  }
  ball_window(&o, "brightkiln bounce");
  return 0;
}
