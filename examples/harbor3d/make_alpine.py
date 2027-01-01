"""Regenerate the original alpine heightfield and the scene from a fixed seed (Pillow)."""
from pathlib import Path
from random import Random
from math import sin, cos, exp, pi, hypot
from PIL import Image

assets = Path(__file__).resolve().parent / 'assets'
rng = Random(315)
peaks = [(-14, -11, 9, 1), (-8, -12, 10, 1), (-3, -10, 7, 0.84),
         (2, -13, 11, 1.05), (7, -9, 7, 1), (12, -11, 10, 1.15),
         (-12, -2, 7, 1.22), (12, 0, 6, 1.1), (-13, 7, 5, 1), (13, 8, 5, 1)]


def elevation(x, z):
    # Ridged shoulders around a winding glacial lake.
    river = 2.2*sin(z*.47)+.5*cos(z*1.1)
    dist = abs(x-river)
    width = 1.15+2.9*exp(-((z-1)/4)**2)
    hills = .5*sin(.8*x+.25*z)+.25*cos(.8*z)+.15*sin(2*x+z)
    valley = 1.95+.36*(dist-width)+.4*hills
    u = x+.45*sin(z*1.7+x)+.19*sin(4*x+3*z)
    v = z+.36*cos(x*1.3)+.17*sin(3*x-3*z)
    ridge = max(h-k*hypot(u-a, v-b) for a,b,h,k in peaks)
    return max(.1, max(ridge, min(valley, 3.3+hills))+.09*sin(5*x+4*z))


height = Image.new('L', (129,129))
for i in range(129):
    for j in range(129):
        height.putpixel((i,j), min(255, round(elevation(i/4-16,j/4-16)*255/11)))
height.save(assets/'alpine.png')

pine = []
for y,r,top,color in [(-.25,.095,.65,'664731'),(.12,.36,.81,'114738'),
                      (.44,.30,1.05,'166043'),(.75,.215,1.29,'337348')]:
    pine += ['usemtl rgb_'+color, f'v 0 {top} 0']
    for i in range(7):
        t = 2*pi*i/7
        pine.append(f'v {r*cos(t):.5f} {y} {r*sin(t):.5f}')
    for i in range(7):
        pine.append(f'f -8 {(i+1)%7-7} {i-7}')
(assets/'fir.obj').write_text('\n'.join(pine)+'\n')
(assets/'lake.obj').write_text('v -16 0 -16\nv -16 0 16\nv 16 0 16\nv 16 0 -16\nf 1 2 3 4\n')
(assets/'lake.mat3d').write_text('mat3d-v1 pbr ffffff 0 0.26 0.16\n')
scene = ['camera vista 0 5.25 14 -8 0 53', 'sun -0.65 1 0.4 fff4cf 3',
         'terrain root alpine.png 32 11 200 126',
         'lake root lake.obj 0 1.95 0 0 0 0 1 1 1 158bac lake.mat3d']
used = set()
for _ in range(850):
    i,j = rng.randrange(7,121),rng.randrange(26,123)
    h = height.getpixel((i,j))*11/255
    if not 2.16 < h < 4.15 or (i,j) in used:
        continue
    used.add((i,j))
    scale = rng.uniform(.38,1.05)
    scene.append(f'fir{len(used)} root fir.obj {i/4-16} {h-.13:.3f} {j/4-16} 0 {rng.randrange(360)} 0 {scale:.3f} {scale:.3f} {scale:.3f} ffffff')
(assets/'alpine.scene').write_text('\n'.join(scene)+'\n')
scene[2] += ' water 1.95'
del scene[3]
(assets/'water.scene').write_text('\n'.join(scene)+'\n')
