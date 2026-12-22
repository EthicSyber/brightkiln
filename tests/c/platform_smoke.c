/* The platform services from C (0.36): time zones, and a folder watched. */
#include "brightkiln.h"
#include <stdio.h>
#include <string.h>

#define CHECK(c) do { if (!(c)) { printf("FAILED line %d: %s\n", __LINE__, #c); return 1; } } while (0)

int main(void) {
  const char *tz = "CET-1CEST,M3.5.0,M10.5.0/3";
  BkTimeZone *z = NULL;
  BkLocalTime t;
  uint8_t s[64];
  size_t n = 0;
  CHECK(bk_time_zone_from_posix(tz, strlen(tz), &z) == BK_OK);
  CHECK(bk_time_zone_at(z, 1782907200, &t) == BK_OK);
  CHECK(t.year == 2026 && t.month == 7 && t.day == 1 && t.hour == 14 && t.utc_offset == 7200 && t.dst == 1);
  CHECK(bk_time_zone_abbreviation(z, 1782907200, s, sizeof s, &n) == BK_OK);
  CHECK(n == 4 && memcmp(s, "CEST", 4) == 0);
  CHECK(bk_time_zone_free(z) == BK_OK && bk_time_zone_free(z) == BK_ERR_HANDLE);
  CHECK(bk_time_zone_from_posix("nonsense", 8, &z) == BK_ERR_DECODE && z == NULL);
  CHECK(bk_time_zone_local(&z) == BK_OK && bk_time_zone_name(z, s, sizeof s, &n) == BK_OK);
  CHECK(bk_time_zone_free(z) == BK_OK);
  CHECK(bk_img_format_time(0, 0, BK_UTC_LOCAL, s, sizeof s, &n) == BK_OK && n == 16);
  CHECK(bk_time_zone_live_handles() == 0);
  BkFolderWatch *w = NULL;
  CHECK(bk_folder_watch_new(".", 1, &w) == BK_OK && bk_folder_watch_is_live(w) == 1);
  CHECK(bk_folder_watch_changed(w) >= 0 && bk_folder_watch_wait(w, 1) >= 0);
  CHECK(bk_folder_watch_free(w) == BK_OK && bk_folder_watch_wait(w, 1) == BK_ERR_HANDLE);
  CHECK(bk_folder_watch_new("no/such/folder", 14, &w) == BK_ERR_IO && w == NULL);
  CHECK(bk_folder_watch_live_handles() == 0);
  printf("platform smoke ok\n");
  return 0;
}
