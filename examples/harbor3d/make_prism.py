"""Generate a 64-emitter display from built-in shapes; no external assets."""
from math import cos, sin, tau
from pathlib import Path

lines = ["# Prism: 40 outer lamps, 20 inner lamps and four spotlights.",
         "camera exhibit 0 6.1 10.6 -28.8 0 37",
         "ambient 7794ff 0.055", "sun -0.4 1 0.6 eaf3ff 0.48"]


def item(name, shape, x, y, z, r, h, tint, mat="stone", tilt=0):
    lines.append(f"{name} root @{shape} {x:.4f} {y:.4f} {z:.4f} {tilt} 0 0 "
                 f"{r:.4f} {h:.4f} {r:.4f} {tint} {mat}.mat3d")


item("floor", "plinth", 0, -0.5, 0, 35, 1, "121729")
item("stage", "plinth", 0, 0, 0, 4.12, 2, "52607b")
item("lip", "ring", 0, -0.13, 0, 4.09, 1, "344cd8", "plasma")
item("well", "plinth", 0, 0.09, 0, 2.62, 0.36, "17233f")
item("track", "ring", 0, 0.095, 0, 2.52, 0.45, "ffffff", "gold")
item("pedestal", "plinth", 0, 0.42, 0, 1.38, 1.32, "7588ad")
item("seat", "plinth", 0, 0.46, 0, 1.25, 0.16, "161931")
item("trim", "ring", 0, 0.47, 0, 1.22, 1, "ff9247", "plasma")
item("star", "sphere", 0, 1.85, 0, 1.01, 1.01, "ffffff", "porcelain")
item("orbit", "ring", 0, 1.85, 0, 1.55, 1.55, "ffffff", "gold", 22)
item("orbit2", "ring", 0, 1.85, 0, 1.69, 1.69, "ffffff", "gold", 18)

palette = ["ff4011", "ff9632", "ff3062", "c626fd", "673cff", "3431ff",
           "007aff", "00daff", "00ffd0", "00afff", "5065ff", "9636ff",
           "f2299c", "ff334e", "ff6629", "ffb12e", "ff661b", "ff316b",
           "fe2877", "ff341d"]
for n, radius in [(40, 3.43), (20, 2.07)]:
    for i in range(n):
        a = tau*i/n
        x, z = radius*cos(a), radius*sin(a)
        color = palette[i*20//n]
        if n == 40:
            h = 0.24 + (1-sin(a)) * (0.76+0.34*cos(7*a)+0.17*sin(11*a))
            item(f"column{i}", "plinth", x, h, z, 0.18, 4*h, "bbc7de")
            item(f"lamp{i}", "plinth", x, h+0.1, z, 0.16, 0.4, color, "plasma")
            lines.append(f"point {x:.4f} {h+0.16:.4f} {z:.4f} 1.36 {color} 6")
        else:
            item(f"pearl{i}", "sphere", x, 0.24, z, 0.15, 0.15, color, "plasma")
            lines.append(f"point {x:.4f} 0.45 {z:.4f} 1.55 {color} 5")

lines.extend(["spot -2.6 3.3 0 4 06caff 8 -29 -90 31",
              "spot 2.6 3.3 0 4 ff4122 8 -29 90 31",
              "spot 0 4 -2 4.2 bc3aff 6 -45 180 32",
              "spot 0 0.65 2 3.4 ff9f48 3 28 0 30"])
Path(__file__).with_name("assets").joinpath("prism.scene").write_text(
    "\n".join(lines) + "\n", encoding="utf-8")
