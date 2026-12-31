"""site_lab: a small website built from its sources, and looked at the way a browser would, with no window.

    python3 demos/web/site_lab.py OUT_FOLDER

The site of a café is in cafe/ beside it: two pages in Markdown, a menu and a guest book as JSON, templates and a style sheet. site_lab
paints a picture, an icon and two small signs, cleans what guests wrote, puts each page into its template and writes the whole
site to OUT_FOLDER/site, ready for any web server, after every link in it was followed.

Then it reads the pages back as a browser does and works out what they look like on a screen, a phone in the dark and
on paper (look.txt): sizes, colours, and which text is too pale to read, with the line of the style sheet that made it so. text.txt has the
words of each page as they are shown, with their links. summary.txt says what was done. site_lab.rs (Rust) and site_lab.c (C)
do the same work and write the same files, byte for byte (python/tests/test_site_lab.py checks it).
"""
import argparse
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "..", "python"))
from brightkiln import data, imaging, web  # noqa: E402

CAFE = os.path.join(HERE, "cafe")
ADDRESS = "https://kiln.example/cafe/"
PAGES = ["", "menu/", "guests/", "visit/"]


def source(name):
    with open(os.path.join(CAFE, name), encoding="utf-8") as f:
        return f.read()


def write(out, name, text):
    with open(os.path.join(out, name), "wb") as f:
        f.write(text.encode("utf-8"))


def pot(w, h):
    """A blue pot on a table, painted pixel by pixel."""
    pixels, cx, cy, r = bytearray(), w // 2, h * 9 // 16, h * 5 // 16
    for y in range(h):
        shade = y * 40 // h
        table = y > h * 13 // 16
        neck = r // 2 if y >= cy - r * 5 // 4 else 0        # half as wide as the pot
        if cy - r * 11 // 8 <= y < cy - r * 5 // 4:
            neck = r * 2 // 3                               # the rim
        band = (y * 16 // h) % 3 == 0
        for x in range(w):
            dx, dy = x - cx, y - cy
            if dx * dx + dy * dy < r * r or (y < cy and abs(dx) < neck):
                light = (dx + r) * 70 // (2 * r)
                pixels += bytes((120 + light, 150 + light, 180 + light) if band else (40 + light, 80 + light, 130 + light))
            elif table:
                pixels += bytes((176, 132, 96))
            else:
                pixels += bytes((245 - shade, 232 - shade, 214 - shade))
    return imaging.Raster.from_bytes(w, h, imaging.RGB8, pixels)


def sign(red, green, blue, flame):
    """A sign of 16 by 16 pixels: a diamond, or a flame."""
    pixels = bytearray()
    for y in range(16):
        for x in range(16):
            side = abs(2 * x - 15)
            inside = side <= y if flame else side + abs(2 * y - 15) < 16
            pixels += bytes((red, green, blue, 255) if inside else (0, 0, 0, 0))
    return imaging.Raster.from_bytes(16, 16, imaging.RGBA8, pixels)


def build(out, lines):
    """Makes the site and writes it."""
    site = web.Site(ADDRESS, "The Kiln Café")
    templates = web.Templates()
    templates.load(CAFE)                                    # page.html, menu.html, guests.html
    templates.check()
    site.templates(templates, "page")

    photo = web.make_picture(pot(640, 400), "images/pot", "A blue pot on a table", widths=[320, 640], sizes="(max-width: 44rem) 100vw, 44rem")
    signs = web.make_sprites("images/tags", {"new": sign(47, 125, 80, False), "hot": sign(196, 62, 28, True)})
    icons = web.make_icons(pot(512, 512), "The Kiln Café", short_name="Kiln", theme=(163, 68, 31))
    for files in (photo, signs, icons):
        site.add_files(files)
    site.add_file("cafe.css", source("cafe.css"))
    site.stylesheet("cafe.css")
    site.stylesheet("images/tags.css")

    markdown = web.Markdown(heading_ids=True)
    site.add("", [markdown.to_document(source("home.md")), photo.element()], menu_title="Home", source="home.md")
    menu = data.Document.parse(source("menu.json"), "json")
    site.add("menu/", templates.render("menu", menu), source="menu.json")

    # What guests write is Markdown too, but it is theirs: only what is on the sanitizer's list stays.
    strangers = web.Markdown(sanitizer=web.Sanitizer())
    guests = data.Document.parse(source("comments.json"), "json")
    for entry in guests.root["entries"]:
        entry.add(strangers.to_html(entry["text"].value), "html")
    site.add("guests/", templates.render("guests", guests), source="comments.json")
    site.add("visit/", markdown.to_document(source("visit.md")), source="visit.md")

    folder = os.path.join(out, "site")
    built = site.build(folder)                              # an error, and nothing written, if a link leads nowhere
    lines.append(f"site: {built.pages} pages, {built.files} files, {built.links} links followed, {len(built.outside)} to other sites")
    lines.append(f"built again: {site.build(folder).written} files written")
    return folder


def channel(c):
    """How much light a part of a colour gives."""
    return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4


def light(color):
    return 0.2126 * channel(color[0]) + 0.7152 * channel(color[1]) + 0.0722 * channel(color[2])


def contrast(styles, node):
    """How well an element's text stands out from what is behind it, 1 to 21, as the accessibility guidelines count it. Below 4.5 is too
    little. None for what is not shown."""
    text, behind = light(styles[node].color("color")), None
    while node is not None and node in styles:
        if styles[node]["display"] == "none":
            return None
        back = styles[node].color("background-color")
        if behind is None and back[3] > 0:                  # (this site has no half-clear ones)
            behind = light(back)
        node = node.parent
    behind = 1.0 if behind is None else behind              # a window is white
    return (max(text, behind) + 0.05) / (min(text, behind) + 0.05)


SCREENS = [
    ("a screen", web.Media(1280, 720)),
    ("a phone in the dark", web.Media(390, 844, scale=3, hover="none", pointer="coarse", prefers_color_scheme="dark")),
    ("paper", web.Media(794, 1123, print=True)),
]


def look(out, folder, lines):
    """What the pages look like, worked out from the files as they were written."""
    t, words, pale = "", "", 0

    def sheet(address):
        """The style sheet at an address of the site, from its folder."""
        path = os.path.join(folder, address[len(ADDRESS):]) if address.startswith(ADDRESS) else ""
        if not os.path.isfile(path):
            return None
        with open(path, "rb") as f:
            return f.read()

    for address in PAGES:
        page = data.Document.load(os.path.join(folder, address, "index.html"))
        for name, media in SCREENS:
            cascade = web.Cascade(media)
            cascade.add_page(page, ADDRESS + address, files=sheet)
            styles = cascade.styles(page)
            t += f"/{address} on {name}\n"
            for selector in ("body", "nav", "h1", "h2", "td + td", "article", "footer p"):
                node = page.query(selector)
                if node is None:
                    continue
                s = styles[node]
                t += (f"  {selector}: {s['display']}, {s.px('font-size'):.2f}px/{s['line-height']}, {s['color']}, "
                      f"{s['text-align']}, {s['background-color']}\n")
            for node in page.query_all("h1, h2, p, li, a, td, th"):
                ratio = contrast(styles, node)
                if ratio is not None and ratio < 4.5:
                    pale += 1
                    why = styles[node].declarations("color")[0]
                    t += f"  too pale: {node.name}, {ratio:.2f}, from {why.selector} on line {why.line}\n"
            if media.print or media.width > 600:
                continue
            rich = styles.rich_text(page.query("main"))
            words += f"/{address}\n{rich.text.text}\n"
            for n, link in enumerate(rich.links, 1):
                words += f"  {n}: {link.href}\n"
    write(out, "look.txt", t)
    write(out, "text.txt", words)
    lines.append(f"look: {len(PAGES)} pages on {len(SCREENS)} screens, {pale} texts too pale")


def run(out):
    """Builds the site into `out`, looks at it, and gives the summary's lines."""
    os.makedirs(out, exist_ok=True)
    lines = []
    look(out, build(out, lines), lines)
    write(out, "summary.txt", "\n".join(lines) + "\n")
    return lines


def main():
    p = argparse.ArgumentParser(description="a small website built and looked at")
    p.add_argument("out", help="the folder to write into (made if missing)")
    a = p.parse_args()
    for line in run(a.out):
        print(line)
    print(f"site_lab: done, files in {a.out}")


if __name__ == "__main__":
    main()
