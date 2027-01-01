//! Bounded glTF 2.0 importer. No dependencies or network access.
use super::{
    demo::Mesh,
    raster::{Face, V},
};
use nes_render_wgpu::mesh3d::{
    Address3D, AlphaMode, PbrMaps, Sampler3D, SurfaceMap, Texture3DInput,
};
use nes_scene::Material3D;
use std::{
    path::{Path, PathBuf},
    rc::Rc,
};

#[path = "animation.rs"]
mod animation;
#[path = "skin.rs"]
mod skin;
pub(crate) use animation::Player;
pub(crate) use skin::{Bend, Skin};
#[derive(Debug, Clone, PartialEq)]
enum J {
    Null,
    B(bool),
    N(f64),
    S(String),
    A(Vec<J>),
    O(Vec<(String, J)>),
}
struct Parser<'a> {
    b: &'a [u8],
    i: usize,
    depth: u8,
}
impl Parser<'_> {
    fn ws(&mut self) {
        while self.b.get(self.i).is_some_and(u8::is_ascii_whitespace) {
            self.i += 1
        }
    }
    fn hex(&mut self) -> Result<u16, String> {
        let b = self.b.get(self.i..self.i + 4).ok_or("short escape")?;
        self.i += 4;
        if !b.iter().all(u8::is_ascii_hexdigit) {
            return Err("bad escape".into());
        }
        u16::from_str_radix(std::str::from_utf8(b).unwrap(), 16).map_err(|_| "bad escape".into())
    }
    fn string(&mut self) -> Result<String, String> {
        self.i += 1;
        let mut buf = Vec::new();
        loop {
            let c = *self.b.get(self.i).ok_or("short string")?;
            self.i += 1;
            match c {
                34 => return String::from_utf8(buf).map_err(|_| "invalid UTF8".into()),
                0..=31 => return Err("control character".into()),
                92 => {
                    let e = *self.b.get(self.i).ok_or("missing escape")?;
                    self.i += 1;
                    match e {
                        34 | 47 | 92 => buf.push(e),
                        b'b' => buf.push(8),
                        b'f' => buf.push(12),
                        b'n' => buf.push(10),
                        b'r' => buf.push(13),
                        b't' => buf.push(9),
                        b'u' => {
                            let hi = self.hex()?;
                            let mut units = vec![hi];
                            if (0xd800..=0xdbff).contains(&hi) {
                                if !self.b[self.i..].starts_with(br"\u") {
                                    return Err("missing low surrogate".into());
                                }
                                self.i += 2;
                                units.push(self.hex()?)
                            }
                            buf.extend(
                                String::from_utf16(&units)
                                    .map_err(|_| "bad surrogate")?
                                    .bytes(),
                            )
                        }
                        _ => return Err("bad escape".into()),
                    }
                }
                _ => buf.push(c),
            }
        }
    }
    fn value(&mut self) -> Result<J, String> {
        self.ws();
        if self.depth >= 64 {
            return Err("JSON nesting limit".into());
        }
        self.depth += 1;
        let r = match self
            .b
            .get(self.i)
            .copied()
            .ok_or("unexpected end of JSON")?
        {
            b'n' if self.b.get(self.i..self.i + 4) == Some(&b"null"[..]) => {
                self.i += 4;
                Ok(J::Null)
            }
            b't' if self.b.get(self.i..self.i + 4) == Some(&b"true"[..]) => {
                self.i += 4;
                Ok(J::B(true))
            }
            b'f' if self.b.get(self.i..self.i + 5) == Some(&b"false"[..]) => {
                self.i += 5;
                Ok(J::B(false))
            }
            b'"' => self.string().map(J::S),
            b'[' => {
                self.i += 1;
                let mut a = Vec::new();
                self.ws();
                if self.b.get(self.i) == Some(&b']') {
                    self.i += 1;
                    Ok(J::A(a))
                } else {
                    loop {
                        if a.len() > 1_000_000 {
                            return Err("JSON array too large".into());
                        }
                        a.push(self.value()?);
                        self.ws();
                        match self.b.get(self.i) {
                            Some(b',') => self.i += 1,
                            Some(b']') => {
                                self.i += 1;
                                break Ok(J::A(a));
                            }
                            _ => break Err("expected comma or ]".into()),
                        }
                    }
                }
            }
            b'{' => {
                self.i += 1;
                let mut o = Vec::new();
                self.ws();
                if self.b.get(self.i) == Some(&b'}') {
                    self.i += 1;
                    Ok(J::O(o))
                } else {
                    loop {
                        self.ws();
                        if self.b.get(self.i) != Some(&b'"') {
                            break Err("expected object key".into());
                        }
                        let k = self.string()?;
                        if o.len() >= 512 {
                            return Err("object too large".into());
                        }
                        if o.iter().any(|(x, _)| x == &k) {
                            return Err(format!("duplicate JSON key {k}"));
                        }
                        self.ws();
                        if self.b.get(self.i) != Some(&b':') {
                            break Err("expected colon".into());
                        }
                        self.i += 1;
                        let v = self.value()?;
                        o.push((k, v));
                        self.ws();
                        match self.b.get(self.i) {
                            Some(b',') => self.i += 1,
                            Some(b'}') => {
                                self.i += 1;
                                break Ok(J::O(o));
                            }
                            _ => break Err("expected comma or }".into()),
                        }
                    }
                }
            }
            b'-' | b'0'..=b'9' => {
                let start = self.i;
                while self
                    .b
                    .get(self.i)
                    .is_some_and(|c| matches!(c, b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9'))
                {
                    self.i += 1
                }
                let s = std::str::from_utf8(&self.b[start..self.i]).map_err(|_| "bad number")?;
                let mantissa = s.trim_start_matches('-').split(['e', 'E']).next().unwrap();
                if mantissa.starts_with('.')
                    || mantissa.ends_with('.')
                    || mantissa.starts_with('0')
                        && mantissa.as_bytes().get(1).is_some_and(u8::is_ascii_digit)
                {
                    return Err("bad number".into());
                }
                let n = s.parse::<f64>().map_err(|_| "bad number")?;
                if !n.is_finite() {
                    Err("non-finite JSON number".into())
                } else {
                    Ok(J::N(n))
                }
            }
            _ => Err("invalid JSON value".into()),
        };
        self.depth -= 1;
        r
    }
}
fn parse_json(b: &[u8]) -> Result<J, String> {
    let mut p = Parser { b, i: 0, depth: 0 };
    let j = p.value()?;
    p.ws();
    if p.i != b.len() {
        return Err("trailing JSON bytes".into());
    }
    Ok(j)
}
impl J {
    fn get(&self, k: &str) -> Option<&J> {
        if let J::O(o) = self {
            o.iter().find(|(n, _)| n == k).map(|x| &x.1)
        } else {
            None
        }
    }
    fn arr(&self) -> Result<&[J], String> {
        if let J::A(a) = self {
            Ok(a)
        } else {
            Err("expected array".into())
        }
    }
    fn num(&self) -> Result<usize, String> {
        if let J::N(n) = self {
            if *n >= 0. && n.fract() == 0. && *n <= usize::MAX as f64 {
                Ok(*n as usize)
            } else {
                Err("expected nonnegative integer".into())
            }
        } else {
            Err("expected number".into())
        }
    }
    fn f32(&self) -> Result<f32, String> {
        if let J::N(n) = self {
            let x = *n as f32;
            if x.is_finite() {
                Ok(x)
            } else {
                Err("number outside f32".into())
            }
        } else {
            Err("expected number".into())
        }
    }
    fn str(&self) -> Result<&str, String> {
        if let J::S(s) = self {
            Ok(s)
        } else {
            Err("expected string".into())
        }
    }
    fn index<'a>(&self, a: &'a [J]) -> Result<&'a J, String> {
        a.get(self.num()?)
            .ok_or_else(|| "index out of range".into())
    }
}
fn field<'a>(j: &'a J, k: &str) -> Result<&'a J, String> {
    j.get(k).ok_or_else(|| format!("missing {k}"))
}
fn number(j: &J, k: &str) -> Result<usize, String> {
    field(j, k)?.num()
}
fn vec3(j: &J) -> Result<V, String> {
    let a = j.arr()?;
    if a.len() != 3 {
        return Err("expected vec3".into());
    }
    Ok(V(a[0].f32()?, a[1].f32()?, a[2].f32()?))
}
#[derive(Clone, Copy)]
struct X {
    r: [[f32; 3]; 3],
    t: V,
}
impl X {
    fn id() -> Self {
        Self {
            r: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            t: V(0., 0., 0.),
        }
    }
    fn point(self, p: V) -> V {
        let [a, b, c] = self.r.map(|[x, y, z]| V(x, y, z));
        self.t + a * p.0 + b * p.1 + c * p.2
    }
    fn then(self, b: Self) -> Self {
        Self {
            r: std::array::from_fn(|i| {
                std::array::from_fn(|j| {
                    self.r[0][j] * b.r[i][0] + self.r[1][j] * b.r[i][1] + self.r[2][j] * b.r[i][2]
                })
            }),
            t: self.point(b.t),
        }
    }
}
fn local(n: &J) -> Result<X, String> {
    if let Some(m) = n.get("matrix") {
        if ["translation", "scale", "rotation"]
            .iter()
            .any(|k| n.get(k).is_some())
        {
            return Err("matrix conflicts with TRS".into());
        }
        let a = m.arr()?;
        if a.len() != 16 {
            return Err("matrix must have 16 values".into());
        }
        let v = a.iter().map(J::f32).collect::<Result<Vec<_>, _>>()?;
        if v[3] != 0. || v[7] != 0. || v[11] != 0. || v[15] != 1. {
            return Err("perspective node matrix unsupported".into());
        }
        return Ok(X {
            r: [[v[0], v[1], v[2]], [v[4], v[5], v[6]], [v[8], v[9], v[10]]],
            t: V(v[12], v[13], v[14]),
        });
    }
    Ok(compose(rest(n)?))
}
type Pose = [[f32; 4]; 3];
fn rest(n: &J) -> Result<Pose, String> {
    let tr = n
        .get("translation")
        .map(vec3)
        .transpose()?
        .unwrap_or(V(0., 0., 0.));
    let s = n
        .get("scale")
        .map(vec3)
        .transpose()?
        .unwrap_or(V(1., 1., 1.));
    let q = if let Some(q) = n.get("rotation") {
        let a = q.arr()?;
        if a.len() != 4 {
            return Err("rotation must be quaternion".into());
        }
        let v = a.iter().map(J::f32).collect::<Result<Vec<_>, _>>()?;
        let len = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        if (len - 1.).abs() > 1e-3 {
            return Err("rotation quaternion must be normalized".into());
        }
        [v[0] / len, v[1] / len, v[2] / len, v[3] / len]
    } else {
        [0., 0., 0., 1.]
    };
    Ok([[tr.0, tr.1, tr.2, 0.], q, [s.0, s.1, s.2, 0.]])
}
fn compose([[tx, ty, tz, _], [x, y, z, w], s]: Pose) -> X {
    let r = [
        [
            1. - 2. * (y * y + z * z),
            2. * (x * y - z * w),
            2. * (x * z + y * w),
        ],
        [
            2. * (x * y + z * w),
            1. - 2. * (x * x + z * z),
            2. * (y * z - x * w),
        ],
        [
            2. * (x * z - y * w),
            2. * (y * z + x * w),
            1. - 2. * (x * x + y * y),
        ],
    ];
    X {
        r: std::array::from_fn(|i| std::array::from_fn(|j| r[j][i] * s[i])),
        t: V(tx, ty, tz),
    }
}
#[derive(Clone)]
struct View {
    buffer: usize,
    off: usize,
    len: usize,
    stride: usize,
}
#[derive(Clone)]
struct Acc {
    normalized: bool,
    view: usize,
    off: usize,
    count: usize,
    comp: usize,
    ty: String,
}
fn le_u32(b: &[u8], p: usize) -> Result<u32, String> {
    Ok(u32::from_le_bytes(
        b.get(p..p + 4).ok_or("truncated GLB")?.try_into().unwrap(),
    ))
}
fn safe_file(base: &Path, uri: &str) -> Result<PathBuf, String> {
    if uri.contains(':') || uri.starts_with('/') || uri.contains(char::from(92)) {
        return Err("only relative local asset URIs are supported".into());
    }
    let p = base
        .join(uri)
        .canonicalize()
        .map_err(|e| format!("{uri}: {e}"))?;
    if !p.starts_with(base) || !p.is_file() {
        return Err("asset URI escapes scene directory or is not a file".into());
    }
    Ok(p)
}
fn read_limited(p: &Path, limit: usize) -> Result<Vec<u8>, String> {
    let m = std::fs::metadata(p).map_err(|e| e.to_string())?;
    if m.len() > limit as u64 {
        return Err("glTF resource exceeds size limit".into());
    }
    std::fs::read(p).map_err(|e| e.to_string())
}

#[derive(Clone)]
struct Mat {
    value: Material3D,
    texture: Rc<Texture3DInput>,
    detail: Rc<PbrMaps>,
    needs_uv: bool,
}
fn sampler(j: &J) -> Result<Sampler3D, String> {
    let mode = |name| -> Result<Address3D, String> {
        match j.get(name).map(J::num).transpose()?.unwrap_or(10497) {
            10497 => Ok(Address3D::Repeat),
            33071 => Ok(Address3D::Clamp),
            33648 => Ok(Address3D::Mirror),
            _ => Err("invalid glTF wrap mode".into()),
        }
    };
    let mag_linear = match j.get("magFilter").map(J::num).transpose()?.unwrap_or(9729) {
        9728 => false,
        9729 => true,
        _ => return Err("invalid magFilter".into()),
    };
    let (min_linear, mip_linear) = match j.get("minFilter").map(J::num).transpose()?.unwrap_or(9987)
    {
        9728 => (false, None),
        9729 => (true, None),
        9984 => (false, Some(false)),
        9985 => (true, Some(false)),
        9986 => (false, Some(true)),
        9987 => (true, Some(true)),
        _ => return Err("invalid minFilter".into()),
    };
    Ok(Sampler3D {
        address: [mode("wrapS")?, mode("wrapT")?],
        min_linear,
        mag_linear,
        mip_linear,
    })
}
fn material(
    j: &J,
    images: &[Rc<Texture3DInput>],
    textures: &[J],
    states: &[Sampler3D],
    white: &Rc<Texture3DInput>,
) -> Result<Mat, String> {
    let double_sided = match j.get("doubleSided") {
        None => false,
        Some(J::B(b)) => *b,
        _ => return Err("invalid doubleSided".into()),
    };
    let cutoff = j.get("alphaCutoff").map(J::f32).transpose()?.unwrap_or(0.5);
    if cutoff < 0. {
        return Err("negative alphaCutoff".into());
    }
    let mut factor = 1.;
    if j.get("extensions").is_some() {
        return Err("glTF material extensions unsupported".into());
    }
    let p = j.get("pbrMetallicRoughness");
    let base = if let Some(p) = p {
        if let Some(x) = p.get("baseColorFactor") {
            let a = x.arr()?;
            if a.len() != 4 {
                return Err("baseColorFactor must have four values".into());
            }
            factor = a[3].f32()?;
            if !(0. ..=1.).contains(&factor) {
                return Err("invalid baseColorFactor alpha".into());
            }
            a[..3].iter().map(J::f32).collect::<Result<Vec<_>, _>>()?
        } else {
            vec![1.; 3]
        }
    } else {
        vec![1.; 3]
    };
    if base.iter().any(|x| !(0. ..=1.).contains(x)) {
        return Err("baseColorFactor outside 0..1".into());
    }
    let srgb = |x: f32| {
        if x <= 0.0031308 {
            x * 12.92
        } else {
            1.055 * x.powf(1. / 2.4) - 0.055
        }
    };
    let color = base
        .iter()
        .map(|x| (srgb(*x) * 255.).round() as u8)
        .collect::<Vec<_>>();
    let metal = p
        .and_then(|x| x.get("metallicFactor"))
        .map(J::f32)
        .transpose()?
        .unwrap_or(1.);
    let rough = p
        .and_then(|x| x.get("roughnessFactor"))
        .map(J::f32)
        .transpose()?
        .unwrap_or(1.);
    if !(0. ..=1.).contains(&metal) || !(0. ..=1.).contains(&rough) {
        return Err("PBR factor outside 0..1".into());
    }
    let mut samplers = [Sampler3D::TRILINEAR; 5];
    let mut lookup =
        |slot: usize, info: Option<&J>| -> Result<Option<Rc<Texture3DInput>>, String> {
            let Some(i) = info else { return Ok(None) };
            if i.get("texCoord").map(J::num).transpose()?.unwrap_or(0) != 0
                || i.get("extensions").is_some()
            {
                return Err("only TEXCOORD_0 supported".into());
            }
            let ti = number(i, "index")?;
            let t = textures.get(ti).ok_or("texture index out of range")?;
            if let Some(i) = t.get("sampler") {
                samplers[slot] = *states.get(i.num()?).ok_or("sampler index out of range")?;
            }
            let src = number(t, "source")?;
            Ok(Some(
                images.get(src).ok_or("image index out of range")?.clone(),
            ))
        };
    let tex = lookup(0, p.and_then(|x| x.get("baseColorTexture")))?;
    let normal = j.get("normalTexture");
    let ao = j.get("occlusionTexture");
    let maps = [
        lookup(1, p.and_then(|x| x.get("metallicRoughnessTexture")))?,
        lookup(2, ao)?,
        lookup(3, normal)?,
        lookup(4, j.get("emissiveTexture"))?,
    ];
    let normal_scale = normal
        .and_then(|x| x.get("scale"))
        .map(J::f32)
        .transpose()?
        .unwrap_or(1.);
    let strength = ao
        .and_then(|x| x.get("strength"))
        .map(J::f32)
        .transpose()?
        .unwrap_or(1.);
    let V(r, g, b) = j
        .get("emissiveFactor")
        .map(vec3)
        .transpose()?
        .unwrap_or(V(0., 0., 0.));
    let emission = [r, g, b];
    if [r, g, b, strength].iter().any(|x| !(0. ..=1.).contains(x)) {
        return Err("emissiveFactor or occlusion strength outside 0..1".into());
    }
    let has_maps = maps.iter().any(Option::is_some);
    let needs_uv = tex.is_some() || has_maps;
    let alpha = match j
        .get("alphaMode")
        .map(J::str)
        .transpose()?
        .unwrap_or("OPAQUE")
    {
        "OPAQUE" => AlphaMode::Opaque,
        "MASK" => AlphaMode::Mask { factor, cutoff },
        "BLEND" => AlphaMode::Blend(factor),
        _ => return Err("invalid alphaMode".into()),
    };
    let detail = Rc::new(PbrMaps {
        alpha,
        double_sided,
        samplers,
        maps,
        normal_scale,
        strength,
        emission,
    });
    Ok(Mat {
        detail,
        needs_uv,
        value: Material3D {
            base_color: [color[0], color[1], color[2]],
            unlit: false,
            pbr: true,
            emission: 0.,
            metallic: metal,
            roughness: rough,
        },
        texture: tex.unwrap_or_else(|| white.clone()),
    })
}

/// Rigid triangles are baked; skinned triangles stay in bind space.
pub fn load(path: &Path, asset_root: &Path) -> Result<(Mesh, Option<Skin>), String> {
    let path = path.canonicalize().map_err(|e| e.to_string())?;
    let root = asset_root.canonicalize().map_err(|e| e.to_string())?;
    if !path.starts_with(&root) {
        return Err("glTF must be inside asset directory".into());
    }
    let raw = read_limited(&path, 16 * 1024 * 1024)?;
    import(raw, path.parent().unwrap())
}
#[cfg(test)]
fn decode(raw: Vec<u8>, base: &Path) -> Result<Mesh, String> {
    import(raw, base).map(|v| v.0)
}
fn import(raw: Vec<u8>, base: &Path) -> Result<(Mesh, Option<Skin>), String> {
    let (json, glb_bin) = if raw.starts_with(b"glTF") {
        if raw.len() < 20 || le_u32(&raw, 4)? != 2 || le_u32(&raw, 8)? as usize != raw.len() {
            return Err("invalid GLB 2.0 header/length".into());
        }
        let mut p = 12;
        let mut doc = None;
        let mut bin = None;
        while p < raw.len() {
            if p + 8 > raw.len() {
                return Err("truncated GLB chunk".into());
            }
            let len = le_u32(&raw, p)? as usize;
            let ty = le_u32(&raw, p + 4)?;
            p += 8;
            if !len.is_multiple_of(4) || p.checked_add(len).is_none_or(|e| e > raw.len()) {
                return Err("invalid GLB chunk length".into());
            }
            let bytes = &raw[p..p + len];
            match ty {
                0x4e4f534a if doc.is_none() => doc = Some(bytes),
                0x004e4942 if doc.is_some() && bin.is_none() => bin = Some(bytes),
                _ => return Err("unknown or duplicate GLB chunk".into()),
            }
            p += len
        }
        let j = parse_json(doc.ok_or("GLB JSON chunk missing")?)?;
        (j, bin)
    } else {
        (parse_json(&raw)?, None)
    };
    if field(&json, "asset")?
        .get("version")
        .and_then(|x| x.str().ok())
        != Some("2.0")
    {
        return Err("only glTF 2.0 supported".into());
    }

    if json
        .get("extensionsRequired")
        .is_some_and(|x| x.arr().is_ok_and(|a| !a.is_empty()))
    {
        return Err("required glTF extensions unsupported".into());
    }
    let mut budget = 64 * 1024 * 1024usize;
    let mut buffers = Vec::<Vec<u8>>::new();
    for (i, b) in json
        .get("buffers")
        .map(J::arr)
        .transpose()?
        .unwrap_or(&[])
        .iter()
        .enumerate()
    {
        let len = number(b, "byteLength")?;
        budget = budget.checked_sub(len).ok_or("total buffer limit")?;
        if len == 0 || i >= 128 {
            return Err("invalid buffer count or length".into());
        }
        let bytes = if let Some(uri) = b.get("uri") {
            let uri = uri.str()?;
            if uri.starts_with("data:") {
                return Err("data URI buffers unsupported".into());
            }
            read_limited(&safe_file(base, uri)?, len)?
        } else if i == 0 {
            glb_bin.ok_or("GLB BIN chunk missing")?.to_vec()
        } else {
            return Err("only first GLB buffer may omit URI".into());
        };
        if bytes.len() < len {
            return Err("buffer shorter than byteLength".into());
        }
        buffers.push(bytes[..len].to_vec())
    }
    let views = json
        .get("bufferViews")
        .map(J::arr)
        .transpose()?
        .unwrap_or(&[])
        .iter()
        .map(|v| {
            let bi = number(v, "buffer")?;
            let off = v.get("byteOffset").map(J::num).transpose()?.unwrap_or(0);
            let len = number(v, "byteLength")?;
            let stride = v.get("byteStride").map(J::num).transpose()?.unwrap_or(0);
            let data = buffers.get(bi).ok_or("buffer index out of range")?;
            if off.checked_add(len).is_none_or(|end| end > data.len())
                || stride > 252
                || stride != 0 && stride % 4 != 0
            {
                return Err("bufferView bounds/stride invalid".into());
            }
            Ok(View {
                buffer: bi,
                off,
                len,
                stride,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let access = json
        .get("accessors")
        .map(J::arr)
        .transpose()?
        .unwrap_or(&[])
        .iter()
        .map(|a| {
            if a.get("sparse").is_some() {
                return Err("sparse accessors unsupported".into());
            }
            Ok(Acc {
                normalized: match a.get("normalized") {
                    None => false,
                    Some(J::B(b)) => *b,
                    _ => return Err("invalid normalized flag".into()),
                },
                view: number(a, "bufferView")?,
                off: a.get("byteOffset").map(J::num).transpose()?.unwrap_or(0),
                count: number(a, "count")?,
                comp: number(a, "componentType")?,
                ty: field(a, "type")?.str()?.to_owned(),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let nodes = json.get("nodes").map(J::arr).transpose()?.unwrap_or(&[]);
    let meshes = json.get("meshes").map(J::arr).transpose()?.unwrap_or(&[]);
    let texture_desc = json.get("textures").map(J::arr).transpose()?.unwrap_or(&[]);
    let states = json
        .get("samplers")
        .map(J::arr)
        .transpose()?
        .unwrap_or(&[])
        .iter()
        .map(sampler)
        .collect::<Result<Vec<_>, _>>()?;
    let mut decoded = 0usize;
    let mut images = Vec::new();
    for im in json.get("images").map(J::arr).transpose()?.unwrap_or(&[]) {
        if images.len() >= 64 {
            return Err("texture limit".into());
        }
        let external;
        let bytes = if let Some(i) = im.get("bufferView") {
            let v = views.get(i.num()?).ok_or("bad image view")?;
            &buffers[v.buffer][v.off..v.off + v.len]
        } else {
            external = read_limited(&safe_file(base, field(im, "uri")?.str()?)?, 4 * 1024 * 1024)?;
            &external[..]
        };
        if bytes.len() > 4194304
            || !(bytes.starts_with(b"\x89PNG\r\n\x1a\n") || bytes.starts_with(&[255, 216, 255]))
        {
            return Err("expected PNG/JPEG up to 4 MiB".into());
        }
        let image = nes_media::decode_image(bytes).map_err(|e| e.to_string())?;
        decoded += image.rgba.len();
        if image.width.max(image.height) > 2048 || decoded > 128 * 1024 * 1024 {
            return Err("glTF images exceed 2048x2048 or 128 MiB total".into());
        }
        images.push(Rc::new(Texture3DInput {
            width: image.width,
            height: image.height,
            rgba: image.rgba,
        }))
    }
    let white = Rc::new(Texture3DInput {
        width: 1,
        height: 1,
        rgba: vec![255; 4],
    });
    let default_mat = material(&J::Null, &[], &[], &[], &white)?;
    let mats = json
        .get("materials")
        .map(J::arr)
        .transpose()?
        .unwrap_or(&[])
        .iter()
        .map(|m| material(m, &images, texture_desc, &states, &white))
        .collect::<Result<Vec<_>, _>>()?;
    let scene_index = json.get("scene").map(J::num).transpose()?.unwrap_or(0);
    let scenes = json
        .get("scenes")
        .map(J::arr)
        .transpose()?
        .ok_or("glTF scenes missing")?;
    let roots = field(
        scenes
            .get(scene_index)
            .ok_or("default scene out of range")?,
        "nodes",
    )?
    .arr()?;
    let data = skin::Data {
        access: &access,
        views: &views,
        buffers: &buffers,
    };
    let mut skin = Skin::read(&json, nodes, roots, &data)?;
    let mut out = Mesh::default();
    let mut visited = std::collections::HashSet::new();
    let mut pending = Vec::new();
    for root in roots.iter().rev() {
        pending.push((root.num()?, X::id()))
    }
    while let Some((id, parent)) = pending.pop() {
        if !visited.insert(id) {
            return Err("cycle or repeated node".into());
        }
        let n = nodes.get(id).ok_or("node index out of range")?;
        let skinned = n.get("skin").is_some();
        if skinned && skin.is_none() {
            return Err("missing skin".into());
        }
        let node_world = parent.then(local(n)?);
        let world = if skinned { X::id() } else { node_world };
        let [a, b, c] = world.r;
        let [u, v, w] = world.r.map(|[x, y, z]| V(x, y, z));
        let V(x, y, z) = u.cross(v);
        let det = x * w.0 + y * w.1 + z * w.2;
        if !det.is_finite() || det.abs() < 1e-12 {
            return Err("singular node transform".into());
        }
        if let Some(mi) = n.get("mesh") {
            let m = mi.index(meshes)?;
            if let Some(x) = m.get("weights") {
                if !x.arr()?.is_empty() {
                    return Err("morph targets unsupported".into());
                }
            }
            for prim in field(m, "primitives")?.arr()? {
                if prim.get("targets").is_some() {
                    return Err("morph targets unsupported".into());
                }
                if prim.get("mode").map(J::num).transpose()?.unwrap_or(4) != 4 {
                    return Err("only TRIANGLES glTF primitives supported".into());
                }
                let attrs = field(prim, "attributes")?;
                if !skinned && (attrs.get("JOINTS_0").is_some() || attrs.get("WEIGHTS_0").is_some())
                {
                    return Err("joint attributes need a skin".into());
                }
                for key in ["JOINTS_1", "WEIGHTS_1", "COLOR_0"] {
                    if attrs.get(key).is_some() {
                        return Err(format!("{key} unsupported"));
                    }
                }
                let attr = |key| accessor(attrs, key, &access, &views, &buffers);
                let pos = attr("POSITION")?;
                let weights = if skinned {
                    Some(skin.as_ref().unwrap().influences(&data, attrs, pos.len())?)
                } else {
                    None
                };
                let normals = attrs.get("NORMAL").map(|_| attr("NORMAL")).transpose()?;
                let uv = attrs
                    .get("TEXCOORD_0")
                    .map(|_| attr("TEXCOORD_0"))
                    .transpose()?;
                if let Some(a) = &normals {
                    if a.len() != pos.len() {
                        return Err("normal count mismatch".into());
                    }
                }
                if let Some(a) = &uv {
                    if a.len() != pos.len() {
                        return Err("UV count mismatch".into());
                    }
                }
                let inds = if let Some(i) = prim.get("indices") {
                    indices(i.num()?, &access, &views, &buffers)?
                } else {
                    (0..pos.len() as u32).collect()
                };
                if inds.len() % 3 != 0 {
                    return Err("triangle index count not divisible by three".into());
                }
                let mat = prim
                    .get("material")
                    .map(J::num)
                    .transpose()?
                    .map(|i| mats.get(i).ok_or("material index out of range"))
                    .transpose()?
                    .unwrap_or(&default_mat);
                let start = out.0.len();
                for tri in inds.as_chunks::<3>().0 {
                    if tri.iter().any(|i| *i as usize >= pos.len()) {
                        return Err("mesh index out of range".into());
                    }
                    let mut ix = [tri[0], tri[1], tri[2]].map(|i| i as usize);
                    if det < 0. {
                        ix.swap(1, 2)
                    }
                    let points = ix.map(|i| world.point(pos[i]));
                    let ns = normals.as_ref().map(|ns| {
                        super::studio::transform_normals(
                            [a, b, c, [0.; 3]],
                            ix.map(|i| ns[i] * det.signum()),
                        )
                    });
                    let uv = if mat.needs_uv {
                        let coords = uv.as_ref().ok_or("texture requires TEXCOORD_0")?;
                        ix.map(|i| [coords[i].0, coords[i].1])
                    } else {
                        [[0.; 2]; 3]
                    };
                    if uv
                        .iter()
                        .flatten()
                        .any(|x| !x.is_finite() || x.abs() > 65536.)
                    {
                        return Err("UV exceeds sampling range".into());
                    }
                    let map = Some(SurfaceMap {
                        texture: mat.texture.clone(),
                        uv,
                        detail: Some(mat.detail.clone()),
                    });
                    let m = mat.value;
                    let mut face = Face::new(points, m.base_color, map);
                    face.3.pbr = Some([m.metallic, m.roughness]);
                    face.4 = ns;
                    if let Some(w) = &weights {
                        skin.as_mut()
                            .unwrap()
                            .faces
                            .insert(out.0.len(), ix.map(|i| w[i]));
                    }
                    out.0.push(face);
                    if out.0.len() > 500_000 {
                        return Err("triangle limit".into());
                    }
                }
                if out.0.len() == start {
                    return Err("empty glTF primitive".into());
                }
            }
        }
        if let Some(ch) = n.get("children") {
            for c in ch.arr()?.iter().rev() {
                pending.push((c.num()?, node_world))
            }
        }
    }
    if out.0.is_empty() {
        return Err("glTF default scene has no triangles".into());
    }
    Ok((out, skin))
}
fn accessor(
    a: &J,
    key: &str,
    access: &[Acc],
    views: &[View],
    buffers: &[Vec<u8>],
) -> Result<Vec<V>, String> {
    let width = if key == "TEXCOORD_0" { 2 } else { 3 };
    let idx = number(a, key)?;
    let ac = access.get(idx).ok_or("accessor index out of range")?;
    if ac.comp != 5126 || ac.ty != if width == 3 { "VEC3" } else { "VEC2" } {
        return Err(format!(
            "{key} must be float {}",
            if width == 3 { "VEC3" } else { "VEC2" }
        ));
    }
    let v = views.get(ac.view).ok_or("accessor view out of range")?;
    let data = buffers
        .get(v.buffer)
        .ok_or("bufferView buffer out of range")?;
    let stride = if v.stride == 0 { width * 4 } else { v.stride };
    let start = v
        .off
        .checked_add(ac.off)
        .ok_or("accessor offset overflow")?;
    if stride < width * 4
        || ac.count == 0
        || ac.count > 1500000
        || start
            .checked_add((ac.count - 1) * stride + width * 4)
            .is_none_or(|end| end > v.off + v.len)
    {
        return Err("accessor exceeds bufferView".into());
    }
    let mut out = Vec::with_capacity(ac.count);
    for i in 0..ac.count {
        let p = start + i * stride;
        let mut row = [0.; 3];
        for (k, item) in row.iter_mut().enumerate().take(width) {
            let b = data
                .get(p + k * 4..p + k * 4 + 4)
                .ok_or("truncated accessor")?;
            let f = f32::from_le_bytes(b.try_into().unwrap());
            if !f.is_finite() {
                return Err("nonfinite mesh accessor".into());
            }
            *item = f
        }
        out.push(V(row[0], row[1], row[2]))
    }
    Ok(out)
}
fn indices(i: usize, a: &[Acc], views: &[View], buffers: &[Vec<u8>]) -> Result<Vec<u32>, String> {
    let ac = a.get(i).ok_or("index accessor out of range")?;
    if ac.count > 1500000 || ac.ty != "SCALAR" || !matches!(ac.comp, 5121 | 5123 | 5125) {
        return Err("indices must be unsigned byte/short/int scalar".into());
    }
    let v = views.get(ac.view).ok_or("index view out of range")?;
    let data = buffers.get(v.buffer).ok_or("index buffer out of range")?;
    let size = match ac.comp {
        5121 => 1,
        5123 => 2,
        _ => 4,
    };
    let stride = if v.stride == 0 { size } else { v.stride };
    let start = v.off.checked_add(ac.off).ok_or("index offset overflow")?;
    if start
        .checked_add(ac.count.saturating_sub(1).saturating_mul(stride))
        .and_then(|x| x.checked_add(size))
        .is_none_or(|end| end > v.off + v.len)
    {
        return Err("indices exceed bufferView".into());
    }
    let mut out = Vec::with_capacity(ac.count);
    for n in 0..ac.count {
        let p = start + n * stride;
        let bytes = data.get(p..p + size).ok_or("truncated indices")?;
        out.push(match size {
            1 => bytes[0] as u32,
            2 => u16::from_le_bytes(bytes.try_into().unwrap()) as u32,
            _ => u32::from_le_bytes(bytes.try_into().unwrap()),
        })
    }
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    const DOC: &str = include_str!("../assets/vase.gltf");
    fn base() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("assets")
    }
    #[test]
    fn reject_invalid_animations() {
        let doc = std::fs::read_to_string(base().join("bloom.gltf")).unwrap();
        for (from, to) in [
            (r#""node": 2"#, r#""node": 0"#),
            ("CUBICSPLINE", "LINEAR"),
            ("STEP", "BAD"),
            (r#""path": "rotation""#, r#""path": "scale""#),
            (r#""sampler": 0"#, r#""sampler": 99"#),
        ] {
            assert!(doc.contains(from));
            assert!(import(doc.replacen(from, to, 1).into_bytes(), &base()).is_err());
        }
    }
    #[test]
    fn reject_invalid_skins() {
        let doc = std::fs::read_to_string(base().join("bloom.gltf")).unwrap();
        for (from, to) in [
            ("\"skin\": 0", "\"skin\": 7"),
            ("\"skeleton\": 1", "\"skeleton\": 3"),
            ("\"normalized\": true", "\"normalized\": false"),
            ("\"WEIGHTS_0\"", "\"WEIGHTS_1\""),
            ("\"MAT4\"", "\"VEC4\""),
        ] {
            assert!(doc.contains(from));
            assert!(import(doc.replacen(from, to, 1).into_bytes(), &base()).is_err());
        }
    }
    #[test]
    fn sampler_states_and_invalid_inputs() {
        assert_eq!(
            sampler(&parse_json(b"{}").unwrap()).unwrap(),
            Sampler3D::TRILINEAR
        );
        for (i, filter) in [9728, 9729, 9984, 9985, 9986, 9987].iter().enumerate() {
            let j = parse_json(
                format!(r#"{{"minFilter":{filter},"magFilter":9728,"wrapS":33648,"wrapT":33071}}"#)
                    .as_bytes(),
            )
            .unwrap();
            let state = sampler(&j).unwrap();
            assert_eq!(state.address, [Address3D::Mirror, Address3D::Clamp]);
            assert_eq!(state.min_linear, i % 2 == 1);
            assert_eq!(state.mip_linear, [None, Some(false), Some(true)][i / 2]);
            assert!(!state.mag_linear);
        }
        for key in ["minFilter", "magFilter", "wrapS", "wrapT"] {
            assert!(
                sampler(&parse_json(format!(r#"{{"{key}":42}}"#).as_bytes()).unwrap()).is_err()
            );
        }
    }
    #[test]
    fn detail_channels_share_the_orm_image_and_validate_inputs() {
        let doc = include_str!("../assets/relief.gltf");
        let mesh = decode(doc.as_bytes().to_vec(), &base()).unwrap();
        let detail = mesh.0[0].2.as_ref().unwrap().detail.as_ref().unwrap();
        assert!(Rc::ptr_eq(
            detail.maps[0].as_ref().unwrap(),
            detail.maps[1].as_ref().unwrap()
        ));
        assert_eq!(detail.normal_scale, 0.8);
        assert_eq!(detail.strength, 0.85);
        assert_eq!(detail.emission, [0.9, 0.6, 0.3]);
        for (key, bad) in [
            (r#""strength": 0.85"#, r#""strength": 1.2"#),
            (r#""scale": 0.8"#, r#""texCoord": 1"#),
            (r#""index": 3"#, r#""index": 999"#),
        ] {
            assert!(
                decode(doc.replace(key, bad).into_bytes(), &base()).is_err(),
                "{bad}"
            );
        }
    }
    #[test]
    fn packed_matches_external_after_scene_bake() {
        let bake = |name: &str| {
            let scene = crate::Scene3D::parse(
                &format!("pot root vase.{name} 0 0 0 0 0 0 1 1 1 ffffff"),
                &base(),
            )
            .unwrap();
            scene.build(&scene.frame(0.).unwrap()).unwrap()
        };
        let a = bake("gltf");
        let b = bake("glb");
        assert_eq!(a.0.len(), 1440);
        assert_eq!(a.0.len(), b.0.len());
        assert_eq!(a.0[0].3.pbr, Some([0., 0.23]));
        assert_eq!(a.0.last().unwrap().3.pbr, Some([1., 0.29]));
        assert!((a.0[0].0[0].1 - 0.15 * 1.15).abs() < 1e-5);
        for (x, y) in a.0.iter().zip(&b.0) {
            assert_eq!(x.1, y.1);
            assert_eq!(x.3.pbr, y.3.pbr);
            let xyz = |V(x, y, z)| [x, y, z];
            assert_eq!(x.0.map(xyz), y.0.map(xyz));
            assert_eq!(x.4.unwrap().map(xyz), y.4.unwrap().map(xyz));
            assert_eq!(x.2.as_ref().map(|m| m.uv), y.2.as_ref().map(|m| m.uv));
        }
        let tex = |m: &Mesh| m.0[0].2.as_ref().unwrap().texture.clone();
        assert_eq!(tex(&a).rgba, tex(&b).rgba);
    }
    #[test]
    fn gltf_alpha_defaults_factors_and_validation() {
        let white = Rc::new(Texture3DInput {
            width: 1,
            height: 1,
            rgba: vec![255; 4],
        });
        let parse =
            |doc: &str| material(&parse_json(doc.as_bytes()).unwrap(), &[], &[], &[], &white);
        let m = parse(r#"{"pbrMetallicRoughness":{"baseColorFactor":[1,1,1,0]}}"#).unwrap();
        assert_eq!(m.detail.alpha, AlphaMode::Opaque);
        assert!(!m.detail.double_sided && !m.needs_uv && Rc::ptr_eq(&white, &m.texture));
        let m=parse(r#"{"alphaMode":"MASK","doubleSided":true,"pbrMetallicRoughness":{"baseColorFactor":[1,1,1,0.75]}}"#).unwrap();
        assert!(m.detail.double_sided);
        assert_eq!(
            m.detail.alpha,
            AlphaMode::Mask {
                factor: 0.75,
                cutoff: 0.5
            }
        );
        for bad in [
            r#"{"alphaCutoff":-1}"#,
            r#"{"doubleSided":1}"#,
            r#"{"pbrMetallicRoughness":{"baseColorFactor":[1,1,1,1.1]}}"#,
        ] {
            assert!(parse(bad).is_err());
        }
        let mesh = decode(include_bytes!("../assets/glass.gltf").to_vec(), &base()).unwrap();
        let layer = mesh.0[2].2.as_ref().unwrap();
        assert_eq!(layer.detail.as_ref().unwrap().alpha, AlphaMode::Blend(0.92));
        assert!(layer
            .texture
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[3] == 188));
    }
    #[test]
    fn unsupported_and_malformed_assets() {
        for (key, replacement, why) in [
            ("\"asset\"", "\"skins\":[{}],\"asset\"", "skins"),
            ("\"asset\"", "\"animations\":[{}],\"asset\"", "animations"),
            ("\"mesh\": 0", "\"children\":[0]", "cycle"),
            ("\"attributes\"", "\"targets\":[{}],\"attributes\"", "morph"),
            (
                "\"pbrMetallicRoughness\"",
                "\"alphaMode\":\"UNKNOWN\",\"pbrMetallicRoughness\"",
                "alphaMode",
            ),
            ("vase.buf", "../Cargo.toml", "escapes"),
            ("\"POSITION\": 0", "\"POSITION\": 300", "accessor"),
            ("\"byteStride\": 32", "\"byteStride\": 4", "bufferView"),
        ] {
            let error = decode(DOC.replacen(key, replacement, 1).into_bytes(), &base())
                .err()
                .expect(why);
            assert!(error.contains(why), "{why}: {error}");
        }
        let mut glb = include_bytes!("../assets/vase.glb").to_vec();
        glb.pop();
        assert!(decode(glb, &base()).is_err());
        assert!(indices(
            0,
            &[Acc {
                normalized: false,
                view: 0,
                off: usize::MAX,
                count: 3,
                comp: 5123,
                ty: "SCALAR".into()
            }],
            &[View {
                buffer: 0,
                off: 1,
                len: 10,
                stride: 0
            }],
            &[vec![0; 11]]
        )
        .is_err());
    }
    #[test]
    fn quaternion_scale_and_parent_translation() {
        let p = local(&parse_json(br#"{"translation":[4,1,0]}"#).unwrap()).unwrap();
        let c = local(
            &parse_json(br#"{"rotation":[0,0,0.70710678,0.70710678],"scale":[2,3,4]}"#).unwrap(),
        )
        .unwrap();
        let V(x, y, z) = p.then(c).point(V(1., 1., 1.));
        assert!((x - 1.).abs() + (y - 3.).abs() + (z - 4.).abs() < 1e-5);
    }
}
