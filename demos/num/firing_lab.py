"""firing_lab: the log of a kiln, twelve hours of three thermometers, worked through from numbers to charts, with no window.

    python3 demos/num/firing_lab.py OUT_FOLDER

The log is made up here, with the noise and faults that a real one has, and saved as readings.npy, which NumPy reads too. Then only the
readings are used: does one thermometer read too high (a paired t test)? Does the temperature swing, and how often (a Fourier transform)? How
fast did the kiln cool, and when may it be opened (a regression and a root)? How much heat did the pots get (an integral)? And how even is
the temperature on a shelf (140 linear equations)? The answers are in summary.txt, and in five charts. firing_lab.rs (Rust) and firing_lab.c (C) do
the same work and write the same files, byte for byte (python/tests/test_firing_lab.py checks it).
"""
import argparse
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "..", "python"))
from brightkiln import num  # noqa: E402

MINUTES = 720                                               # one reading a minute
FIRED = 480                                                 # the heating ends here
ROOM = 20.0


def program():
    """The temperature that the kiln was set to, as a curve: up slowly while the pots dry, then faster, then held."""
    return num.interpolate.Spline.monotone([0, 120, 240, 380, 420, FIRED], [ROOM, 120, 600, 1000, 1040, 1040])


def measure(plan):
    """What the three thermometers said: rows of readings, one a minute."""
    t = num.arange(float(MINUTES))
    heating = plan(t[:FIRED]) + num.sin_pi(t[:FIRED] / 8) * 6           # the controller switches on and off every 16 minutes
    cooling = num.exp((t[FIRED:] - FIRED) / -130) * 1020 + ROOM
    true = num.concat([heating, cooling])
    noise = num.random.Generator(1040).normal(0, 2, size=(3, MINUTES))
    return true + noise + num.array([[0.0], [0.0], [3.5]])              # and the third reads too high


def thermometers(readings, lines):
    """Is one of them off? Takes its fault out, and gives the mean of the three."""
    others = readings[:2].mean(axis=0)
    test = num.stats.ttest_rel(readings[2], others)
    low, high = num.stats.mean_interval(readings[2] - others)
    lines.append(f"thermometer 3 reads {low:.2f} to {high:.2f} degrees above the others (p {'< 0.001' if test.pvalue < 0.001 else 'not small'})")
    fixed = readings.copy()
    fixed[2] = readings[2] - (readings[2] - others).mean()
    return fixed


def swing(mean, plan, lines):
    """How the temperature swings about the program, by the strength of each period."""
    t = num.arange(float(FIRED))
    strength = abs(num.fft.rfft(mean[:FIRED] - plan(t))) * (2 / FIRED)
    best = 1 + strength[1:].argmax()
    lines.append(f"it swings every {FIRED / best:.1f} minutes, {strength[best]:.1f} degrees up and down")
    chart = num.Chart("What swings", xlabel="swings an hour", ylabel="degrees", yscale="log", size=(640, 400))
    return chart.line(num.fft.rfftfreq(FIRED, 1 / 60)[1:121], strength[1:121])


def cooling(mean, lines):
    """Cooling is a straight line in the logarithm. Where does it reach 60 degrees?"""
    t = num.arange(float(FIRED), MINUTES)
    fit = num.stats.linregress(t, num.log(mean[FIRED:] - ROOM))
    open_at = num.optimize.root(lambda x: num.exp(fit.intercept + fit.slope * x) - 40, FIRED, 5000).x
    lines.append(f"it cools by half every {-num.log(2) / fit.slope:.1f} minutes (r squared {fit.rvalue * fit.rvalue:.5f})")
    lines.append(f"it can be opened after {open_at / 60:.1f} hours, at 60 degrees")
    chart = num.Chart("Cooling", xlabel="minutes", ylabel="degrees above the room", yscale="log", size=(640, 400))
    ends = num.array([float(FIRED), open_at])
    chart.scatter(t[::10], mean[FIRED:][::10] - ROOM, label="measured")
    return chart.line(ends, num.exp(ends * fit.slope + fit.intercept), label="fit", dashed=True)


def work(celsius):
    """How much a minute at a temperature does to clay, against one at 1040 degrees."""
    return num.exp(30000 * (1 / 1313.15 - 1 / (celsius + 273.15)))


def heat(mean, plan, lines):
    """The heat work of the firing: planned, and as it was."""
    planned = num.integrate.quad(lambda t: work(plan(t)), 0, FIRED, within=1e-9)
    had = num.integrate.trapezoid(num.array([work(c) for c in mean.tolist()]))
    lines.append(f"heat work: {had:.1f} minutes at 1040 degrees, {planned.value:.1f} planned")


def shelf(lines):
    """The temperature on a shelf between its edges, where each place has the mean of its four neighbours."""
    rows, cols = 10, 14
    a, b = num.eye(rows * cols), [0.0] * (rows * cols)
    for r in range(rows):
        for c in range(cols):
            for y, x in ((r - 1, c), (r + 1, c), (r, c - 1), (r, c + 1)):
                if 0 <= y < rows and 0 <= x < cols:
                    a[r * cols + c, y * cols + x] = -0.25
                else:                                       # the back, the door, and the heating at both sides
                    b[r * cols + c] += 0.25 * (1042 if y < 0 else 1030 if y == rows else 1048)
    t = num.linalg.solve(a, b).reshape(rows, cols)
    lines.append(f"on the shelf it is {t.min():.1f} to {t.max():.1f} degrees")
    chart = num.Chart("The shelf from above", xlabel="heating at both sides, the door in front", size=(640, 420))
    return chart.set_label("color", "degrees").heat_map(t)


def noise(fixed, mean, lines):
    """What is left is noise. Is it a normal distribution?"""
    left = (fixed - mean).flatten()
    std = left.std(ddof=1)
    bell = num.stats.normal(0, std)
    lines.append(f"the noise: {std:.2f} degrees" + (", as a normal distribution has it" if num.stats.kstest(left, bell).pvalue > 0.05 else ""))
    x = num.linspace(-6, 6, 121)
    chart = num.Chart("Noise", xlabel="degrees off the mean", ylabel="density", size=(640, 400))
    return chart.histogram(left, bins=24, range=(-6, 6), density=True, label="readings").line(x, bell.pdf(x), label="normal")


def run(out):
    os.makedirs(out, exist_ok=True)
    lines, plan = [], program()
    readings = measure(plan)
    num.save(os.path.join(out, "readings.npy"), readings)

    fixed = thermometers(readings, lines)
    mean = fixed.mean(axis=0)
    swing(mean, plan, lines).save(os.path.join(out, "swing.svg"))
    cooling(mean, lines).save(os.path.join(out, "cooling.svg"))
    heat(mean, plan, lines)
    shelf(lines).save(os.path.join(out, "shelf.svg"))
    noise(fixed, mean, lines).save(os.path.join(out, "noise.svg"))

    hours = num.arange(float(MINUTES)) / 60
    chart = num.Chart("A firing", xlabel="hours", ylabel="degrees", size=(800, 450))
    chart.line(hours, mean, label="measured")
    chart.line(hours[:FIRED:20], plan(hours[:FIRED:20] * 60), label="program", dashed=True)
    marks = num.arange(30, MINUTES, 60).tolist()            # the spread of the three, ten times as large
    chart.scatter(hours.take(marks), mean.take(marks), label="spread x 10", yerr=fixed.std(axis=0, ddof=1).take(marks) * 10)
    chart.save(os.path.join(out, "firing.svg")).save(os.path.join(out, "firing.png"))
    with open(os.path.join(out, "summary.txt"), "wb") as f:
        f.write(("\n".join(lines) + "\n").encode())
    return lines


if __name__ == "__main__":
    p = argparse.ArgumentParser(description="Works through the log of a kiln, from numbers to charts.")
    p.add_argument("out", metavar="OUT_FOLDER")
    a = p.parse_args()
    print("\n".join(run(a.out)))
    print(f"wrote {a.out}")
