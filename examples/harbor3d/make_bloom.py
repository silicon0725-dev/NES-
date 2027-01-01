"""Original articulated wind flowers. No external assets or packages."""
from math import sin, cos, pi, tau, hypot
from pathlib import Path
import struct
import json

out = Path(__file__).parent / 'assets'
buf = bytearray()
views, access, parts = [], [], []


def store(rows, kind, fmt='f', **extra):
    while len(buf) % 4:
        buf.append(0)
    start = len(buf)
    for row in rows:
        buf.extend(struct.pack('<' + fmt * len(row), *row))
    views.append(dict(buffer=0, byteOffset=start, byteLength=len(buf)-start))
    access.append(dict(bufferView=len(views)-1, componentType={'f':5126,'B':5121,'H':5123}[fmt],
                       type=kind, count=len(rows), **extra))
    return len(access)-1


pos, norm, indices = [], [], []


def grid(n, m, sample):
    start = len(pos)
    for i in range(n+1):
        for j in range(m):
            p, normal = sample(i/n, j*tau/m)
            pos.append(p)
            norm.append(tuple(x/hypot(*normal) for x in normal))
            if i < n:
                a = start + i*m + j
                b = start + i*m + (j+1)%m
                indices.extend([(a,), (a+m,), (b,), (b,), (a+m,), (b+m,)])


def oval(center, axes, angle=0):
    def sample(t, a):
        v = (cos(a)*sin(pi*t), -cos(pi*t), sin(a)*sin(pi*t))
        def rotate(x,y,z):
            return x*cos(angle)-y*sin(angle), x*sin(angle)+y*cos(angle), z
        q = rotate(*(x*r for x,r in zip(v,axes)))
        return tuple(x+y for x,y in zip(center,q)), rotate(*(x/r for x,r in zip(v,axes)))
    grid(10,16,sample)


def finish(mat):
    joints, weights = [], []
    for x,y,z in pos:
        h = min(3.,max(0.,(y-0.22)/0.53)) if mat == 0 else (3 if mat in (2,3,4) else 0)
        j = int(h)
        w = round((h-j)*255)
        joints.append((j,min(3,j+1),0,0))
        weights.append((255-w,w,0,0))
    attrs = dict(POSITION=store(pos,'VEC3', min=list(map(min,zip(*pos))),max=list(map(max,zip(*pos)))),
                 NORMAL=store(norm,'VEC3'),JOINTS_0=store(joints,'VEC4','B'),
                 WEIGHTS_0=store(weights,'VEC4','B',normalized=True))
    parts.append(dict(attributes=attrs,indices=store(indices,'SCALAR','H'),material=mat))
    pos.clear(); norm.clear(); indices.clear()


grid(40,16,lambda t,a: ((0.055*cos(a),2.04*t,0.055*sin(a)),(cos(a),0,sin(a))))
oval((-.22,.96,0),(.12,.35,.07),.91)
oval((.21,1.28,0),(.12,.33,.06),-.86)
finish(0)
oval((0,.07,0),(.44,.12,.44))
oval((0,.17,0),(.2,.14,.2))
finish(1)
for i in range(10):
    a = tau*i/10
    oval((-.355*sin(a),2.04+.355*cos(a),0),(.124,.28,.083),a)
finish(2)
oval((0,2.04,.075),(.245,.245,.137))
finish(3)
oval((0,2.04,.158),(.155,.155,.097))
finish(4)
ib = store([(1,0,0,0,0,1,0,0,0,0,1,0,0,-.53*i,0,1) for i in range(4)],'MAT4')
materials = [dict(pbrMetallicRoughness=dict(baseColorFactor=rgb+[1],metallicFactor=m,roughnessFactor=r))
             for rgb,m,r in [([.025,.39,.26],.35,.32),([.055,.12,.22],.6,.24),
                             ([1,.38,.045],.18,.29),([1,.68,.19],.8,.23),([.065,.032,.026],.3,.28)]]
nodes = [dict(mesh=0,skin=0)] + [dict(translation=[0,.53 if i else 0,0], **({'children':[i+2]} if i<3 else {})) for i in range(4)]
# Clip 0: sweeping rotation. Clip 1: elastic stem and stepped petals.
time = store([(i,) for i in range(5)], 'SCALAR', min=[0], max=[4])

def clip(name, tracks):
    channels, samplers = [], []
    for node, path, mode, rows in tracks:
        kind = 'VEC4' if path == 'rotation' else 'VEC3'
        channels.append(dict(sampler=len(samplers), target=dict(node=node, path=path)))
        samplers.append(dict(input=time, output=store(rows, kind), interpolation=mode))
    return dict(name=name, channels=channels, samplers=samplers)

def turn(angle):
    return (0, 0, sin(angle*pi/360), cos(angle*pi/360))

sweep = clip('Sway', [(i, 'rotation', 'LINEAR', [turn(a*d) for d in (0, 1, 0, -1, 0)])
                     for i,a in [(2, 19), (3, 16), (4, -12)]])
zero = (0, 0, 0)
spring = clip('Spring', [
    (3, 'translation', 'CUBICSPLINE', [v for h in (.53,.78,.53,.78,.53) for v in (zero,(0,h,0),zero)]),
    (4, 'scale', 'STEP', [(s,s,s) for s in (1,1.13,1,.92,1)]),
    (4, 'rotation', 'LINEAR', [turn(a) for a in (0,-32,0,32,0)])])
doc = dict(animations=[sweep,spring],asset=dict(version='2.0'),scene=0,scenes=[dict(nodes=[0,1])],nodes=nodes,
           skins=[dict(skeleton=1,joints=[1,2,3,4],inverseBindMatrices=ib)],
           meshes=[dict(primitives=parts)], materials=materials,accessors=access,bufferViews=views,
           buffers=[dict(uri='bloom.buf',byteLength=len(buf))])
(out/'bloom.buf').write_bytes(buf)
(out/'bloom.gltf').write_text(json.dumps(doc,indent=2)+'\n')
