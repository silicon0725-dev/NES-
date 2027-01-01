"""Two copies of one mesh and image, with different glTF sampler states."""
from pathlib import Path
import copy
import json
import math
import struct
import zlib

out = Path(__file__).parent / 'assets'
width, height = 2048, 1024


def chunk(name, data):
    return struct.pack('>I', len(data)) + name + data + struct.pack('>I', zlib.crc32(name + data))


def pixel(x, y):
    # Repeat one 128px panel. Fine woven stripes intentionally exceed screen Nyquist.
    angle = math.tau * x / 128
    edge = abs(abs(y - 512) - 93 * (1 + math.cos(angle)))
    if edge < 9 or min(abs(y - k) for k in (221, 245, 779, 803)) < 6:
        return bytes((255, 208, 114))
    if edge < 15 or abs(y - 512) > 270:
        return bytes((18, 49, 91))
    if ((x + y) // 2) % 2:
        return bytes((17, 70, 123))
    return bytes((109, 220, 213))


rows = b''.join(bytes(1) + b''.join(pixel(x, y) for x in range(128)) * 16 for y in range(height))
header = struct.pack('>IIBBBBB', width, height, 8, 2, 0, 0, 0)
png = bytes.fromhex('89504e470d0a1a0a') + chunk(b'IHDR', header) + chunk(b'IDAT', zlib.compress(rows)) + chunk(b'IEND', b'')
(out / 'weave.png').write_bytes(png)
doc = json.loads((out / 'vase.gltf').read_text())
doc['images'] = [dict(uri='weave.png')]
doc['samplers'] = [dict(magFilter=9728, minFilter=9728), dict(magFilter=9729, minFilter=9987)]
doc['textures'] = [dict(source=0, sampler=i) for i in range(2)]
mat = copy.deepcopy(doc['materials'][0])
mat['pbrMetallicRoughness']['baseColorTexture']['index'] = 1
doc['materials'].append(mat)
mesh = copy.deepcopy(doc['meshes'][0])
mesh['primitives'][0]['material'] = 2
doc['meshes'].append(mesh)
doc['nodes'] = [dict(mesh=i, translation=[x, 0, 0], scale=[1, 1.15, 1]) for i, x in enumerate([-1.03, 1.03])]
doc['scenes'] = [dict(nodes=[0, 1])]
(out / 'sampler.gltf').write_text(json.dumps(doc, indent=2) + '\n')
