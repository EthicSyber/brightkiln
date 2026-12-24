/* image_editor: brightkiln's image editor app from C, in a window or driven by its demo script (0.34).
 *
 *     cc -Iinclude image_editor.c -Ltarget/release -lbrightkiln -o image_editor
 *     LD_LIBRARY_PATH=target/release ./image_editor [--settings FOLDER] [FILE ...]          (a window)
 *     LD_LIBRARY_PATH=target/release ./image_editor --script OUT_FOLDER [--threads N] [--from SCRIPT]
 *
 * (DYLD_LIBRARY_PATH on macOS.) In a window, the app opens the files given and keeps its settings in --settings
 * (none: nothing is kept). With --script it runs image_editor.txt (or the script --from names) with no
 * window, writing the same files as image_editor.rs: six screenshots, landscape.bkimage, landscape.png and
 * the settings folder, in OUT_FOLDER.
 */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "brightkiln.h"

static void fail(const char *what) {
    char msg[512];
    size_t n = bk_last_error_message((uint8_t *)msg, sizeof msg - 1);
    msg[n < sizeof msg - 1 ? n : sizeof msg - 1] = 0;
    fprintf(stderr, "image_editor: %s: %s\n", what, msg);
    exit(1);
}

/* The whole file, NUL-terminated; its length in *len. */
static char *read_file(const char *path, size_t *len) {
    FILE *f = fopen(path, "rb");
    if (!f) {
        fprintf(stderr, "image_editor: cannot read %s\n", path);
        exit(1);
    }
    fseek(f, 0, SEEK_END);
    long n = ftell(f);
    fseek(f, 0, SEEK_SET);
    char *b = malloc((size_t)n + 1);
    if (!b || fread(b, 1, (size_t)n, f) != (size_t)n) {
        fprintf(stderr, "image_editor: cannot read %s\n", path);
        exit(1);
    }
    fclose(f);
    b[n] = 0;
    *len = (size_t)n;
    return b;
}

int main(int argc, char **argv) {
    /* The script lies beside this file: where the compiler read it from, so run a relative build from the same folder. */
    char beside[1024];
    const char *slash = strrchr(__FILE__, '/');
    int folder = slash ? (int)(slash + 1 - __FILE__) : 0;
    snprintf(beside, sizeof beside, "%.*simage_editor.txt", folder, __FILE__);
    const char *out = NULL, *settings = NULL, *from = beside;
    unsigned threads = 0;
    const char *files[64];
    size_t lens[64], nfiles = 0;
    for (int i = 1; i < argc; i++) {
        if (strcmp(argv[i], "--script") == 0 && i + 1 < argc) {
            out = argv[++i];
        } else if (strcmp(argv[i], "--settings") == 0 && i + 1 < argc) {
            settings = argv[++i];
        } else if (strcmp(argv[i], "--threads") == 0 && i + 1 < argc) {
            threads = (unsigned)strtoul(argv[++i], NULL, 10);
        } else if (strcmp(argv[i], "--from") == 0 && i + 1 < argc) {
            from = argv[++i];
        } else if (argv[i][0] != '-' && nfiles < 64) {
            files[nfiles] = argv[i];
            lens[nfiles] = strlen(argv[i]);
            nfiles++;
        } else {
            fprintf(stderr, "usage: image_editor [--settings FOLDER] [FILE ...]\n"
                            "       image_editor --script OUT_FOLDER [--threads N] [--from SCRIPT]\n");
            return 2;
        }
    }
    BkEditorOptions o;
    if (bk_editor_options_defaults(&o) != BK_OK) fail("the options");
    o.threads = threads;
    if (settings) {
        o.settings = settings;
        o.settings_len = strlen(settings);
    }
    if (!out) {
        int rc = bk_editor_run(&o, nfiles ? files : NULL, nfiles ? lens : NULL, nfiles);
        if (rc != BK_OK) fail("the window");
        return 0;
    }
    /* the script: the same shortcuts on every machine, files opened relative to the script's folder */
    size_t len = 0;
    char *script = read_file(from, &len);
    o.platform = BK_EDITOR_PLATFORM_OTHER;
    o.out = out;
    o.out_len = strlen(out);
    BkEditorReport r;
    if (bk_editor_run_script(script, len, &o, &r) != BK_OK) fail("the script");
    printf("image_editor: %zu lines, %zu screenshots, quit %s\n", r.lines, r.screenshots, r.quit ? "true" : "false");
    free(script);
    return 0;
}
