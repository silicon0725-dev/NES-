"""Build a gilded, fluted version of the vase using only Python's stdlib."""
import json
import math
import struct
import zlib
from pathlib import Path

out = Path(__file__).parent / 'assets'
doc = json.loads((out / 'vase.gltf').read_text())


def chunk(name, data):
    return struct.pack('>I', len(data)) + name + data + struct.pack('>I', zlib.crc32(name + data))


def paint(x, y):
    angle = math.tau * x / 256
    wave = math.cos(angle * 8) * 6
    gold = min(abs(y - 32 - wave), abs(y - 32 + wave)) < 2 or y in (14, 16, 48, 50)
    groove = math.sin(angle * 24)
    orm = (255, 55, 255) if gold else (int(188 + 65 * groove), 108, 12)
    nx = 0 if gold else 0.58 * math.cos(angle * 24)
    normal = (round(127.5 * (1 + nx)), 128, round(127.5 * (1 + math.sqrt(1 - nx * nx))))
    glow = (255, 192, 96) if gold else (0, 0, 0)
    return orm, normal, glow


for i, name in enumerate(['orm.png', 'flutes.png', 'inlay.png']):
    rows = b''.join(bytes(1) + b''.join(bytes(paint(x, y)[i]) for x in range(256)) for y in range(64))
    header = struct.pack('>IIBBBBB', 256, 64, 8, 2, 0, 0, 0)
    png = bytes.fromhex('89504e470d0a1a0a') + chunk(b'IHDR', header) + chunk(b'IDAT', zlib.compress(rows)) + chunk(b'IEND', b'')
    (out / name).write_bytes(png)
    doc['images'].append(dict(uri=name))
    doc['textures'].append(dict(source=i + 1))

mat = doc['materials'][0]
mat['pbrMetallicRoughness'].update(metallicFactor=1, roughnessFactor=1, metallicRoughnessTexture=dict(index=1))
mat.update(normalTexture=dict(index=2, scale=0.8), occlusionTexture=dict(index=1, strength=0.85),
           emissiveTexture=dict(index=3), emissiveFactor=[0.9, 0.6, 0.3])
(out / 'relief.gltf').write_text(json.dumps(doc, indent=2) + '\n')
