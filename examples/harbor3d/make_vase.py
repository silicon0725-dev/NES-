"""Regenerate identical external glTF and packed GLB assets with Python 3."""
import json, math, struct, zlib
from pathlib import Path

out = Path(__file__).parent / 'assets'
pack = struct.pack

def chunk(tag, data):
    return pack('>I', len(data)) + tag + data + pack('>I', zlib.crc32(tag + data))

def pixel(x, y):
    wave = 6 * math.cos(math.tau * x / 32)
    if abs(y - 32 - wave) < 2 or abs(y - 32 + wave) < 2 or y in (14, 16, 48, 50):
        return bytes([245, 215, 155])
    return bytes([13, 100 + y, 146 + y])

rows = b''.join(bytes(1) + b''.join(pixel(x, y) for x in range(256)) for y in range(64))
png = bytes.fromhex('89504e470d0a1a0a') + chunk(b'IHDR', pack('>IIBBBBB',256,64,8,2,0,0,0)) + chunk(b'IDAT',zlib.compress(rows)) + chunk(b'IEND',b'')
profile = [(.43,0),(.48,.09),(.46,.15),(.72,.45),(.85,.8),(.83,1.06),(.72,1.29),(.4,1.54),(.31,1.7),(.32,1.95),(.43,2.04),(.43,2.11),(.34,2.11),(.25,1.96),(.22,1.66),(.01,1.5)]
buf = bytearray()
indices = [[], []]
for j,(r,y) in enumerate(profile):
    a,b = profile[max(0,j-1)],profile[min(j+1,len(profile)-1)]
    dr,dy = b[0]-a[0], b[1]-a[1]
    length = math.hypot(dr,dy)
    for i in range(49):
        t = math.tau*i/48
        c,s = math.cos(t),math.sin(t)
        buf.extend(pack('<8f',r*c,y,r*s,c*dy/length,-dr/length,s*dy/length,i/48,1-y/2.11))
        if j and i:
            k = j*49+i
            indices[int(j in (1,2,9,11,12))].extend([k-50,k-1,k,k-50,k,k-49])
views = [dict(buffer=0, byteLength=len(buf), byteStride=32)]
access = [dict(bufferView=0, byteOffset=i, componentType=5126,count=len(buf)//32,type=t) for i,t in [(0,'VEC3'),(12,'VEC3'),(24,'VEC2')]]
access[0].update(min=[-.85,0,-.85],max=[.85,2.11,.85])
prims = []
for i,ix in enumerate(indices):
    views.append(dict(buffer=0,byteOffset=len(buf),byteLength=len(ix)*2))
    buf.extend(pack('<%dH'%len(ix),*ix))
    access.append(dict(bufferView=i+1,componentType=5123,count=len(ix),type='SCALAR'))
    prims.append(dict(attributes=dict(POSITION=0,NORMAL=1,TEXCOORD_0=2),indices=i+3,material=i))
doc = dict(asset=dict(version='2.0'),scene=0,scenes=[dict(nodes=[0])],nodes=[dict(translation=[0,.25,0],children=[1]),dict(mesh=0,translation=[0,-.25,0],scale=[1,1.15,1])],meshes=[dict(primitives=prims)],bufferViews=views,accessors=access,buffers=[dict(uri='vase.buf',byteLength=len(buf))],images=[dict(uri='wave.png')],textures=[dict(source=0)],materials=[dict(pbrMetallicRoughness=m) for m in [dict(baseColorTexture=dict(index=0),metallicFactor=0,roughnessFactor=.23),dict(baseColorFactor=[1,.52,.1,1],metallicFactor=1,roughnessFactor=.29)]])
(out/'wave.png').write_bytes(png)
(out/'vase.buf').write_bytes(buf)
(out/'vase.gltf').write_text(json.dumps(doc,indent=2)+'\n')
doc['images']=[dict(bufferView=len(views),mimeType='image/png')]
views.append(dict(buffer=0,byteOffset=len(buf),byteLength=len(png)))
buf.extend(png)
doc['buffers']=[dict(byteLength=len(buf))]
buf.extend(bytes(-len(buf)%4))
j = json.dumps(doc).encode()
j += b' '*(-len(j)%4)
(out/'vase.glb').write_bytes(pack('<4sIII4s',b'glTF',2,28+len(j)+len(buf),len(j),b'JSON')+j+pack('<I4s',len(buf),b'BIN')+buf)
