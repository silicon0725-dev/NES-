"""Build a synthetic 128x64 Radiance RGBE twilight panorama (stdlib only)."""
from math import tau, pi, sin, cos, exp, frexp
from pathlib import Path


def rgbe(u, v):
    phi, theta = tau * (u - .5), pi * v
    x, y, z = cos(phi)*sin(theta), cos(theta), sin(phi)*sin(theta)
    haze = exp(-5 * abs(y))
    sun = max(0, -.63*x + .24*y - .74*z) ** 120
    panel = max(0, .8*x + .36*y + .48*z) ** 32
    rgb = [.04 + 1.45*haze + 18*sun + 1.8*panel,
           .12 + .40*haze + 8*sun + 3*panel,
           .45 + .08*haze + 2*sun + 6*panel]
    if y < -.09 + .045*sin(phi*9) + .026*cos(phi*17):
        rgb = [.07, .05, .1]
    exponent = frexp(max(rgb))[1]
    return bytes([int(c * 2**(8-exponent)) for c in rgb] + [128 + exponent])


with Path(__file__).with_name('assets').joinpath('twilight.hdr').open('wb') as out:
    out.write(b'#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 64 +X 128\n')
    for j in range(64):
        out.write(bytes([2, 2, 0, 128]))
        for channel in zip(*(rgbe((i+.5)/128, (j+.5)/64) for i in range(128))):
            for start in (0, 64):
                out.write(bytes([64, *channel[start:start+64]]))
