/* The image browser from C (0.34): a folder of made pictures listed and sorted, file details, thumbnails on a
 * worker thread with a disk cache in a temporary folder (the second pass found on disk), a save dialog on a BkUi
 * answered by a typed name and Enter, and misuse.
 * Build: cc -Wall -Wextra -Werror -Iinclude tests/c/imaging_browse_smoke.c -Ltarget/release -lbrightkiln -lm */
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include "brightkiln.h"

#define CHECK(cond, code)                                                        \
  do {                                                                           \
    if (!(cond)) {                                                               \
      char msg[256];                                                             \
      size_t n = bk_last_error_message((uint8_t *)msg, sizeof msg - 1);          \
      msg[n < sizeof msg - 1 ? n : sizeof msg - 1] = 0;                          \
      fprintf(stderr, "check %d failed at line %d (%s)\n", code, __LINE__, msg); \
      return code;                                                               \
    }                                                                            \
  } while (0)

#define S(t) (t), strlen(t)

static char dir[64];

static void at(char *out, size_t cap, const char *name) { snprintf(out, cap, "%s/%s", dir, name); }

/* A w x h PNG of one colour, written through the library. */
static int picture(const char *name, uint32_t w, uint32_t h) {
  uint8_t *px = malloc((size_t)w * h * 4);
  for (size_t i = 0; i < (size_t)w * h * 4; i++) px[i] = (uint8_t)(i % 4 == 3 ? 255 : 40 * (i % 4));
  BkImgPixelFormat f = {BK_IMG_MODE_RGBA, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
  BkImgRaster *r = NULL;
  int rc = bk_img_raster_from_bytes(w, h, &f, px, (size_t)w * h * 4, 0, &r);
  free(px);
  if (rc != BK_OK) return rc;
  char path[600];
  at(path, sizeof path, name);
  rc = bk_img_save(S(path), r, NULL, NULL, 0, NULL);
  bk_img_raster_free(r);
  return rc;
}

static void sleep_ms(long ms) {
  struct timespec t = {0, ms * 1000000L};
  nanosleep(&t, NULL);
}

static int name_of(BkImgFolder *f, size_t i, char *out, size_t cap) {
  BkImgEntry e;
  size_t n = 0;
  if (bk_img_folder_entry(f, i, &e) != BK_OK) return -1;
  if (bk_img_folder_name(f, e.key, (uint8_t *)out, cap - 1, &n) != BK_OK) return -1;
  out[n < cap - 1 ? n : cap - 1] = 0;
  return 0;
}

int main(void) {
  snprintf(dir, sizeof dir, "/tmp/bk_browse_smoke_%ld", (long)time(NULL));
  char cmd[256];
  snprintf(cmd, sizeof cmd, "rm -rf %s && mkdir -p %s/sub", dir, dir);
  CHECK(system(cmd) == 0, 1);
  CHECK(picture("b.png", 40, 30) == BK_OK, 2);
  CHECK(picture("a.png", 20, 50) == BK_OK, 3);
  CHECK(picture("c.png", 64, 64) == BK_OK, 4);

  /* Listed by size, largest first, the folder first. */
  BkImgFolder *f = NULL;
  const char *o = "{\"filter\": \"images\", \"sort\": \"size\", \"descending\": true}";
  CHECK(bk_img_folder_open(S(dir), S(o), 0, &f) == BK_OK, 10);
  size_t count = 0;
  CHECK(bk_img_folder_count(f, &count) == BK_OK && count == 4, 11);
  char name[64];
  CHECK(name_of(f, 0, name, sizeof name) == 0 && strcmp(name, "sub") == 0, 12);
  CHECK(name_of(f, 1, name, sizeof name) == 0 && strcmp(name, "c.png") == 0, 13);
  CHECK(bk_img_folder_sort(f, 0, 0, 1) == BK_OK, 14);
  CHECK(name_of(f, 1, name, sizeof name) == 0 && strcmp(name, "a.png") == 0, 15);
  CHECK(bk_img_folder_sort(f, 9, 0, 1) == BK_ERR_INVALID, 16);

  /* Details now. */
  char path[600];
  at(path, sizeof path, "a.png");
  BkImgFileInfo info;
  CHECK(bk_img_file_info(S(path), &info) == BK_OK, 20);
  CHECK(info.kind == BK_IMG_FILE_IMAGE && info.width == 20 && info.height == 50, 21);

  /* Thumbnails on a worker through a disk cache, twice: decoded, then found on disk. */
  char opts[700];
  snprintf(opts, sizeof opts, "{\"threads\": 1, \"disk\": \"%s/cache\", \"disk_min_file\": 0}", dir);
  for (int pass = 0; pass < 2; pass++) {
    BkImgThumbnailer *t = NULL;
    CHECK(bk_img_thumbnailer_new(S(opts), &t) == BK_OK, 30);
    for (size_t i = 1; i < 4; i++) {
      BkImgEntry e;
      size_t n = 0;
      CHECK(bk_img_folder_entry(f, i, &e) == BK_OK, 31);
      CHECK(bk_img_folder_path_of(f, e.key, (uint8_t *)path, sizeof path, &n) == BK_OK, 32);
      CHECK(bk_img_thumbnailer_request(t, e.key, path, n, 64, BK_IMG_PRIORITY_VISIBLE, 0) == BK_OK, 33);
    }
    int got = 0;
    for (int tries = 0; got < 3 && tries < 4000; tries++) {
      uint64_t key = 0;
      BkImgRaster *r = NULL;
      BkImgThumbInfo ti;
      int32_t status = 0;
      if (bk_img_thumbnailer_poll(t, &key, &r, &ti, &status) == 1) {
        CHECK(status == BK_OK, 34);
        CHECK(ti.source == (pass == 0 ? BK_IMG_THUMB_DECODED : BK_IMG_THUMB_DISK), 35);
        bk_img_raster_free(r);
        got++;
      } else {
        bk_img_thumbnailer_wait(t, 5);
      }
    }
    CHECK(got == 3, 36);
    CHECK(bk_img_thumbnailer_free(t) == BK_OK, 37);
  }
  CHECK(bk_img_folder_free(f) == BK_OK, 38);
  CHECK(bk_img_folder_count(f, &count) == BK_ERR_INVALID || bk_img_folder_count(f, &count) < 0, 39);

  /* A save dialog: a typed name and Enter give the path and the format. */
  BkUi *ui = NULL;
  CHECK(bk_ui_new(1000, 680, &ui) == BK_OK, 50);
  char dopts[800];
  snprintf(dopts, sizeof dopts,
           "{\"mode\": \"save\", \"name\": \"Untitled\", \"browser\": {\"folder\": \"%s\", \"watch_ms\": 0, "
           "\"system_places\": []}}",
           dir);
  BkImgFileDialog *d = NULL;
  CHECK(bk_img_file_dialog_new(ui, S(dopts), NULL, NULL, &d) == BK_OK, 51);
  CHECK(bk_img_file_dialog_open(d, ui) == BK_OK, 52);
  BkImgFileDialogParts parts;
  CHECK(bk_img_file_dialog_parts(d, &parts) == BK_OK && parts.name != 0, 53);
  CHECK(bk_ui_set_text(ui, parts.name, S("drawing.png")) == BK_OK, 54);
  bk_ui_key(ui, BK_K_RETURN, 1, 0);
  bk_ui_key(ui, BK_K_RETURN, 0, 0);
  int done = 0;
  for (int frame = 0; frame < 200 && !done; frame++) {
    bk_ui_layout(ui);
    BkUiEvent e;
    while (bk_ui_poll(ui, &e) == 1)
      if (bk_img_file_dialog_handle(d, ui, &e) == 1) done = 1;
    bk_img_file_dialog_update(d, ui);
    if (!done) sleep_ms(2);
  }
  CHECK(done, 55);
  size_t n = 0;
  CHECK(bk_img_file_dialog_result(d, &n) == BK_IMG_DIALOG_SAVED && n == 1, 56);
  size_t len = 0;
  CHECK(bk_img_file_dialog_result_path(d, 0, (uint8_t *)path, sizeof path - 1, &len) == BK_OK, 57);
  path[len] = 0;
  char want[600];
  at(want, sizeof want, "drawing.png");
  CHECK(strcmp(path, want) == 0, 58);
  char fmt[128];
  CHECK(bk_img_file_dialog_result_format(d, (uint8_t *)fmt, sizeof fmt - 1, &len) == BK_OK, 59);
  fmt[len] = 0;
  CHECK(strcmp(fmt, "{\"image\": {\"format\": {\"png\": {}}}}") == 0, 60);
  /* a document saved as the dialog says, then by a name's extension alone */
  BkImgDoc *doc = NULL;
  BkImgLoaded back;
  CHECK(bk_img_doc_new(8, 6, BK_IMG_DEPTH_U8, &doc) == BK_OK, 71);
  CHECK(bk_img_doc_save_as(doc, S(path), fmt, len, NULL) == BK_OK, 72);
  CHECK(bk_img_doc_open(S(path), NULL, 0, NULL, &back) == BK_OK && back.kind == BK_IMG_DOC_IMAGE, 73);
  CHECK(back.image_format == BK_IMG_FORMAT_PNG && bk_img_doc_free(back.doc) == BK_OK, 74);
  at(want, sizeof want, "drawing.ora");
  CHECK(bk_img_doc_save_as(doc, S(want), NULL, 0, NULL) == BK_OK, 75);
  CHECK(bk_img_doc_open(S(want), NULL, 0, NULL, &back) == BK_OK && back.kind == BK_IMG_DOC_OPENRASTER, 76);
  CHECK(bk_img_doc_free(back.doc) == BK_OK, 77);
  at(want, sizeof want, "drawing");
  CHECK(bk_img_doc_save_as(doc, S(want), NULL, 0, NULL) == BK_ERR_INVALID, 78);
  CHECK(bk_img_doc_free(doc) == BK_OK, 79);
  /* Misuse: another BkUi, a freed dialog. */
  BkUi *other = NULL;
  CHECK(bk_ui_new(10, 10, &other) == BK_OK, 61);
  CHECK(bk_img_file_dialog_open(d, other) == BK_ERR_INVALID, 62);
  CHECK(bk_img_file_dialog_free(d) == BK_OK, 63);
  CHECK(bk_img_file_dialog_open(d, ui) < 0, 64);
  bk_ui_free(other);
  bk_ui_free(ui);

  snprintf(cmd, sizeof cmd, "rm -rf %s", dir);
  CHECK(system(cmd) == 0, 70);
  printf("imaging browse C smoke test passed\n");
  return 0;
}
