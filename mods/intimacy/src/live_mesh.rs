//! VISF mesh contact. Only copy a validated body draw while MaybeCloneSG
//! owns it. Meshlets, vertex streams and palette follow sixng-core/drawable.rs.
use crate::{
    climax::{SpriteInstanceGpu, SurfaceAnchor},
    math::{Quat, Vec3},
    mesh_contact::{Frame, SurfaceId},
    rva::{bone_index_from_tag, is_valid_ptr, rd},
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};
use windows_sys::Win32::System::{
    Diagnostics::Debug::ReadProcessMemory, Threading::GetCurrentProcess,
};
const CATS: [u32; 3] = [0x378ad10c, 0x3817131d, 0x44925bfd];
static SOURCES: Mutex<Vec<Arc<Source>>> = Mutex::new(Vec::new());
static SEQ: AtomicU64 = AtomicU64::new(1);
struct Vertex {
    p: Vec3,
    joints: [u16; 8],
    weights: [u8; 8],
}
struct Source {
    handler: usize,
    item: u32,
    part: usize,
    serial: u64,
    vertex_bytes: usize,
    palette: Vec<u32>,
    verts: Vec<Vertex>,
    uv: Vec<[f32; 2]>,
    tris: Vec<[u32; 3]>,
}
fn copy(addr: usize, bytes: &mut [u8]) -> Option<()> {
    if !is_valid_ptr(addr) || !is_valid_ptr(addr.checked_add(bytes.len())?) {
        return None;
    }
    let mut got = 0;
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            addr as _,
            bytes.as_mut_ptr().cast(),
            bytes.len(),
            &mut got,
        )
    };
    (ok != 0 && got == bytes.len()).then_some(())
}
fn read<const N: usize>(at: usize) -> Option<[u8; N]> {
    let mut b = [0; N];
    copy(at, &mut b)?;
    Some(b)
}
fn ptr(at: usize) -> Option<usize> {
    let x = usize::from_le_bytes(read(at)?);
    (is_valid_ptr(x) && x % 8 == 0).then_some(x)
}
fn u32at(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
}
fn u16at(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?))
}
fn buffer(at: usize) -> Option<(usize, usize)> {
    let [len, layout] = [at + 8, at + 12].map(|p| read(p).map(u32::from_le_bytes));
    let len = len? as usize * 4;
    if !matches!(layout?, 0x80004 | 0x90004) || !(12..=4_194_304).contains(&len) {
        return None;
    }
    Some((ptr(at + 24)?, len))
}
fn triangles(ib: &[u8], count: usize) -> Option<Vec<[u32; 3]>> {
    let n = u16at(ib, 0)? as usize;
    let nt = u32at(ib, 4)? as usize;
    let nr = u32at(ib, 8)? as usize;
    let tri = 12 + 16 * n;
    let rem = tri + 4 * nt;
    if n == 0 || nt == 0 || rem + 2 * nr > ib.len() || nr > 65535 {
        return None;
    }
    let mut out = Vec::with_capacity(nt);
    for i in 0..nt {
        let word = u32at(ib, tri + 4 * i)? as usize;
        let ml = word >> 21;
        if ml >= n {
            return None;
        }
        let start = u16at(ib, 16 + 16 * ml)? as usize;
        let mut idx = [0; 3];
        for k in 0..3 {
            let j = start + ((word >> (7 * k)) & 127);
            if j >= nr {
                return None;
            }
            let v = u16at(ib, rem + j * 2)? as usize;
            if v >= count {
                return None;
            }
            idx[k] = v as u32;
        }
        if idx[0] != idx[1] && idx[1] != idx[2] && idx[2] != idx[0] {
            out.push(idx)
        }
    }
    (!out.is_empty()).then_some(out)
}
fn decode(
    vb: &[u8],
    ib: &[u8],
    palette: &[u32],
) -> Option<(Vec<Vertex>, Vec<[f32; 2]>, Vec<[u32; 3]>)> {
    let mut streams = [0; 23];
    for (i, w) in streams.iter_mut().enumerate() {
        *w = u32at(vb, i * 4)?
    }
    let (start, stride) = match streams[0] {
        0x4042 => (128, 8),
        0x3063 => (96, 12),
        _ => return None,
    };
    let offset = |w: u32| (w >> 8) as usize * 2;
    let count = (streams
        .iter()
        .copied()
        .map(offset)
        .filter(|&i| i > start && i <= vb.len())
        .min()?
        - start)
        / stride;
    if !(3..=65535).contains(&count) || streams[3] as u8 != 0x28 {
        return None;
    }
    let tris = triangles(ib, count)?;
    let f = |i| u32at(vb, i).map(f32::from_bits);
    let mut verts = Vec::with_capacity(count);
    let mut uv = Vec::with_capacity(count);
    for i in 0..count {
        let a = start + stride * i;
        let p = if stride == 12 {
            Vec3::new(f(a)?, f(a + 4)?, f(a + 8)?)
        } else {
            let word = u32at(vb, a)?;
            let x = ((word >> 16) * 256 + (word & 255)) as f32 * f(112)? + f(96)?;
            let y =
                (u16at(vb, a + 4)? as u32 * 256 + ((word >> 8) & 255)) as f32 * f(116)? + f(100)?;
            let z = u16at(vb, a + 6)? as f32 * f(120)? + f(104)?;
            match u32at(vb, 108)? {
                0 => Vec3::new(z, y, x),
                1 => Vec3::new(y, z, x),
                2 => Vec3::new(x, y, z),
                _ => return None,
            }
        };
        let at = offset(streams[3]) + 4 * i;
        uv.push([
            u16at(vb, at)? as i16 as f32 / 8192.,
            u16at(vb, at + 2)? as i16 as f32 / 8192.,
        ]);
        let mut v = Vertex {
            p,
            joints: [0; 8],
            weights: [0; 8],
        };
        for bank in 0..2 {
            let w = streams[6 + bank];
            let j = streams[8 + bank];
            if bank == 1 && w == 0 && j == 0 {
                continue;
            }
            if w as u8 != 0x26 {
                return None;
            }
            for k in 0..4 {
                let m = 4 * bank + k;
                let idx = 4 * i + k;
                v.weights[m] = *vb.get(offset(w) + idx)?;
                v.joints[m] = match j as u8 {
                    0x25 => *vb.get(offset(j) + idx)? as u16,
                    0x8c => (u32at(vb, offset(j) + 4 * idx)? & 4095) as u16,
                    _ => return None,
                };
            }
        }
        verts.push(v)
    }
    // Alignment padding after the position stream need not be a real vertex.
    if tris.iter().flatten().any(|&i| {
        let v = &verts[i as usize];
        !v.p.len_sq().is_finite()
            || v.weights.iter().all(|&w| w == 0)
            || (0..8).any(|k| v.weights[k] != 0 && v.joints[k] as usize >= palette.len())
    }) {
        return None;
    }
    Some((verts, uv, tris))
}
fn capture(handler: usize, part: usize, item: u32, root: usize) -> Result<(), &'static str> {
    let model = ptr(root + 80).and_then(ptr).and_then(ptr).ok_or("lod")?;
    let geom = ptr(model + 8).and_then(ptr).ok_or("geometry")?;
    let (data, size) = ptr(geom + 8).and_then(buffer).ok_or("vb")?;
    let (indices, bytes) = ptr(geom + 64).and_then(ptr).and_then(buffer).ok_or("ib")?;
    let keep = |s: &Source| {
        s.handler == handler && s.part == part && s.item == item && s.vertex_bytes >= size
    };
    if SOURCES.lock().map_err(|_| "cache")?.iter().any(|s| keep(s)) {
        return Ok(());
    }
    let n = u16::from_le_bytes(read(model + 20).ok_or("palette count")?) as usize;
    if !(1..=1024).contains(&n) {
        return Err("palette count");
    }
    let mut tags = vec![0; 4 * n];
    copy(ptr(model + 40).ok_or("palette ptr")?, &mut tags).ok_or("palette read")?;
    let palette: Vec<_> = tags
        .chunks_exact(4)
        .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
        .collect();
    if palette.windows(2).any(|w| w[0] >= w[1]) {
        return Err("palette order");
    }
    let mut vb = vec![0; size];
    let mut ib = vec![0; bytes];
    copy(data, &mut vb).ok_or("vertex copy")?;
    copy(indices, &mut ib).ok_or("index copy")?;
    let (verts, uv, tris) = decode(&vb, &ib, &palette).ok_or("meshlet/weights")?;
    let mut src = SOURCES.lock().map_err(|_| "cache")?;
    if src.iter().any(|s| keep(s)) {
        return Ok(());
    }
    src.retain(|s| s.handler != handler || s.part != part);
    if src.len() >= 24 {
        src.remove(0);
    }
    let serial = SEQ.fetch_add(1, Ordering::Relaxed);
    tracing::info!(
        "visf[mesh] source={serial} part={part} item={item:#x} vertices={} triangles={} palette={n}",
        verts.len(),
        tris.len()
    );
    src.push(Arc::new(Source {
        handler,
        item,
        part,
        serial,
        vertex_bytes: size,
        palette,
        verts,
        uv,
        tris,
    }));
    Ok(())
}
pub fn receive_drawable(handler: usize, cat: u32, item: u32, drawable: usize) {
    let Some(part) = CATS.iter().position(|&c| cat == c) else {
        return;
    };
    if !is_valid_ptr(drawable) || !is_valid_ptr(handler) {
        return;
    }
    if let Err(reason) = capture(handler, part, item, drawable) {
        static ERR: AtomicU64 = AtomicU64::new(0);
        if ERR.fetch_add(1, Ordering::Relaxed) < 12 {
            tracing::warn!("visf[mesh] part={part} item={item:#x} rejected {reason}")
        }
    }
}
#[derive(Clone, Copy)]
struct Transform {
    q: Quat,
    t: Vec3,
    s: Vec3,
}
fn product(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(a.x * b.x, a.y * b.y, a.z * b.z)
}
impl Transform {
    fn load(p: usize) -> Option<Self> {
        let a = unsafe { rd::<[f32; 12]>(p) }?;
        let v = |i| Vec3::new(a[i], a[i + 1], a[i + 2]);
        let q = Quat::new(a[0], a[1], a[2], a[3]);
        if !(0.5..1.5).contains(&(v(0).len_sq() + q.w * q.w))
            || !v(4).len_sq().is_finite()
            || !v(8).len_sq().is_finite()
        {
            return None;
        }
        Some(Self {
            q: q.normalize(),
            t: v(4),
            s: v(8),
        })
    }
    fn apply(self, p: Vec3) -> Vec3 {
        self.t.add(self.q.rotate_vec(product(self.s, p)))
    }
    fn inverse(self, p: Vec3) -> Vec3 {
        let p = self.q.conj().rotate_vec(p.sub(self.t));
        Vec3::new(p.x / self.s.x, p.y / self.s.y, p.z / self.s.z)
    }
    fn compose(self, child: Self) -> Self {
        Self {
            q: self.q.mul(child.q).normalize(),
            t: self.apply(child.t),
            s: product(self.s, child.s),
        }
    }
}
struct Rig {
    key: (usize, usize, usize, usize),
    bind: Vec<Option<Transform>>,
    joints: [(u64, Vec<Option<usize>>); 3],
}
static RIG: Mutex<Option<Rig>> = Mutex::new(None);
fn bind_pose(skel: usize, total: usize) -> Option<Vec<Option<Transform>>> {
    let parts = unsafe { rd::<i32>(skel + 0x14) }?;
    if !(1..=16).contains(&parts) {
        return None;
    }
    let extra = unsafe { rd::<usize>(skel + 0x198) }?;
    let mut out: Vec<Option<Transform>> = Vec::with_capacity(total);
    let mut first = 0;
    for part in 0..parts as usize {
        let sd = unsafe { rd::<usize>(skel + 24 + 8 * part) }?;
        if !is_valid_ptr(sd) {
            return None;
        }
        let n = unsafe { rd::<u16>(sd + 0x6c) }? as usize;
        if n + out.len() > total {
            return None;
        }
        let bones = unsafe { rd::<usize>(sd + 0x28) }?;
        let parents = if part == 0 {
            first = n;
            unsafe { rd::<usize>(sd + 0x40) }?
        } else {
            extra
        };
        if !is_valid_ptr(bones) || !is_valid_ptr(parents) {
            return None;
        }
        for k in 0..n {
            let parent =
                unsafe { rd::<i16>(parents + 2 * if part == 0 { k } else { out.len() - first }) }?;
            let tf = Transform::load(bones + k * 0x50).and_then(|t| {
                if parent < 0 {
                    Some(t)
                } else {
                    Some(out.get(parent as usize).copied().flatten()?.compose(t))
                }
            });
            out.push(tf)
        }
    }
    (out.len() == total).then_some(out)
}
pub struct Posed {
    src: Arc<Source>,
    ped: usize,
    points: Vec<Vec3>,
}
static POSED: Mutex<[Option<Arc<Posed>>; 3]> = Mutex::new([None, None, None]);
pub fn clear() {
    if let Ok(mut p) = POSED.lock() {
        *p = [None, None, None]
    }
}
pub fn current(ped: usize, part: usize) -> Option<Arc<Posed>> {
    POSED
        .try_lock()
        .ok()?
        .get(part)?
        .as_ref()
        .filter(|p| p.ped == ped)
        .cloned()
}
fn skin(v: &Vertex, transforms: &[Option<(Transform, Transform)>]) -> Option<Vec3> {
    let mut p = Vec3::ZERO;
    let mut sum = 0.;
    for k in 0..8 {
        let w = v.weights[k] as f32;
        if w == 0. {
            continue;
        }
        let (bind, live) = transforms.get(v.joints[k] as usize).copied().flatten()?;
        p = p.add(live.apply(bind.inverse(v.p)).scale(w));
        sum += w;
    }
    if sum == 0. || !p.len_sq().is_finite() {
        return None;
    }
    Some(p.scale(1. / sum))
}
pub fn update(
    ped: usize,
    skel: usize,
    total: usize,
    slots: usize,
    obj: usize,
    remap: usize,
    basis: [Vec3; 4],
) -> Option<()> {
    if total == 0 || total > 8192 || slots > total {
        return None;
    }
    let handler = unsafe { rd::<usize>(ped + 0x28) }?;
    let sources: Vec<_> = SOURCES
        .lock()
        .ok()?
        .iter()
        .filter(|s| s.handler == handler)
        .cloned()
        .collect();
    if sources.is_empty() {
        static LAST: AtomicU64 = AtomicU64::new(0);
        if LAST.swap(handler as u64, Ordering::Relaxed) != handler as u64 {
            tracing::warn!("visf[mesh] actor draw handler has no captured geometry");
        }
        return None;
    }
    let key = (skel, total, unsafe { rd::<usize>(skel + 24) }?, unsafe {
        rd::<usize>(skel + 0x198)
    }?);
    let mut cache = RIG.lock().ok()?;
    if cache.as_ref().is_none_or(|r| r.key != key) {
        *cache = Some(Rig {
            key,
            bind: bind_pose(skel, total).or_else(|| {
                static ERR: AtomicU64 = AtomicU64::new(0);
                if ERR.fetch_add(1, Ordering::Relaxed) < 3 {
                    tracing::warn!("visf[mesh] invalid bind pose total={total} slots={slots}");
                }
                None
            })?,
            joints: Default::default(),
        });
    }
    let rig = cache.as_mut()?;
    let [r, f, u, origin] = basis;
    let mut next = [None, None, None];
    for src in sources {
        let part = src.part;
        let (id, indices) = &mut rig.joints[part];
        let changed = *id != src.serial;
        if changed {
            *indices = src
                .palette
                .iter()
                .map(|&tag| {
                    bone_index_from_tag(skel, tag)
                        .map(|i| i as usize)
                        .filter(|&i| i < total)
                })
                .collect();
            *id = src.serial;
        }
        let transforms: Vec<_> = indices
            .iter()
            .map(|index| {
                let i = (*index)?;
                let slot = unsafe { rd::<i16>(remap + 2 * i) }? as usize;
                if slot >= slots {
                    return None;
                }
                Some((rig.bind[i]?, Transform::load(obj + slot * 48)?))
            })
            .collect();
        let mut valid = 0;
        let points = src
            .verts
            .iter()
            .map(|v| {
                let Some(p) = skin(v, &transforms) else {
                    return Vec3::new(f32::NAN, 0., 0.);
                };
                valid += 1;
                origin.add(r.scale(p.x)).add(f.scale(p.y)).add(u.scale(p.z))
            })
            .collect();
        if changed {
            tracing::info!(
                "visf[mesh] pose part={part} joints={}/{} vertices={valid}/{}",
                transforms.iter().flatten().count(),
                indices.len(),
                src.verts.len()
            )
        }
        next[part] = Some(Arc::new(Posed { src, ped, points }));
    }
    *POSED.lock().ok()? = next;
    Some(())
}
struct Face {
    idx: [u32; 3],
    uv: [[f32; 2]; 3],
    sign: f32,
}
pub struct Patch {
    serial: u64,
    faces: Vec<Face>,
}
impl Posed {
    fn frame(&self) -> Frame<'_> {
        Frame {
            id: SurfaceId {
                actor: self.ped as u64,
                part: self.src.part as u32,
                drawable: self.src.item as u64,
                topology_generation: self.src.serial,
            },
            points: &self.points,
            uv: &self.src.uv,
            triangles: &self.src.tris,
        }
    }
    pub fn hit(&self, s: SurfaceAnchor, off: Vec3) -> Option<(Vec3, usize)> {
        let p = s.pos.add(off);
        let extent = if self.src.part == 1 { 0.22 } else { 0.085 };
        let frame = self.frame();
        let h = frame.intersect(p.add(s.normal.scale(extent)), p.sub(s.normal.scale(extent)))?;
        let (point, _) = h.sample(&frame)?;
        if !h.fraction.is_finite() {
            return None;
        }
        Some((point, h.face))
    }
    pub fn patch(&self, s: SurfaceAnchor, off: Vec3, w: f32, h: f32) -> Option<Patch> {
        let (hit, face) = self.hit(s, off)?;
        let [a, b, c] = self.src.tris[face].map(|i| self.points[i as usize]);
        let mut n = b.sub(a).cross(c.sub(a)).normalize();
        let sign = if n.dot(s.normal) < 0. { -1. } else { 1. };
        n = n.scale(sign);
        let x = s.right.sub(n.scale(n.dot(s.right))).normalize();
        let y = n.cross(x).normalize();
        let mut faces = Vec::new();
        for &idx in &self.src.tris {
            let p = idx.map(|i| self.points[i as usize].sub(hit));
            if p.iter().any(|v| !v.len_sq().is_finite()) {
                continue;
            }
            if p.iter().all(|v| v.len_sq() > 4. * (w * w + h * h)) {
                continue;
            }
            let normal = p[1].sub(p[0]).cross(p[2].sub(p[0]));
            if normal.dot(n) * sign <= 0. || p.iter().any(|v| v.dot(n).abs() > w.max(h)) {
                continue;
            }
            let uv = p.map(|v| [0.5 + v.dot(x) / (2. * w), 0.5 - v.dot(y) / (2. * h)]);
            if (0..2).any(|k| uv.iter().all(|v| v[k] < 0.) || uv.iter().all(|v| v[k] > 1.)) {
                continue;
            }
            faces.push(Face { idx, uv, sign });
        }
        tracing::info!(
            "visf[mesh] attached part={} face={face} triangles={} correction_mm={:.1}",
            self.src.part,
            faces.len(),
            hit.dist(s.pos.add(off)) * 1000.
        );
        (!faces.is_empty()).then_some(Patch {
            serial: self.src.serial,
            faces,
        })
    }
    pub fn emit(
        &self,
        patch: &Patch,
        cam: Vec3,
        forward: Vec3,
        near: f32,
        quad: u8,
        alpha: f32,
        out: &mut Vec<(f32, SpriteInstanceGpu)>,
    ) {
        if self.src.serial != patch.serial {
            return;
        }
        for face in &patch.faces {
            let [a, b, c] = face.idx.map(|i| self.points[i as usize].sub(cam));
            let (u, v) = (b.sub(a), c.sub(a));
            let normal = u.cross(v);
            if !normal.len_sq().is_finite()
                || normal.dot(a) * face.sign >= 0.
                || [a, b, c].iter().any(|p| p.dot(forward) < near)
            {
                continue;
            }
            let [t0, t1, t2] = face.uv;
            out.push((
                a.dot(forward),
                SpriteInstanceGpu {
                    center_scale: [a.x, a.y, a.z, t2[0]],
                    axis_u_h: [u.x, u.y, u.z, t2[1]],
                    axis_v_a: [v.x, v.y, v.z, alpha],
                    uv_rect: [t0[0], t0[1], t1[0], t1[1]],
                    meta: [2., 1., quad as f32, face.sign],
                },
            ));
        }
    }
}

#[cfg(test)]
pub fn fixture(s: SurfaceAnchor) {
    let mut points = vec![];
    let mut tris = vec![];
    let mut uv = vec![];
    for y in 0..=20 {
        for x in 0..=20 {
            let v = Vec3::new((x as f32 - 10.) * 0.01, (y as f32 - 10.) * 0.01, 0.);
            points.push(s.pos.add(s.offset(v)));
            uv.push([v.x, v.y]);
            if x < 20 && y < 20 {
                let i = y * 21 + x;
                tris.extend([[i, i + 1, i + 21], [i + 21, i + 1, i + 22]]);
            }
        }
    }
    let src = Arc::new(Source {
        handler: 1,
        item: 2,
        part: 1,
        serial: 123,
        vertex_bytes: 0,
        palette: vec![],
        verts: vec![],
        uv,
        tris,
    });
    POSED.lock().unwrap()[1] = Some(Arc::new(Posed {
        src,
        ped: 12345,
        points,
    }));
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn skinning_uses_inverse_bind_and_live_scale() {
        let id = Transform {
            q: Quat::IDENTITY,
            s: Vec3::ONE,
            t: Vec3::ZERO,
        };
        let bind = Transform {
            t: Vec3::new(1., 0., 0.),
            ..id
        };
        let moved = Transform {
            t: Vec3::new(0., 3., 0.),
            s: Vec3::new(2., 1., 1.),
            ..id
        };
        let mut v = Vertex {
            p: Vec3::new(2., 0., 0.),
            joints: [0; 8],
            weights: [0; 8],
        };
        v.weights[0] = 128;
        v.weights[4] = 127;
        v.joints[4] = 1;
        let p = skin(&v, &[Some((bind, moved)), Some((id, id))]).unwrap();
        assert!(p.dist(Vec3::new(2., 384. / 255., 0.)) < 0.0001);
        assert!(skin(&v, &[Some((bind, moved)), None]).is_none());
    }
    #[test]
    fn decode_weighted_positions_and_uvs() {
        // One uncompressed position stream, UVs and four-influence palette.
        let mut vb = vec![0u8; 168];
        for (slot, word) in [
            (0, 0x3063u32),
            (3, 66 << 8 | 0x28),
            (6, 72 << 8 | 0x26),
            (8, 78 << 8 | 0x25),
        ] {
            vb[slot * 4..slot * 4 + 4].copy_from_slice(&word.to_le_bytes());
        }
        vb[108..112].copy_from_slice(&1f32.to_le_bytes());
        vb[124..128].copy_from_slice(&1f32.to_le_bytes());
        vb[136..138].copy_from_slice(&8192u16.to_le_bytes());
        for k in 0..3 {
            vb[144 + 4 * k] = 255;
        }
        let mut ib = vec![0u8; 38];
        ib[0] = 1;
        ib[4] = 1;
        ib[8] = 3;
        ib[28..32].copy_from_slice(&(128u32 + (2 << 14)).to_le_bytes());
        ib[34] = 1;
        ib[36] = 2;
        let (verts, uv, faces) = decode(&vb, &ib, &[123]).unwrap();
        assert_eq!(verts.len(), 3);
        assert_eq!(uv[1], [1., 0.]);
        assert_eq!(verts[2].p, Vec3::new(0., 1., 0.));
        assert_eq!(faces, vec![[0, 1, 2]]);
        vb[156] = 1;
        assert!(decode(&vb, &ib, &[123]).is_none());
    }
    #[test]
    fn packed_meshlet_with_malformed_indices() {
        let mut ib = vec![0u8; 38];
        ib[0] = 1;
        ib[4] = 1;
        ib[8] = 3;
        ib[28..32].copy_from_slice(&(128u32 + (2 << 14)).to_le_bytes());
        ib[32] = 2;
        ib[34] = 1;
        ib[36] = 0;
        assert_eq!(triangles(&ib, 3), Some(vec![[2, 1, 0]]));
        ib[34] = 3;
        assert!(triangles(&ib, 3).is_none());
        assert!(triangles(&ib[..37], 3).is_none());
    }
}
