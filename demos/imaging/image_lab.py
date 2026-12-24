"""image_lab: brightkiln's imaging from Python, end to end, with no window.

    python3 demos/imaging/image_lab.py OUT_FOLDER [--threads N]

It makes two pictures from a formula (a scene and a logo), writes the scene in every format brightkiln writes and
reads each file back, makes an animation and writes it as GIF, APNG and WebP, runs operations on the scene, writes a pipeline document and runs it, then runs a batch over the
files it wrote, with a progress line per item, and a second batch cancelled after its second item. Everything goes
into OUT_FOLDER (made if missing). image_lab.rs (Rust) and image_lab.c (C) do the same work and
write the same files, byte for byte (python/tests/test_image_lab.py checks it); only `cancelled/` and the printed
lines may differ, as a cancelled run's last items depend on timing.
"""
import argparse
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "..", "python"))
from brightkiln import imaging  # noqa: E402

W, H = 96, 64

# Every format, written with these options (the option text each language gives), into codecs/.
CODECS = [
    ("scene.png", "png", {}),
    ("scene.jpg", "jpeg", {"quality": 85}),
    ("scene_progressive.jpg", "jpeg", {"quality": 85, "progressive": True}),
    ("scene.webp", "webp", {}),
    ("scene_lossy.webp", "webp", {"lossy": {"quality": 75}}),
    ("scene.tif", "tiff", {"compression": "lzw"}),
    ("scene.gif", "gif", {}),
    ("scene.bmp", "bmp", {}),
    ("scene.qoi", "qoi", {}),
]

# The animation, written in each format that animates (default options), into anim/.
ANIMATED = [("moving.gif", "gif"), ("moving.png", "png"), ("moving.webp", "webp")]

# One step each, applied to the scene as read back from PNG, into ops/.
OPERATIONS = [
    ("blur.png", {"gaussian_blur": {"sigma_x": 1.5, "sigma_y": 1.5}}),
    ("resize.png", {"resize": {"long_edge": 48, "sampler": "lanczos3"}}),
    ("levels.png", {"auto_levels": {}}),
    ("grey.png", {"greyscale": {}}),
    ("rotate.png", {"rotate": {"degrees": 15}}),
    ("overlay.png", {"overlay": {"image": "logo", "anchor": "bottom_right", "margin": [4, 4], "opacity": 0.8}}),
]

PIPELINE = """{
  "format": "brightkiln_pipeline",
  "version": 1,
  "steps": [
    {"auto_orient": {}},
    {"resize": {"long_edge": 64}},
    {"unsharp_mask": {"sigma": 1, "amount": 0.6}},
    {"overlay": {"image": "sources/logo.png", "anchor": "bottom_right", "margin": [2, 2]}}
  ]
}
"""

BATCH = """{
  "format": "brightkiln_batch",
  "version": 1,
  "inputs": [{"folder": {"path": "codecs", "select": {"extensions": ["png", "jpg", "webp", "tif", "bmp", "qoi"]}}}],
  "steps": [
    {"resize": {"long_edge": 40}},
    {"overlay": {"image": "sources/logo.png", "anchor": "top_left", "margin": [1, 1], "opacity": 0.5}}
  ],
  "output": {"folder": {"path": "OUTPUT", "template": "{stem}_{src_ext}.{ext}"}},
  "output_format": {"fixed": {"png": {}}},
  "existing": "replace"
}
"""


def scene():
    """The scene: an RGBA picture from integer arithmetic, so every language makes the same bytes."""
    px = bytearray(W * H * 4)
    for y in range(H):
        for x in range(W):
            i = (y * W + x) * 4
            d = (x - 60) * (x - 60) + (y - 28) * (y - 28)
            px[i] = (x * 255) // (W - 1)
            px[i + 1] = 230 if d < 300 else (y * 255) // (H - 1)
            px[i + 2] = ((x ^ y) & 15) * 16
            px[i + 3] = 255
    return imaging.Raster.from_bytes(W, H, imaging.RGBA8, bytes(px))


def logo():
    """The logo: a 16 x 16 ring, transparent outside it."""
    px = bytearray(16 * 16 * 4)
    for y in range(16):
        for x in range(16):
            i = (y * 16 + x) * 4
            d = (2 * x - 15) * (2 * x - 15) + (2 * y - 15) * (2 * y - 15)
            if 100 <= d <= 225:
                px[i:i + 4] = bytes([255, 140, 0, 255])
    return imaging.Raster.from_bytes(16, 16, imaging.RGBA8, bytes(px))


def write(path, data):
    with open(path, "wb") as f:
        f.write(data)


def lab(out, threads):
    for sub in ("sources", "codecs", "anim", "ops", "pipeline"):
        os.makedirs(os.path.join(out, sub), exist_ok=True)
    ctl = imaging.Control(threads)
    lines = []

    # 1. pictures, and their metadata
    meta = imaging.Meta()
    meta.add_text("Software", "brightkiln image_lab")
    meta.density = (2835, 2835, "meter")
    pic, mark = scene(), logo()
    imaging.save(os.path.join(out, "sources", "scene.png"), pic, meta=meta)
    imaging.save(os.path.join(out, "sources", "logo.png"), mark)

    # 2. every format, written and read back
    for name, fmt, options in CODECS:
        data = imaging.encode(pic, fmt, meta=meta, control=ctl, **options)
        write(os.path.join(out, "codecs", name), data)
        back = imaging.decode(data, control=ctl)
        p = imaging.probe(data)
        lines.append(f"{name}: {p.format.name} {p.width}x{p.height}, {len(data)} bytes, "
                     f"read back as {back.raster.format.mode} {back.raster.format.depth}")

    # 3. an animation: the logo moving across the scene, in the three formats that animate
    frames = [imaging.composite(pic, mark, x=8 + 14 * i, y=24, control=ctl) for i in range(6)]
    anim = imaging.Animation.from_canvases(frames, [(1, 10)] * 6, crop=True)
    for name, fmt in ANIMATED:
        data = imaging.encode_animated(anim, fmt, control=ctl)
        write(os.path.join(out, "anim", name), data)
        back = imaging.decode_animated(data, control=ctl)
        same = back.animation.canvases(control=ctl)[5].tobytes(imaging.RGBA8) == frames[5].tobytes(imaging.RGBA8)
        lines.append(f"{name}: {back.format.name}, {len(back.animation)} frames, {len(data)} bytes, "
                     f"last canvas {'exact' if same else 'close'}")

    # 4. operations on the scene read back from PNG
    png = imaging.open(os.path.join(out, "codecs", "scene.png"), control=ctl)
    for name, step in OPERATIONS:
        options = dict(next(iter(step.values())))
        if "image" in options:
            options["image"] = mark                      # the overlay's picture, given as a Raster
        step = {next(iter(step)): options}
        r = png.raster.apply(step, control=ctl)
        imaging.save(os.path.join(out, "ops", name), r)
        lines.append(f"{name}: {r.width}x{r.height}")

    # 5. a pipeline document, read (its logo from the file it names), run, and written back
    write(os.path.join(out, "pipeline.json"), PIPELINE.encode())
    pipeline = imaging.Pipeline.load(os.path.join(out, "pipeline.json"))
    r, m = pipeline.apply(png.raster, png.meta, control=ctl)
    imaging.save(os.path.join(out, "pipeline", "scene.png"), r, meta=m)
    write(os.path.join(out, "pipeline_normal.json"), pipeline.to_text(out).encode())
    lines.append(f"pipeline: {' > '.join(pipeline.names())}, {r.width}x{r.height}")

    # 6. a batch run over the files written, with progress
    write(os.path.join(out, "batch.json"), BATCH.replace("OUTPUT", "batch").encode())
    batch = imaging.Batch.load(os.path.join(out, "batch.json"))

    def progress(item):
        p = ctl.progress
        print(f"  batch: item {item.index + 1} of {p.total}, {item.name}: {item.status}")

    report = batch.run(control=ctl, on_item=progress, in_flight=2)
    report.save(os.path.join(out, "batch_report.json"))
    lines.append(f"batch: {report.summary}")

    # 7. the same batch cancelled from on_item after its second item: nothing half-written is left
    write(os.path.join(out, "cancel.json"), BATCH.replace("OUTPUT", "cancelled").encode())
    report = imaging.Batch.load(os.path.join(out, "cancel.json")).run(
        control=ctl, on_item=lambda item: item.index == 1, in_flight=1)
    ctl.reset()                                          # the flag stays set after a cancelled run
    written = sorted(os.listdir(os.path.join(out, "cancelled")))
    done = [o.name for i in report.items if i.status == "done" for o in i.outputs]
    if not (report.cancelled and report.totals.done >= 2 and report.totals.not_run >= 1 and written == sorted(done)):
        raise SystemExit(f"the cancelled run is not as expected: {report.summary}, {written}")
    print(f"  cancelled: {report.summary}")

    write(os.path.join(out, "summary.txt"), ("\n".join(lines) + "\n").encode())
    print("\n".join(lines))


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("out", help="the folder to write into (made if missing)")
    ap.add_argument("--threads", type=int, default=0, help="threads (0: one per core); results never depend on it")
    a = ap.parse_args()
    lab(a.out, a.threads)
    print(f"image_lab: done, files in {a.out}")


if __name__ == "__main__":
    main()
