#!/usr/bin/env python3
"""Writes tests/assets/time_zones: a few zone files of the time zone database (public domain) and `expected.txt`, what
Python's own reader (`zoneinfo`) says of them, for tests/platform_time_zone.rs.

    python3 scripts/make_time_zone_fixtures.py /usr/share/zoneinfo

Each expected line: the zone, seconds from 1970, the offset from UTC in seconds, 1 in summer time, the abbreviation.
"""
import datetime
import os
import random
import sys
import zoneinfo

ZONES = [  # name, why
    "Europe/Paris",         # CET-1CEST, many changes in the table
    "America/New_York",     # EST5EDT
    "Australia/Lord_Howe",  # half an hour of summer time, southern
    "America/Nuuk",         # a change on a Saturday evening, times below 0 in the footer
    "Asia/Kolkata",         # no summer time, half hours
    "Asia/Gaza",            # a footer with hours past 24
    "Africa/Casablanca",    # changes tabled to 2087, winter time as the exception
    "Europe/Dublin",        # tables made either way round (negative summer time)
    "Pacific/Apia",         # crossed the date line
]


def main(folder):
    out = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "tests", "assets", "time_zones")
    os.makedirs(out, exist_ok=True)
    rng = random.Random(36)
    lines = []
    utc = datetime.timezone.utc
    for name in ZONES:
        with open(os.path.join(folder, name), "rb") as f:
            data = f.read()
        with open(os.path.join(out, name.replace("/", "-")), "wb") as f:
            f.write(data)
        with open(os.path.join(folder, name), "rb") as f:
            z = zoneinfo.ZoneInfo.from_file(f, name)
        times = [rng.randrange(-5_000_000_000, 7_000_000_000) for _ in range(150)]
        # both sides of each change of some years, found by halving
        for year in (1916, 1945, 1976, 1999, 2011, 2024, 2026, 2037, 2038, 2087, 2100):
            a = int(datetime.datetime(year, 1, 1, tzinfo=utc).timestamp())
            off = lambda t: (datetime.datetime.fromtimestamp(t, utc).astimezone(z).utcoffset(),
                             datetime.datetime.fromtimestamp(t, utc).astimezone(z).tzname())
            for t in range(a, a + 366 * 86400, 10 * 86400):
                lo, hi = t, t + 10 * 86400
                if off(lo) != off(hi):
                    while hi - lo > 1:
                        mid = (lo + hi) // 2
                        lo, hi = (mid, hi) if off(mid) == off(lo) else (lo, mid)
                    times += [lo, hi]
        for t in sorted(times):
            d = (datetime.datetime(1970, 1, 1, tzinfo=utc) + datetime.timedelta(seconds=t)).astimezone(z)
            o = d.utcoffset()
            lines.append(f"{name} {t} {o.days * 86400 + o.seconds} {int(bool(d.dst()))} {d.tzname()}")
    with open(os.path.join(out, "expected.txt"), "w") as f:
        f.write("\n".join(lines) + "\n")


main(sys.argv[1] if len(sys.argv) > 1 else "/usr/share/zoneinfo")
