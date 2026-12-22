// Isolated host service. Local pose edits live for the duration of a single
// FK evaluation so additive values never accumulate on a sleeping skeleton.
use crate::rva::{
    bone_index_from_tag, entity_handle, entity_skeleton, is_ped_live, is_valid_ptr, rd, wr,
};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

type Q = [f32; 4];
type Transform = [Q; 3];
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Row {
    size: u32,
    bone: u32,
    flags: u32,
    weight: f32,
    rotation: Q,
    position: [f32; 3],
    ms: i64,
    scale: [f32; 3],
}
const _: () = assert!(std::mem::size_of::<Row>() == 72);
#[derive(Clone, Copy, PartialEq, Eq)]
struct Subject {
    ped: usize,
    generation: u32,
    skeleton: usize,
}
#[derive(Clone)]
struct Layer {
    who: Subject,
    key: (u32, u64),
    value: Row,
    expires: Option<Instant>,
}
static LAYERS: Mutex<Vec<Layer>> = Mutex::new(Vec::new());
static BUSY: AtomicBool = AtomicBool::new(false);

fn dot(a: Q, b: Q) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
fn unit(q: Q) -> Option<Q> {
    let n = dot(q, q);
    (n.is_finite() && n > 1e-12).then(|| q.map(|x| x / n.sqrt()))
}
fn product([a, b, c, d]: Q, [e, f, g, h]: Q) -> Q {
    [
        d * e + a * h + b * g - c * f,
        d * f + b * h + c * e - a * g,
        d * g + c * h + a * f - b * e,
        d * h - a * e - b * f - c * g,
    ]
}
fn mix(t: &mut Transform, row: &Row) {
    let add = row.flags & 4 != 0;
    let w = row.weight;
    if row.flags & 1 != 0 {
        let q = t[0];
        let mut target = if add {
            product(q, row.rotation)
        } else {
            row.rotation
        };
        if dot(target, q) < 0.0 {
            target = target.map(|x| -x)
        }
        if let Some(r) = unit(std::array::from_fn(|i| q[i] * (1.0 - w) + target[i] * w)) {
            t[0] = r
        }
    }
    for i in 0..3 {
        if row.flags & 2 != 0 {
            t[1][i] += w * (row.position[i] - if add { 0.0 } else { t[1][i] });
        }
        if row.flags & 8 != 0 {
            let goal = if add {
                t[2][i] * row.scale[i]
            } else {
                row.scale[i]
            };
            t[2][i] += w * (goal - t[2][i]);
        }
    }
}
fn publish(
    layers: &mut Vec<Layer>,
    who: Subject,
    key: (u32, u64),
    rows: &[Row],
    now: Instant,
) -> i32 {
    let mut pending = layers.clone();
    for &mut_row in rows {
        let mut r = mut_row;
        if r.flags & 11 == 0
            || r.flags & !15 != 0
            || !(0.0..=1.0).contains(&r.weight)
            || r.ms < 0
            || (r.flags & 2 != 0 && !r.position.iter().all(|x| x.is_finite()))
            || (r.flags & 8 != 0 && !r.scale.iter().all(|x| x.is_finite()))
        {
            return -1;
        }
        if r.flags & 1 != 0 {
            let Some(q) = unit(r.rotation) else { return -1 };
            r.rotation = q;
        }
        let expires = if r.ms == 0 {
            None
        } else {
            now.checked_add(Duration::from_millis(r.ms as u64))
        };
        if r.ms != 0 && expires.is_none() {
            return -1;
        }
        pending.retain(|l| !(l.key == key && l.who == who && l.value.bone == r.bone));
        if pending.len() >= 4096
            || (key.0 >= 2 && pending.iter().filter(|l| l.key == key).count() >= 64)
        {
            return -4;
        }
        pending.push(Layer {
            who,
            key,
            value: r,
            expires,
        });
    }
    *layers = pending;
    1
}
fn forget(rows: &mut Vec<Layer>, op: u32, ped: usize, key: (u32, u64), bone: Option<u32>) {
    rows.retain(|l| !match op {
        2 => l.who.ped == ped && l.key == key && bone.is_none_or(|b| l.value.bone == b),
        3 => l.key == key,
        4 => l.who.ped == ped && l.key.0 == key.0,
        5 => true,
        _ => false,
    });
}
fn current(s: Subject) -> bool {
    is_ped_live(s.ped) && entity_handle(s.ped) == Some(s.generation)
}
pub unsafe fn update(
    op: u32,
    ped: usize,
    owner: u64,
    channel: u32,
    rows: *const Row,
    count: u32,
) -> i32 {
    let active = crate::skeleton::ORIG_SKEL_UPDATE.load(Ordering::Acquire) != 0;
    if op == 0 {
        return active as i32;
    }
    if count > 1024 || (count != 0 && rows.is_null()) || channel > 3 || op > 5 {
        return -1;
    }
    let mut batch = if count == 0 {
        Vec::new()
    } else {
        unsafe { std::slice::from_raw_parts(rows, count as usize) }.to_vec()
    };
    let mut subject = None;
    if op == 1 || (op == 2 && count != 0) {
        if !active || batch.is_empty() || !is_ped_live(ped) {
            return 0;
        }
        let (Some(skeleton), Some(generation)) = (entity_skeleton(ped), entity_handle(ped)) else {
            return 0;
        };
        subject = Some(Subject {
            ped,
            generation,
            skeleton,
        });
        let total = unsafe { rd::<i32>(skeleton + 0x1d4) }.unwrap_or(0);
        for r in &mut batch {
            if r.bone & 0x80000000 != 0 {
                let Some(index) = bone_index_from_tag(skeleton, r.bone & 0x7fffffff) else {
                    return -2;
                };
                r.bone = index as u32;
            }
            if r.bone >= 8192 || (total > 0 && r.bone >= total as u32) {
                return -3;
            }
        }
    }
    let now = Instant::now();
    let Ok(mut layers) = LAYERS.lock() else {
        return 0;
    };
    layers.retain(|l| {
        l.expires.is_none_or(|v| v > now)
            && current(l.who)
            && subject.is_none_or(|s| s.ped != l.who.ped || s == l.who)
    });
    let key = (channel, owner);
    let status = if let Some(who) = subject.filter(|_| op == 1) {
        publish(&mut layers, who, key, &batch, now)
    } else {
        forget(&mut layers, op, ped, key, batch.first().map(|x| x.bone));
        1
    };
    BUSY.store(!layers.is_empty(), Ordering::Release);
    status
}
pub struct Restore(Vec<(usize, Transform)>);
impl Drop for Restore {
    fn drop(&mut self) {
        for &(addr, old) in self.0.iter().rev() {
            unsafe { wr(addr, old) }
        }
    }
}
pub fn before_update(skel: usize) -> Option<Restore> {
    if !BUSY.load(Ordering::Acquire) || !is_valid_ptr(skel) {
        return None;
    }
    let now = Instant::now();
    let mut rows = LAYERS.try_lock().ok()?;
    rows.retain(|l| l.expires.is_none_or(|v| v > now));
    if rows.is_empty() {
        BUSY.store(false, Ordering::Release);
        return None;
    }
    if !rows.iter().any(|l| l.who.skeleton == skel) {
        return None;
    }
    let mut saved = Restore(Vec::new());
    unsafe {
        let base = rd::<usize>(skel)?;
        let total = rd::<i32>(skel + 0x1d4)?;
        let active = rd::<i32>(skel + 0x1d8)?;
        if !is_valid_ptr(base) || !(1..=8192).contains(&total) || !(1..=total).contains(&active) {
            return None;
        }
        let table = base + active as usize * 96 + 48;
        for l in rows
            .iter()
            .filter(|l| l.who.skeleton == skel && l.value.bone < total as u32 && current(l.who))
        {
            let Some(index) = rd::<i16>(table + 2 * l.value.bone as usize) else {
                continue;
            };
            if index < 0 || i32::from(index) >= active {
                continue;
            }
            let ptr = base + index as usize * 48;
            let Some(mut local) = rd::<Transform>(ptr) else {
                continue;
            };
            let old = local;
            mix(&mut local, &l.value);
            if local.iter().flatten().all(|x| x.is_finite()) {
                saved.0.push((ptr, old));
                wr(ptr, local);
            }
        }
    }
    Some(saved)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn ped() -> Subject {
        Subject {
            ped: 10,
            generation: 20,
            skeleton: 30,
        }
    }
    fn bone() -> Row {
        Row {
            flags: 15,
            weight: 0.5,
            rotation: [0., 0., 1., 0.],
            scale: [2., 1., 1.],
            position: [1., 2., 3.],
            ..Row::default()
        }
    }
    #[test]
    fn blend() {
        let mut t = [[0., 0., 0., 1.], [1., 2., 3., 7.], [2., 1., 1., 8.]];
        mix(&mut t, &bone());
        assert_eq!(t[1], [1.5, 3., 4.5, 7.]);
        assert_eq!(t[2], [3., 1., 1., 8.]);
        assert!((t[0][3] - 0.707107).abs() < 0.00001);
    }
    #[test]
    fn rollback() {
        let mut l = Vec::new();
        let now = Instant::now();
        assert_eq!(
            publish(&mut l, ped(), (0, 1), &[bone(), Row::default()], now),
            -1
        );
        assert!(l.is_empty());
        let b = Row { ms: 250, ..bone() };
        assert_eq!(publish(&mut l, ped(), (0, 1), &[bone(), b], now), 1);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].expires, Some(now + Duration::from_millis(250)));
    }
    #[test]
    fn ownership() {
        let mut l = Vec::new();
        for k in [(0, 1), (0, 2), (1, 1), (2, 0), (3, 0)] {
            assert_eq!(publish(&mut l, ped(), k, &[bone()], Instant::now()), 1)
        }
        forget(&mut l, 3, 0, (0, 1), None);
        assert_eq!(l.len(), 4);
        forget(&mut l, 2, 10, (2, 0), Some(0));
        assert_eq!(l.len(), 3);
        assert!(l.iter().any(|r| r.key == (3, 0)));
        forget(&mut l, 5, 0, (0, 0), None);
        assert!(l.is_empty())
    }
}
