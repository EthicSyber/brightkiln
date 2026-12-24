/* Included before the C examples of the docs that open windows (python/tests/test_docs.py, "```c window"), as
 * docs_runner.py is for the Python ones: loops that would run until the window is closed end by themselves. A polling
 * loop sees BK_EV_QUIT each time a few polls found no events (so with several windows, each is asked to close in its
 * turn); a run loop stops after a few frames.
 * The editor app runs a short script with no window instead of opening one (it has no loop of the program's to end).
 * The default sound output is a silent one ("```c sound"), so no sound card is needed. Everything else is the real
 * library. */
#ifndef BK_DOC_BUDGET_H
#define BK_DOC_BUDGET_H
#include <string.h>
#include "brightkiln.h"

#define BK_DOC_FRAMES 6

/* One count and one frame callback for all windows: an example runs one loop at a time. */
#if defined(BK_WINDOW)
static int bk_doc_idle_polls;

static inline int32_t bk_doc_quit(BkInputEvent *out) {
  if (++bk_doc_idle_polls % BK_DOC_FRAMES || !out) return 0;
  memset(out, 0, sizeof *out);
  out->kind = BK_EV_QUIT;
  return 1;
}
#endif

#if defined(BK_AUDIO)
#define bk_audio_output_start_default(out) bk_audio_output_start_silent(48000, 2, out)
#endif

#if defined(BK_WINDOW)
static struct { BkDisplayFrameCallback frame; void *user; int frames; } bk_doc_display;
static inline int32_t bk_doc_display_frame(void *user, BkDisplay *d) {
  (void)user;
  return bk_doc_display.frame(bk_doc_display.user, d) && ++bk_doc_display.frames < BK_DOC_FRAMES;
}
typedef struct { BkEventCallback event; void *user; } BkDocEvents;
static inline int32_t bk_doc_event(void *user, const BkInputEvent *e) {
  BkDocEvents *on = user;
  return on->event(on->user, e);
}
static inline int32_t bk_doc_display_run(BkDisplay *d, BkEventCallback e, BkDisplayFrameCallback f, void *user,
                                         uint32_t fps) {
  BkDocEvents on = {e, user};
  bk_doc_display.frame = f, bk_doc_display.user = user, bk_doc_display.frames = 0;
  return bk_display_run(d, e ? bk_doc_event : NULL, bk_doc_display_frame, &on, fps);
}
static inline int32_t bk_doc_display_poll(BkDisplay *d, BkInputEvent *out) {
  int32_t got = bk_display_poll(d, out);
  return got ? got : bk_doc_quit(out);
}
#define bk_display_run bk_doc_display_run
#define bk_display_poll bk_doc_display_poll
#endif

#if defined(BK_WINDOW)
static inline int32_t bk_doc_editor_run(const BkEditorOptions *opts, const char *const *paths, const size_t *lens,
                                        size_t n) {
  const char *script = "brightkiln editor script 1\ncommand file.new\nanswer 1\nwait\n";
  BkEditorOptions o = *opts;
  BkEditorReport report;
  (void)paths, (void)lens, (void)n;
  o.out = "editor", o.out_len = 6;
  return bk_editor_run_script(script, strlen(script), &o, &report);
}
#define bk_editor_run bk_doc_editor_run
#endif

#if defined(BK_WINDOW) && defined(BK_GPU)
static struct { BkGpuFrameCallback frame; void *user; int frames; } bk_doc_gpu;
static inline int32_t bk_doc_gpu_frame(void *user, BkGpuWindow *d) {
  (void)user;
  return bk_doc_gpu.frame(bk_doc_gpu.user, d) && ++bk_doc_gpu.frames < BK_DOC_FRAMES;
}
static inline int32_t bk_doc_gpu_run(BkGpuWindow *d, BkEventCallback e, BkGpuFrameCallback f, void *user,
                                     uint32_t fps) {
  BkDocEvents on = {e, user};
  bk_doc_gpu.frame = f, bk_doc_gpu.user = user, bk_doc_gpu.frames = 0;
  return bk_gpu_window_run(d, e ? bk_doc_event : NULL, bk_doc_gpu_frame, &on, fps);
}
static inline int32_t bk_doc_gpu_poll(BkGpuWindow *d, BkInputEvent *out) {
  int32_t got = bk_gpu_window_poll(d, out);
  return got ? got : bk_doc_quit(out);
}
#define bk_gpu_window_run bk_doc_gpu_run
#define bk_gpu_window_poll bk_doc_gpu_poll
#endif
#endif
