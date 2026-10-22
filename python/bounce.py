"""Interactive demo: bouncing ball, arrow keys nudge it, click to teleport, Esc/close quits."""
import sys, os
sys.path.insert(0, os.path.dirname(__file__))
import brightkiln as bk

screen = bk.display.set_mode((640, 480), "brightkiln bounce")
clock = bk.Clock()
x, y, vx, vy, r = 320.0, 240.0, 180.0, 140.0, 24
running = True
while running:
    dt = clock.tick(60) / 1000
    for e in bk.event.get():
        if e.type == bk.QUIT or (e.type == bk.KEYDOWN and e.key == bk.K_ESCAPE):
            running = False
        elif e.type == bk.KEYDOWN:
            vx += {bk.K_LEFT: -80, bk.K_RIGHT: 80}.get(e.key, 0)
            vy += {bk.K_UP: -80, bk.K_DOWN: 80}.get(e.key, 0)
        elif e.type == bk.MOUSEBUTTONDOWN:
            x, y = e.pos
    x += vx * dt; y += vy * dt
    if x < r or x > 640 - r: vx = -vx; x = min(max(x, r), 640 - r)
    if y < r or y > 480 - r: vy = -vy; y = min(max(y, r), 480 - r)
    screen.fill((16, 18, 28))
    bk.draw.circle(screen, (240, 170, 60), (int(x), int(y)), r)
    bk.draw.line(screen, (90, 90, 120), (0, 479), (639, 479))
    bk.display.flip()
bk.display.quit()
