# Compression and zip archives

brightkiln compresses with its own DEFLATE, in the raw, zlib and gzip wrappers, and reads and writes **zip
archives** on it: stored and deflated entries, ZIP64 for the large ones, UTF-8 names. It is all written in-house,
reachable from Rust (`brightkiln::compress`, `brightkiln::compress::zip`), C (`bk_deflate`, `bk_zip_*`,
[C API](c-api.md#compression-and-zip-archives)) and Python (`brightkiln.compress`,
[reference](reference.md#compress)), with the same bytes in all three. The image editor's OpenRaster files are zip
archives written this way.

Reading is safe to point at archives from anywhere: it never panics, checks every entry's CRC-32, keeps to its
limits, and refuses archives whose entries share bytes (the trick behind "zip bombs").

The editor_lab demo ([Rust](../demos/editor/editor_lab.rs), [C](../demos/editor/editor_lab.c),
[Python](../demos/editor/editor_lab.py)) packs the files it writes into one archive and reads it back.

## The shape of it

| Idea | Rust | C | Python |
|---|---|---|---|
| compress, decompress | `deflate`, `inflate` (`Format`) | `bk_deflate`, `bk_inflate` (`BK_COMPRESS_*`) | `deflate`, `inflate` |
| checksums | `crc32_update`, `adler32_update` | `bk_crc32`, `bk_adler32` | `crc32`, `adler32` |
| an archive to read | `zip::ZipReader` (`from_bytes`, `open`, `new` over any `Read + Seek`) | `BkZipReader *` | `ZipReader` (bytes or a path) |
| its entries | `Entry` | `BkZipEntry` | `ZipEntry` |
| an entry's data | `read`, `reader` (a piece at a time), `raw_data` | `bk_zip_reader_read`, `_raw` | `read`, `raw` |
| writing | `zip::ZipWriter` (`add`, `add_dir`, `add_raw`, `add_from`, `finish`) | `BkZipWriter *` | `ZipWriter` |
| how an entry is written | `EntryOptions` | options as JSON text | keyword arguments |
| limits | `ZipLimits` | options as JSON text | keyword arguments |
| a name made safe for disk | `zip::safe_path` | `bk_zip_safe_path` | `safe_path` |
| errors | `CompressError` (`ErrorKind`, `offset`) | codes, `bk_compress_error` (`BK_COMPRESS_E_*`) | `CompressError` (`kind`, `offset`) |

## Whole buffers

`deflate` takes a level from 0 (stored, no compression) to 9 (smallest); 6 is the usual. The bytes depend only on
the data and the options: the same on every machine and from every language. `inflate` reads any of the three
wrappers (`Auto` tells zlib and gzip apart; raw data must be named), stopping at a size limit (1 GiB by default).

```rust
use brightkiln::compress::{crc32_update, deflate, inflate, Format};

let text = "a line of text, a line of text, a line of text".repeat(20);
let z = deflate(text.as_bytes(), Format::Gzip, 9).unwrap();
assert!(z.len() < 100);
assert_eq!(inflate(&z, Format::Auto).unwrap(), text.as_bytes());
assert_eq!(crc32_update(0, b"123456789"), 0xCBF4_3926);
```

```python
from brightkiln import compress
import zlib

text = b"a line of text, a line of text, a line of text" * 20
z = compress.deflate(text, "gzip", 9)
assert len(z) < 100 and compress.inflate(z) == text
assert zlib.decompress(z, 31) == text                 # any gzip reader reads it
assert compress.crc32(b"123456789") == 0xCBF43926
try:
    compress.inflate(z, max_output=100)
except compress.CompressError as e:
    print(e.kind)                                    # limit
```

```c
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
    const char *text = "a line of text, a line of text, a line of text";
    uint8_t *z = NULL, *back = NULL;
    size_t zn = 0, bn = 0;
    if (bk_deflate((const uint8_t *)text, strlen(text), BK_COMPRESS_ZLIB, 6, &z, &zn) != BK_OK) return 1;
    if (bk_inflate(z, zn, BK_COMPRESS_AUTO, 0, &back, &bn) != BK_OK) return 1;
    int ok = bn == strlen(text) && memcmp(back, text, bn) == 0 && bk_crc32(0, (const uint8_t *)"123456789", 9) == 0xCBF43926u;
    bk_buffer_free(z, zn);
    bk_buffer_free(back, bn);
    return ok ? 0 : 1;
}
```

Rust also streams: an `Inflater` or `Deflater` takes and gives pieces of any size, and `InflateReader` /
`DeflateWriter` wrap them as `Read` and `Write` (see the `compress` module's documentation).

## Writing an archive

Entries go in one after another: each is compressed in memory, then written with its CRC-32 and sizes in its local
header (no data descriptors), so the first entry's data sits at a fixed place, as formats built on zip (OpenRaster,
EPUB) ask of their `mimetype`. Names are unique and stored as UTF-8 (the UTF-8 flag set when one is not ASCII);
directories end with `/`. An entry's options: the method (`Deflated` by default, or `Stored`), the level, ZIP64
(`Auto` or `Always`), the DOS time (1980-01-01 by default, so the bytes depend only on what goes in), an extended
timestamp (`modified`, seconds since 1970), the external attributes (Unix mode 0644 for files, 0755 for
directories by default) and a comment; Rust also takes raw extra fields.

```rust
use brightkiln::compress::zip::{DosTime, EntryOptions, ZipLimits, ZipReader, ZipWriter};

let mut w = ZipWriter::new(Vec::new());
w.add("mimetype", b"image/openraster", &EntryOptions::stored()).unwrap();
let o = EntryOptions { level: 9, time: DosTime::new(2026, 11, 26, 9, 30, 0).unwrap(), ..EntryOptions::default() };
w.add("notes/día.txt", "hola, hola, hola".as_bytes(), &o).unwrap();
w.add_dir("Thumbnails", &EntryOptions::default()).unwrap();
w.set_comment(b"made by brightkiln").unwrap();
let file = w.finish().unwrap();

let mut r = ZipReader::from_bytes(&file, &ZipLimits::default()).unwrap();
for e in r.entries() {
    println!("{} {} bytes, {:?}, {:?}", e.name, e.size, e.method, e.time.parts());
}
assert_eq!(r.read_name("notes/día.txt").unwrap(), b"hola, hola, hola");
assert!(r.entries()[2].is_dir());
```

```python
from brightkiln import compress
import io, zipfile

w = compress.ZipWriter()
w.add("mimetype", b"image/openraster", method="stored")
w.add("notes/día.txt", "hola, hola, hola".encode(), level=9, time=(2026, 11, 26, 9, 30, 0))
w.add_dir("Thumbnails")
w.set_comment(b"made by brightkiln")
archive = w.finish()                                  # or w.save("notes.zip")

r = compress.ZipReader(archive)                      # bytes, or a path
for e in r.entries:
    print(e.name, e.size, e.method, e.time)
assert r.read("notes/día.txt") == "hola, hola, hola".encode()
assert zipfile.ZipFile(io.BytesIO(archive)).testzip() is None
```

```c
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
    BkZipWriter *w = NULL;
    if (bk_zip_writer_new(&w) != BK_OK) return 1;
    const char *stored = "{\"method\": \"stored\"}";
    const char *notes = "{\"level\": 9, \"time\": [2026, 11, 26, 9, 30, 0]}";
    if (bk_zip_writer_add(w, "mimetype", 8, (const uint8_t *)"image/openraster", 16, stored, strlen(stored)) != BK_OK) return 1;
    if (bk_zip_writer_add(w, "notes/hola.txt", 14, (const uint8_t *)"hola, hola, hola", 16, notes, strlen(notes)) != BK_OK) return 1;
    if (bk_zip_writer_add_dir(w, "Thumbnails", 10, NULL, 0) != BK_OK) return 1;
    uint8_t *zip = NULL;
    size_t zip_len = 0;
    if (bk_zip_writer_finish(w, &zip, &zip_len) != BK_OK) return 1;
    bk_zip_writer_free(w);

    BkZipReader *r = NULL;
    if (bk_zip_reader_from_bytes(zip, zip_len, NULL, 0, &r) != BK_OK) return 1;
    BkZipArchive a;
    bk_zip_reader_info(r, &a);
    for (size_t i = 0; i < a.count; i++) {
        BkZipEntry e;
        bk_zip_reader_entry(r, i, &e);
        printf("%s %llu bytes, method %u\n", e.name, (unsigned long long)e.size, e.method);
    }
    size_t at = 0;
    uint8_t *data = NULL;
    size_t len = 0;
    int ok = bk_zip_reader_find(r, "notes/hola.txt", 14, &at) == 1 && bk_zip_reader_read(r, at, &data, &len) == BK_OK
             && len == 16 && memcmp(data, "hola, hola, hola", 16) == 0;
    bk_buffer_free(data, len);
    bk_zip_reader_free(r);
    bk_buffer_free(zip, zip_len);
    return ok ? 0 : 1;
}
```

Rust's `ZipWriter::add_from` streams an entry from any `Read` instead (the writer seeks back to fill its header
in, so it writes to a `Write + Seek`, such as a file); its bytes are those `add` gives.

## Reading an archive

A reader takes the archive from memory or a file (Rust: any `Read + Seek`). Opening reads the end records, the
central directory and every local header; data is read only when asked for, each entry checked against its size
and CRC-32 (and its data descriptor's, when it has one). Rust's `reader` gives an entry a piece at a time.

**Names.** With the UTF-8 flag a name is UTF-8; without it, an Info-ZIP Unicode path field whose CRC matches the
stored bytes gives the name, else the bytes are code page 437, as the zip specification says and Python's
`zipfile` reads them. The bytes as stored are kept too (`raw_name`). Names are not checked when reading: an
archive can hold `../../etc/passwd`, so before writing an entry to disk, make its name a relative path with
`safe_path`, which refuses `..`, absolute paths, drive letters, backslashes and control characters.

**What is kept.** Every entry keeps all its archive holds: the method number, flags, version fields, attributes,
the DOS time and extended timestamp, its raw local and central extra fields, and its comment. Entries of methods
other than stored and deflated (bzip2, LZMA, Zstandard, ...) and encrypted entries are listed; reading their data
fails as unsupported ("unsupported method 12", "entry 3 is encrypted"), and `add_raw` copies them into another
archive as they are, compressed bytes and all, which also renames or regroups entries without recompressing.

```python
from brightkiln import compress
import io, zipfile

buf = io.BytesIO()
with zipfile.ZipFile(buf, "w") as z:
    z.writestr("old.txt", b"bzip2 data " * 20, compress_type=zipfile.ZIP_BZIP2)
r = compress.ZipReader(buf.getvalue())
print(r.entries[0].method)                           # 12
try:
    r.read("old.txt")
except compress.CompressError as e:
    print(e.kind)                                    # unsupported
w = compress.ZipWriter()
w.add_raw(r, "old.txt", name="archive/old.txt")      # copied as stored
assert zipfile.ZipFile(io.BytesIO(w.finish())).read("archive/old.txt") == b"bzip2 data " * 20
assert compress.safe_path("archive/./old.txt") == "archive/old.txt"
```

```rust
use brightkiln::compress::zip::{safe_path, EntryOptions, ZipLimits, ZipReader, ZipWriter};

let mut w = ZipWriter::new(Vec::new());
w.add("old.txt", &b"some old text ".repeat(20), &EntryOptions::default()).unwrap();
let old = w.finish().unwrap();

let mut r = ZipReader::from_bytes(&old, &ZipLimits::default()).unwrap();
let entry = r.entries()[0].clone();
let raw = r.raw_data(0).unwrap(); // the compressed bytes, as stored
let mut w = ZipWriter::new(Vec::new());
w.add_raw(&entry, &raw, Some("archive/old.txt")).unwrap(); // copied without recompressing
let copy = w.finish().unwrap();
let mut r = ZipReader::from_bytes(&copy, &ZipLimits::default()).unwrap();
assert_eq!(r.read_name("archive/old.txt").unwrap(), b"some old text ".repeat(20));

assert_eq!(safe_path("archive/./old.txt").unwrap(), "archive/old.txt"); // before writing it to disk
assert!(safe_path("../../etc/passwd").is_err());
```

```c
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
    BkZipWriter *w = NULL;
    BkZipReader *r = NULL;
    uint8_t *zip = NULL, *copy = NULL, *data = NULL;
    size_t zip_len = 0, copy_len = 0, len = 0, at = 0;
    if (bk_zip_writer_new(&w) || bk_zip_writer_add(w, "old.txt", 7, (const uint8_t *)"some old text", 13, NULL, 0)) return 1;
    if (bk_zip_writer_finish(w, &zip, &zip_len) || bk_zip_writer_free(w)) return 2;

    if (bk_zip_reader_from_bytes(zip, zip_len, NULL, 0, &r) || bk_zip_writer_new(&w)) return 3;
    if (bk_zip_writer_add_raw(w, r, 0, "archive/old.txt", 15)) return 4;      /* copied without recompressing */
    if (bk_zip_writer_finish(w, &copy, &copy_len) || bk_zip_writer_free(w) || bk_zip_reader_free(r)) return 5;

    if (bk_zip_reader_from_bytes(copy, copy_len, NULL, 0, &r)) return 6;
    if (bk_zip_reader_find(r, "archive/old.txt", 15, &at) != 1 || bk_zip_reader_read(r, at, &data, &len)) return 7;
    int ok = len == 13 && memcmp(data, "some old text", 13) == 0;

    uint8_t path[64];
    size_t path_len = 0;
    ok = ok && bk_zip_safe_path("archive/./old.txt", 17, path, sizeof path, &path_len) == BK_OK && path_len == 15;
    ok = ok && bk_zip_safe_path("../../etc/passwd", 16, path, sizeof path, &path_len) == BK_ERR_INVALID;
    bk_buffer_free(data, len);
    bk_zip_reader_free(r);
    bk_buffer_free(copy, copy_len);
    bk_buffer_free(zip, zip_len);
    return ok ? 0 : 8;
}
```

## ZIP64, limits and errors

**ZIP64** is read wherever it appears, and written when an entry, an offset or the entry count needs it
(`Auto`: an entry of 4 GiB or more, an offset past 4 GiB, more than 65 534 entries), or for every entry that asks
(`Always`, as Info-ZIP's `zip -fz` does). Archives split over several disks are not read.

**Limits** (`ZipLimits`; text keys and Python keywords of the same names): `max_entries` (65 536), the largest
entry by its recorded size `max_entry_size` (1 GiB), and `max_total`, the most bytes all reads from one reader may
give together (4 GiB). An entry that inflates past its recorded size stops there with an error.

**Errors** carry a kind and the byte where they were found: a malformed archive (`Format`), a CRC that does not
match (`Checksum`), a cut file (`Truncated`), a limit (`Limit`), an unsupported method, encryption or split archive
(`Unsupported`), a bad argument (`Invalid`), a failed read or write (`Io`). In C the code is `BK_ERR_DECODE`,
`_LIMIT`, `_UNSUPPORTED`, `_INVALID` or `_IO`, and `bk_compress_error` gives the kind (`BK_COMPRESS_E_*`) and byte;
an error in option text is `BK_COMPRESS_E_TEXT`, placed by `bk_data_error_position`. In Python a damaged or
hostile archive raises `compress.CompressError` (a `ValueError` with `kind` and `offset`), a bad argument
`ValueError`, a file problem `OSError`.

**Cancelling.** Compressing or reading a big buffer or entry can take a while. The `_on` forms in Rust
(`deflate_on`, `inflate_on`, `ZipReader::open_on`, `read_on`, `ZipWriter::add_on`, `finish_on`) take a
`brightkiln::Runner` with a cancel flag, the `_ctl` forms in C (`bk_deflate_ctl`, `bk_inflate_ctl`,
`bk_zip_reader_open_ctl`, `_read_ctl`, `bk_zip_writer_add_ctl`, `_save_ctl`) a `BkControl`, and Python's calls a
`control=` (`brightkiln.Control`). Setting the flag from another thread stops the call soon after (every 64 KiB
of output when deflating, 256 KiB when inflating) with the kind `Cancelled` (`BK_ERR_CANCELLED` and
`BK_COMPRESS_E_CANCELLED` in C, `brightkiln.Cancelled` in Python), and nothing is half made: a cancelled add adds
no entry and the writer goes on. The bytes are the same as the plain calls'.

```python
import threading
import brightkiln
from brightkiln import compress

stop = brightkiln.Control()
threading.Timer(0.001, stop.cancel).start()      # a cancel button, say
try:
    z = compress.deflate(bytes(range(256)) * 200_000, "gzip", 9, control=stop)
except brightkiln.Cancelled:
    z = None
```

```rust
use brightkiln::compress::zip::{EntryOptions, ZipLimits, ZipReader, ZipWriter};
use brightkiln::compress::ErrorKind;

let mut w = ZipWriter::new(Vec::new());
w.add("big.bin", &[0; 100_000], &EntryOptions::default()).unwrap();
let mut file = w.finish().unwrap();
let small = ZipLimits { max_entry_size: 50_000, ..ZipLimits::default() };
assert_eq!(ZipReader::from_bytes(&file, &small).unwrap().read(0).unwrap_err().kind, ErrorKind::Limit);
let crc = file.len() - 22 - 46 - 7 + 16; // the central directory's CRC of the entry
file[crc] ^= 1;
let e = ZipReader::from_bytes(&file, &ZipLimits::default()).unwrap().read(0).unwrap_err();
assert_eq!(e.kind, ErrorKind::Checksum);
println!("{e}"); // entry 0: its CRC-32 does not match its data at byte ...
```

```c
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
    static const uint8_t zeros[100000];
    BkZipWriter *w = NULL;
    BkZipReader *r = NULL;
    uint8_t *zip = NULL, *data = NULL;
    size_t zip_len = 0, len = 0;
    if (bk_zip_writer_new(&w) || bk_zip_writer_add(w, "big.bin", 7, zeros, sizeof zeros, NULL, 0)) return 1;
    if (bk_zip_writer_finish(w, &zip, &zip_len) || bk_zip_writer_free(w)) return 2;

    const char *small = "{\"max_entry_size\": 50000}";
    if (bk_zip_reader_from_bytes(zip, zip_len, small, strlen(small), &r)) return 3;
    if (bk_zip_reader_read(r, 0, &data, &len) != BK_ERR_LIMIT) return 4;
    bk_zip_reader_free(r);

    zip[zip_len - 22 - 46 - 7 + 16] ^= 1;   /* the central directory's CRC of the entry */
    if (bk_zip_reader_from_bytes(zip, zip_len, NULL, 0, &r)) return 5;
    if (bk_zip_reader_read(r, 0, &data, &len) != BK_ERR_DECODE) return 6;
    uint32_t kind = 0;
    uint64_t offset = 0;
    bk_compress_error(&kind, &offset);
    bk_zip_reader_free(r);
    bk_buffer_free(zip, zip_len);
    return kind == BK_COMPRESS_E_CHECKSUM ? 0 : 7;
}
```
