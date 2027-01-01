"""Original layered sun catcher; generate PNGs and a glTF using only stdlib."""
import json
import math
from pathlib import Path
import struct
import zlib

out = Path(__file__).parent / 'assets'
size = 512

def chunk(tag, data):
    return struct.pack('>I', len(data)) + tag + data + struct.pack('>I', zlib.crc32(tag + data))

def paint(x, y):
    r = math.hypot(x, y)
    angle = math.atan2(y, x)
    sun = math.hypot(x, y-.24)
    ray = math.atan2(y-.24, x)
    crest = -.18 + .085 * math.sin(6*x+.4) + .04*math.sin(12*x)
    ridge = .36 - min(abs(x+.58)*1.12, abs(x-.68)*.94)
    # Perforated brass frame, solar disc, fine rays and wave filigree.
    rim = .92 < r < .97 or .855 < r < .87 or (.865 < r < .925 and abs(math.sin(24*angle)) < .15)
    disc = sun < .195 or .222 < sun < .24
    star = sun > .26 and abs(math.sin(ray*12)) < .12 and y > max(crest,ridge) and r < .86
    waves = abs(y-crest)<.014 or abs(y-crest+.39)<.012 or (y>crest and abs(y-ridge)<.012)
    frame = rim or (r < .86 and (star or disc or waves)) or (abs(x)<.05 and y<-.93)
    gold = (255,202,80,255 if frame else 0)
    if r > .86:
        return gold, (0,0,0,0), (0,0,0,0)
    sky = (255,98,62,215) if math.sin(12*ray)>0 else (255,155,69,185)
    if y<ridge:
        sky = (104,48,176,228) if x<0 else (168,40,122,225)
    if y<crest:
        sky = (32,66,167,210)
    sea = (16,240,222,188 if y>crest-.39 else 95) if y<crest else (75,16,126,75 if y<ridge else 0)
    return gold, sea, sky

layers = [bytearray() for _ in range(3)]
for j in range(size):
    for data in layers:
        data.append(0)
    for i in range(size):
        for data, color in zip(layers, paint((2*i+1)/size-1, 1-(2*j+1)/size)):
            data.extend(color)

buf = bytearray()
views, access, images, materials, parts = [], [], [], [], []

def store(rows, kind):
    start = len(buf)
    for row in rows:
        buf.extend(struct.pack('<'+'f'*len(row), *row))
    views.append(dict(buffer=0, byteOffset=start, byteLength=len(buf)-start))
    access.append(dict(bufferView=len(views)-1, componentType=5126, count=len(rows), type=kind,
                       min=list(map(min,zip(*rows))), max=list(map(max,zip(*rows)))))
    return len(access)-1

# Submit near glass before far glass. Flip one pane to exercise doubleSided.
for i, (name, data) in enumerate(zip(['brass','sea','dusk'], layers)):
    path = 'glass-'+name+'.png'
    head = struct.pack('>IIBBBBB',size,size,8,6,0,0,0)
    (out/path).write_bytes(b'\x89PNG\r\n\x1a\n'+chunk(b'IHDR',head)+chunk(b'IDAT',zlib.compress(data,9))+chunk(b'IEND',b''))
    images.append(dict(uri=path))
    xy = [(-1,-1),(1,-1),(1,1),(-1,-1),(1,1),(-1,1)]
    if i==1:
        xy.reverse()
    z = (1-i)*.035
    pos = store([(x,y+1,z) for x,y in xy], 'VEC3')
    uv = store([((x+1)/2,(1-y)/2) for x,y in xy], 'VEC2')
    parts.append(dict(attributes=dict(POSITION=pos,TEXCOORD_0=uv),material=i))
    pbr = dict(baseColorFactor=[1,1,1,1 if i==0 else .92],baseColorTexture=dict(index=i),
               metallicFactor=.65 if i==0 else 0,roughnessFactor=.32)
    materials.append(dict(name=name,alphaMode='MASK' if i==0 else 'BLEND',doubleSided=True,
                          pbrMetallicRoughness=pbr,emissiveTexture=dict(index=i),emissiveFactor=[.6]*3))

doc = dict(asset=dict(version='2.0'),scene=0,scenes=[dict(nodes=[0])],nodes=[dict(mesh=0)],
           meshes=[dict(primitives=parts)],materials=materials,images=images,
           textures=[dict(source=i) for i in range(3)],accessors=access,bufferViews=views,
           buffers=[dict(uri='glass.buf',byteLength=len(buf))])
(out/'glass.buf').write_bytes(buf)
(out/'glass.gltf').write_text(json.dumps(doc,indent=2)+'\n')
