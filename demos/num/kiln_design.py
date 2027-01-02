"""kiln_design: plans a kiln before it is built: its wall, its first firing and what it costs to run, with no window.

    python3 demos/num/kiln_design.py OUT_FOLDER

The wall is made of shapes: a block of brick, less the chamber and the grooves for the heating wire. Points scattered over it are joined to triangles,
and how the heat goes through them is a few thousand sparse equations. What the wall loses goes into two differential equations, the chamber and the brick, in
which a controller switches the heating at two temperatures. A thermometer with noise and faults writes a log of that. Then only the log is used: a
filter and its peaks say how often the controller switched, and a curve is fitted to the cooling. Last comes the cheapest wall of two materials that does not get
too hot to touch. The answers are in summary.txt, and in four charts. kiln_design.rs (Rust) and kiln_design.c (C) do the same work and write
the same files, byte for byte (python/tests/test_kiln_design.py checks it).
"""
import argparse
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "..", "python"))
from brightkiln import num  # noqa: E402

geometry, ode, optimize = num.geometry, num.ode, num.optimize

WIDE, DEEP = 90.0, 80.0                                     # the kiln from above, in centimetres
ROOM, HOT = 20.0, 1040.0                                    # degrees
BRICK = 0.0025                                              # watts through a centimetre of brick, for each degree
INSIDE, OUTSIDE = 0.02, 0.0012                              # watts into and out of a square centimetre of it, for each degree
TALL = 70.0                                                 # how high the chamber is


def box(x0, y0, x1, y1):
    return [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]


def wall():
    """The wall from above: a block less the chamber, with four grooves for the wire at each side."""
    grooves = []
    for i in range(4):
        y = 22 + 10.0 * i
        grooves += [box(13, y, 17, y + 4), box(WIDE - 17, y, WIDE - 13, y + 4)]
    hollow = geometry.combine([box(16, 16, WIDE - 16, DEEP - 16)], grooves, "join")
    return geometry.combine([box(0, 0, WIDE, DEEP)], hollow, "subtract")


def mesh(shape):
    """Points on the outlines, a centimetre apart or less, and within; and the triangles between them that are brick."""
    points, edges = [], []
    for outline in shape:
        corners, first = outline.tolist(), len(points)
        for i, (ax, ay) in enumerate(corners):
            bx, by = corners[(i + 1) % len(corners)]
            parts = num.ceil(max(abs(bx - ax), abs(by - ay)))           # (all sides go along an axis)
            points += [(ax + (bx - ax) * k / parts, ay + (by - ay) * k / parts) for k in range(int(parts))]
        edges += [(k, k + 1 if k + 1 < len(points) else first) for k in range(first, len(points))]
    deep = geometry.grow(shape, -0.6, "sharp")                          # not too near to the outlines
    some = geometry.scatter(num.random.Generator(1040), (0, 0), (WIDE, DEEP), 1.2)
    inside = geometry.inside(deep, some).tolist()
    points += [(x, y) for (x, y), where in zip(some.tolist(), inside) if where > 0]
    found = geometry.triangulate(points, edges).triangles.tolist()
    centres = [[(points[a][k] + points[b][k] + points[c][k]) / 3 for k in (0, 1)] for a, b, c in found]
    brick = geometry.inside(shape, centres).tolist()
    return points, edges, [t for t, where in zip(found, brick) if where > 0]


def heat(points, edges, triangles):
    """The temperature at each point, and the watts that go out through each centimetre of height."""
    values, rows, columns, b = [], [], [], [0.0] * len(points)

    def add(row, column, value):
        values.append(value), rows.append(row), columns.append(column)

    for t in triangles:                                     # the heat that goes through a triangle
        (ax, ay), (bx, by), (cx, cy) = (points[i] for i in t)
        side = [(by - cy, cx - bx), (cy - ay, ax - cx), (ay - by, bx - ax)]
        twice = side[2][1] * side[1][0] - side[1][1] * side[2][0]
        for i in range(3):
            for k in range(3):
                add(t[i], t[k], BRICK * (side[i][0] * side[k][0] + side[i][1] * side[k][1]) / (2 * abs(twice)))

    def outer(p):
        return p[0] == 0 or p[0] == WIDE or p[1] == 0 or p[1] == DEEP

    for p, q in edges:                                      # into the brick from the chamber, and out to the room
        long = abs(points[q][0] - points[p][0]) + abs(points[q][1] - points[p][1])
        out = outer(points[p])
        each, air = (OUTSIDE if out else INSIDE) * long / 2, ROOM if out else HOT
        for i in (p, q):
            add(i, i, each)
            b[i] += each * air
    a = num.sparse.triplets(values, rows, columns, (len(points), len(points)))
    t = num.sparse.cholesky(a).solve(b).tolist()
    lost = 0.0
    for p, q in edges:
        if outer(points[p]):
            long = abs(points[q][0] - points[p][0]) + abs(points[q][1] - points[p][1])
            lost += OUTSIDE * long * ((t[p] + t[q]) / 2 - ROOM)
    return t, lost


def draw_wall(shape, points, t):
    """The temperatures as colours, with lines of equal heat and the outlines of the wall."""
    table = num.interpolate.Surface(points, t).grid(num.linspace(0, WIDE, 181), num.linspace(0, DEEP, 161))
    extent = (-0.25, WIDE + 0.25, -0.25, DEEP + 0.25)
    chart = num.Chart("The wall from above", xlabel="centimetres", size=(720, 600)).set_label("color", "degrees")
    chart.heat_map(table, extent=extent).contours(table, [200, 400, 600, 800, 1000], color=(255, 255, 255), extent=extent)
    for outline in shape:
        x, y = zip(*(outline.tolist() + outline.tolist()[:1]))
        chart.line(x, y, color=(0, 0, 0), width=1.5)
    return chart


def fire(loss):
    """Ten hours: five with the heating on or held between two temperatures, and five of cooling. Gives the temperature each minute, and how
    often the heating was switched off."""
    power, chamber, body = 14000.0, 50000.0, 150000.0       # watts, and the joules for a degree: of the chamber with its pots, and of the brick
    through = 2 * loss                                      # watts for a degree: into the middle of the brick, and out of it
    log, state, minute, on, switched = [], [ROOM, ROOM], 0.0, True, 0
    for end in (300.0, 600.0):                              # the heating is on for the first five hours
        while minute < end:
            watts = power if on else 0.0

            def change(_, y):
                flow = through * (y[0] - y[1])
                return [60 * (watts - flow) / chamber, 60 * (flow - through * (y[1] - ROOM)) / body]

            level, way = (HOT + 20, "rising") if on else (HOT - 20, "falling")
            events = [ode.Event(lambda _, y: y[0] - level, way, stops=True)] if end == 300 else []
            part = ode.solve(change, minute, end, state, events=events)
            while len(log) < part.end_time:
                log.append(part.at(float(len(log)))[0])
            minute, state = part.end_time, list(part.end)
            if part.stopped:
                switched += on
                on = not on
        on = False
    return log, switched


def measure(log):
    """What the thermometer says: with noise, and three times nothing, as its plug is loose."""
    said = num.array(log) + num.random.Generator(7).normal(0, 4, size=len(log))
    for minute in (322, 395, 481):
        said[minute] = 0
    return said


def holding(said, switched, lines):
    """How often did the controller switch the heating off? Each time is a peak, once the noise is out."""
    clean = num.signal.Filter.butterworth(3, below=0.15, rate=1).apply_both(said[:300])
    peaks = num.signal.peaks(clean, height=HOT, prominence=15).index
    every = (peaks[-1] - peaks[0]) / (len(peaks) - 1)
    lines.append(f"it is hot after {peaks[0] / 60:.1f} hours, and then heats every {every:.1f} minutes: {len(peaks)} peaks in the log, switched off {switched} times")
    chart = num.Chart("Holding the temperature", xlabel="minutes", ylabel="degrees", size=(720, 400))
    t = num.arange(200.0, 300)
    chart.scatter(t, said[200:300], label="thermometer").line(t, clean[200:300], label="filtered")
    return chart


def cooling(said, lines):
    """Two parts cool down, the chamber quickly and the brick slowly: two curves in one, whatever the thermometer says now and then."""
    def model(t, a, quick, b, slow):
        return num.exp(-quick * t) * a + num.exp(-slow * t) * b + ROOM

    hours = num.arange(300.0) / 60
    fit = optimize.fit(model, hours, said[300:], start=[500, 3, 500, 0.3], low=0, high=[2000, 50, 2000, 50], outliers="ignore")
    a, quick, b, slow = fit.x
    left_out = sum(w == 0 for w in fit.weights.tolist())
    half = num.log(2)
    lines.append(f"it cools by half in {half / quick * 60:.0f} minutes at first and in {half / slow:.2f} hours later; {left_out} readings are wrong")
    opened = optimize.root(lambda t: model(t, a, quick, b, slow) - 60, 0, 100).x
    lines.append(f"it can be opened {opened:.1f} hours after the firing, at 60 degrees")
    chart = num.Chart("Cooling", xlabel="hours", ylabel="degrees", size=(720, 400))
    chart.scatter(hours[::5], said[300::5], label="thermometer").line(hours, model(hours, a, quick, b, slow), label="fit")
    return chart


def cheapest(lines):
    """How many centimetres of brick, and of fibre behind it, for the least money in five years? The fibre stands 850 degrees, and a hand 60."""
    def flow(w):                                            # watts through a square metre
        return (HOT - ROOM) / (0.005 + w[0] / 25 + w[1] / 12 + 1 / 12.0)

    def cost(w):
        return 9 * w[0] + 6 * w[1] + 0.3 * flow(w)

    def skin(w):
        return ROOM + flow(w) / 12

    def behind(w):
        return HOT - flow(w) * (0.005 + w[0] / 25)

    best = optimize.minimize_within(cost, [10, 10], low=[2, 0], high=[40, 40], conditions=[(skin, 0, 60), (behind, 0, 850)])
    b, f = best.x
    lines.append(f"cheapest wall: {b:.1f} cm of brick and {f:.1f} cm of fibre, {best.value:.0f} a square metre in five years")
    lines.append(f"its skin gets to {skin([b, f]):.0f} degrees, and the fibre to {behind([b, f]):.0f}")
    x, y = [5 + 0.25 * i for i in range(81)], [5 + 0.25 * i for i in range(81)]
    extent = (4.875, 25.125, 4.875, 25.125)
    chart = num.Chart("What a wall costs", xlabel="centimetres of brick", ylabel="centimetres of fibre", size=(640, 560))
    chart.set_label("color", "a square metre in five years")
    chart.heat_map([[cost([b, f]) for b in x] for f in y], extent=extent)
    chart.contours([[skin([b, f]) for b in x] for f in y], [60], label="skin at 60", color=(255, 160, 40), extent=extent)
    chart.contours([[behind([b, f]) for b in x] for f in y], [850], label="fibre at 850", color=(0, 0, 0), extent=extent)
    return chart.scatter([b], [f], label="cheapest", color=(214, 39, 40), width=10)


def run(out):
    os.makedirs(out, exist_ok=True)
    lines, shape = [], wall()
    points, edges, triangles = mesh(shape)
    lines.append(f"{geometry.area(shape):.0f} square centimetres of brick, in {len(triangles)} triangles between {len(points)} points")
    t, lost = heat(points, edges, triangles)
    draw_wall(shape, points, t).save(os.path.join(out, "wall.svg"))
    watts = lost * TALL * 1.8                               # the floor and the lid lose about as much again, less the corners
    lines.append(f"the wall loses {lost:.1f} watts for a centimetre of height, the kiln {watts / 1000:.1f} kilowatts")

    log, switched = fire(watts / (HOT - ROOM))
    said = measure(log)
    num.save(os.path.join(out, "log.npy"), said)
    holding(said, switched, lines).save(os.path.join(out, "holding.svg"))
    cooling(said, lines).save(os.path.join(out, "cooling.svg"))
    chart = cheapest(lines)
    chart.save(os.path.join(out, "cost.svg")).save(os.path.join(out, "cost.png"))
    with open(os.path.join(out, "summary.txt"), "wb") as f:
        f.write(("\n".join(lines) + "\n").encode())
    return lines


if __name__ == "__main__":
    p = argparse.ArgumentParser(description="Plans a kiln: its wall, its first firing and what it costs to run.")
    p.add_argument("out", metavar="OUT_FOLDER")
    a = p.parse_args()
    print("\n".join(run(a.out)))
    print(f"wrote {a.out}")
