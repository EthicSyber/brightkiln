"""The platform services from Python (0.36 4a): every zone of this machine's time zone database read as Python's own
`zoneinfo` reads it, the local zone, and errors."""
import datetime
import gc
import os
import random
import threading
import time

import pytest

import brightkiln as bk
from brightkiln import browse, editor, platform
from brightkiln.platform import TimeZone

zoneinfo = pytest.importorskip("zoneinfo")
UTC = datetime.timezone.utc


def zone_files():
    for d in zoneinfo.TZPATH:
        if os.path.isdir(d):
            for root, dirs, files in os.walk(d):
                dirs[:] = [x for x in dirs if x not in ("right", "posix")]
                for f in files:
                    p = os.path.join(root, f)
                    with open(p, "rb") as h:
                        if h.read(4) == b"TZif":
                            yield os.path.relpath(p, d).replace(os.sep, "/"), p
            return


def test_every_zone_reads_as_zoneinfo_reads_it():
    rng = random.Random(4)
    n = 0
    for name, path in zone_files():
        with open(path, "rb") as f:
            z = zoneinfo.ZoneInfo.from_file(f, name)
        with open(path, "rb") as f:
            ours = TimeZone.from_tzif(f.read(), name)
        assert ours.name == name
        for _ in range(60):
            t = rng.randrange(-4_000_000_000, 6_000_000_000)
            d = (datetime.datetime(1970, 1, 1, tzinfo=UTC) + datetime.timedelta(seconds=t)).astimezone(z)
            got = ours.at(t)
            assert got[:6] == (d.year, d.month, d.day, d.hour, d.minute, d.second), (name, t)
            assert datetime.timedelta(seconds=got.utc_offset) == d.utcoffset(), (name, t)
            assert got.weekday == d.isoweekday() % 7
            assert ours.abbreviation_at(t) == d.tzname(), (name, t)
        n += 1
    if n == 0:
        pytest.skip("no time zone database here")
    assert n > 300


def test_the_local_zone_is_the_c_librarys():
    here = TimeZone.local()
    for t in (0, 951_782_400, 1_767_268_800, 1_782_907_200, int(time.time())):
        # (Windows' own C library knows only today's rule, so only now is compared there)
        if os.name == "nt" and t < 1_700_000_000:
            continue
        lt = time.localtime(t)
        assert here.at(t)[:6] == tuple(lt[:6])
        assert here.offset_at(t) == lt.tm_gmtoff
    assert browse.format_time(1_782_907_200, None) == time.strftime("%Y-%m-%d %H:%M", time.localtime(1_782_907_200))


def test_zones_and_errors():
    paris = TimeZone.from_posix("CET-1CEST,M3.5.0,M10.5.0/3")
    assert paris.at(1_782_907_200) == platform.LocalTime(2026, 7, 1, 14, 0, 0, 3, 7200, True)
    assert paris.at(1_782_907_199.5).second == 59
    assert TimeZone.utc().name == "UTC" and TimeZone.fixed(-12600).abbreviation_at(0) == "-0330"
    with pytest.raises(platform.InvalidError) as e:
        TimeZone.from_posix("nonsense")
    assert e.value.kind == "decode" and isinstance(e.value, (ValueError, bk.BrightkilnError))
    with pytest.raises(platform.PlatformError) as e:
        TimeZone.named("No/Such_Zone")
    assert e.value.kind == "io"
    with pytest.raises(ValueError):
        TimeZone.from_tzif(b"TZif")
    with pytest.raises(ValueError):
        TimeZone.fixed(10 ** 6)
    with pytest.raises(TypeError):
        TimeZone()
    with pytest.raises(TypeError):
        editor._options(None, 0, "native", utc_offset="local")
    assert editor._options(None, 0, "native")[0].utc_offset == platform.UTC_LOCAL
    del paris
    gc.collect()


def test_handles_are_freed():
    gc.collect()
    before = bk._L.bk_time_zone_live_handles()
    z = [TimeZone.utc() for _ in range(5)]
    assert bk._L.bk_time_zone_live_handles() == before + 5
    del z
    gc.collect()
    assert bk._L.bk_time_zone_live_handles() == before


def test_a_folder_is_watched(tmp_path):
    with platform.FolderWatch(tmp_path) as w:
        assert w.path == str(tmp_path) and w.is_live
        while w.wait(0.3):  # (macOS may tell of the folder's own making)
            pass
        assert not w.changed()
        t = threading.Timer(0.1, lambda: (tmp_path / "x").write_bytes(b"x"))
        t.start()
        start = time.monotonic()
        assert w.wait(20) and time.monotonic() - start < 10
        t.join()
        with pytest.raises(ValueError):
            w.wait(-1)
    with pytest.raises(platform.PlatformError) as e:
        w.changed()
    assert e.value.kind in ("handle", "null")
    w.close()
    with pytest.raises(platform.PlatformError) as e:
        platform.FolderWatch(tmp_path / "none")
    assert e.value.kind == "io"


def test_a_browse_folder_is_told(tmp_path):
    with browse.Folder(tmp_path, watch=60.0, filter="all") as f:
        time.sleep(0.3)
        (tmp_path / "a.txt").write_bytes(b"1")
        start = time.monotonic()
        while not len(f):
            f.poll()
            assert time.monotonic() - start < 20
            time.sleep(0.005)
