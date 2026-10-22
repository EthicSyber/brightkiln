import sys, os
sys.path.insert(0, os.path.dirname(__file__))
import brightkiln as bk

s = bk.Surface((64, 64))
s.fill((20, 20, 30))
bk.draw.rect(s, (200, 60, 60), (8, 8, 24, 24))
bk.draw.circle(s, (60, 200, 120, 180), (32, 32), 16)
bk.draw.line(s, (255, 255, 255), (0, 0), (63, 63))
assert s.get_at((10, 10)) == (255, 255, 255, 255) or s.get_at((10, 10))[0] > 150
assert s.get_at((60, 4)) == (20, 20, 30, 255)
spr = bk.Surface((4, 4)); spr.fill((0, 0, 255)); s.blit(spr, (60, 60))
assert s.get_at((61, 61)) == (0, 0, 255, 255)
print("ok", s.get_size(), len(s.to_bytes()), "bytes")
