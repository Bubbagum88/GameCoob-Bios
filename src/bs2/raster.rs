//! A small GX-like software rasterizer: perspective-correct attributes,
//! per-pixel TEV shading, alpha blending and a z buffer with separate compare
//! and update switches. Frames are built as a display list on one processor
//! and rasterized in bands, possibly on several.

use super::shader::{FastTex, F4};
use crate::sdk::gx::GxDraw;
use alloc::vec;
use wide::{CmpGe, CmpGt, CmpLe};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicUsize, Ordering};

pub const MAX_TC: usize = 2;

/// A vertex after projection.
#[derive(Clone, Copy, Default)]
pub struct SVert {
    /// Pixel coordinates.
    pub x: f32,
    pub y: f32,
    /// Depth, 0 near .. 1 far.
    pub z: f32,
    /// 1/w for perspective correction (1 for orthographic).
    pub rw: f32,
    pub color: [f32; 4],
    pub uv: [[f32; 2]; MAX_TC],
}

/// Interpolated values handed to the shading callback.
pub struct Frag {
    pub color: [f32; 4],
    pub uv: [[f32; 2]; MAX_TC],
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BlendMode {
    None,
    /// src * a + dst * (1 - a)
    Alpha,
    /// src * a + dst
    Add,
}

#[derive(Clone, Copy)]
pub struct State {
    pub z_compare: bool,
    pub z_update: bool,
    pub blend: BlendMode,
    /// 0 none, 1 cull front (clockwise on screen), 2 cull back.
    pub cull: u8,
}

/// The frame being drawn: linear 0..1 color with one plane per channel
/// (so four neighbouring pixels load and blend as one vector each), and
/// depth.
pub struct Target {
    pub w: usize,
    pub h: usize,
    /// R, G and B planes, `w * h` each, row by row.
    pub color: [Vec<f32>; 3],
    pub depth: Vec<f32>,
}

impl Target {
    pub fn new(w: usize, h: usize) -> Self {
        Target { w, h, color: core::array::from_fn(|_| vec![0.0; w * h]), depth: vec![1.0; w * h] }
    }

    pub fn clear(&mut self, c: [f32; 3]) {
        for (p, &v) in self.color.iter_mut().zip(&c) {
            p.fill(v);
        }
        self.depth.fill(1.0);
    }

    /// Pixel `i` (row-major) as RGB.
    #[allow(dead_code)] // host tools and tests
    #[inline]
    pub fn pixel(&self, i: usize) -> [f32; 3] {
        [self.color[0][i], self.color[1][i], self.color[2][i]]
    }

    /// The frame as RGBA bytes, rounded (for the host tools' PNGs).
    #[allow(dead_code)]
    pub fn rgba8(&self) -> Vec<u8> {
        let q = |x: f32| (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        (0..self.w * self.h).flat_map(|i| {
            let p = self.pixel(i);
            [q(p[0]), q(p[1]), q(p[2]), 255]
        }).collect()
    }
}

/// How a primitive's pixels are colored.
#[derive(Clone, Copy)]
pub enum Sh<'a> {
    /// Vertex color times texture (the intro's trail tiles, 2D panes).
    Modulate { tex: &'a FastTex },
    /// Vertex color only (untextured 2D boxes).
    Flat,
    /// Drawn through [`crate::sdk::gx`]: its TEV stages and loaded maps.
    Gx(&'a GxDraw<'a>),
}

/// One triangle ready to rasterize.
#[derive(Clone, Copy)]
pub struct Prim<'a> {
    pub v: [SVert; 3],
    pub st: State,
    pub sh: Sh<'a>,
}

impl Sh<'_> {
    /// How many texture coordinate sets the shading reads.
    #[inline]
    fn texcoords(&self) -> usize {
        match self {
            Sh::Gx(d) => d.shader.texcoords().min(MAX_TC),
            Sh::Modulate { .. } => 1,
            Sh::Flat => 0,
        }
    }

    /// [`Sh::shade`] for four pixels: R, G, B, A and which lanes are kept.
    #[inline]
    fn shade4(&self, color: [F4; 4], uv: &[[F4; 2]; MAX_TC]) -> ([F4; 4], [bool; 4]) {
        match *self {
            Sh::Modulate { tex } => {
                let t = tex.sample4(uv[0][0], uv[0][1]);
                ([color[0] * t[0], color[1] * t[1], color[2] * t[2], color[3] * t[3]], [true; 4])
            }
            Sh::Flat => (color, [true; 4]),
            Sh::Gx(d) => d.shader.eval4(color, &uv[..], &d.maps[..]),
        }
    }

    #[allow(dead_code)] // the one-pixel reference for shade4
    #[inline]
    fn shade(&self, f: &Frag) -> Option<[f32; 4]> {
        match *self {
            Sh::Modulate { tex } => {
                let t = tex.sample(f.uv[0][0], f.uv[0][1]);
                Some([f.color[0] * t[0], f.color[1] * t[1], f.color[2] * t[2], f.color[3] * t[3]])
            }
            Sh::Flat => Some(f.color),
            Sh::Gx(d) => d.shader.eval(f.color, &f.uv, &d.maps[..]),
        }
    }
}

/// Work split into pieces that any number of processors can claim at once.
/// `work` keeps claiming pieces until none are left and returns how many
/// it did.
pub trait Work: Sync {
    fn work(&self) -> usize;
}

impl Work for Job<'_> {
    fn work(&self) -> usize {
        Job::work(self)
    }
}

/// A display list rasterized in horizontal bands, so several processors can
/// each take bands (`work`) without touching the same rows.
pub struct Job<'a> {
    color: [*mut f32; 3],
    depth: *mut f32,
    w: usize,
    h: usize,
    prims: &'a [Prim<'a>],
    band_h: usize,
    next: AtomicUsize,
}

// Bands are disjoint row ranges, claimed once each through `next`.
unsafe impl Sync for Job<'_> {}
unsafe impl Send for Job<'_> {}

impl<'a> Job<'a> {
    pub fn new(t: &'a mut Target, prims: &'a [Prim<'a>], band_h: usize) -> Job<'a> {
        Job {
            color: [t.color[0].as_mut_ptr(), t.color[1].as_mut_ptr(), t.color[2].as_mut_ptr()],
            depth: t.depth.as_mut_ptr(),
            w: t.w,
            h: t.h,
            prims,
            band_h: band_h.max(1),
            next: AtomicUsize::new(0),
        }
    }

    pub fn bands(&self) -> usize {
        self.h.div_ceil(self.band_h)
    }

    /// Rasterize bands until none are left. Safe to call from many threads.
    /// Returns how many bands this caller did.
    pub fn work(&self) -> usize {
        let mut did = 0;
        loop {
            let b = self.next.fetch_add(1, Ordering::AcqRel);
            if b >= self.bands() {
                return did;
            }
            did += 1;
            let y0 = b * self.band_h;
            let y1 = (y0 + self.band_h).min(self.h);
            for p in self.prims {
                // SAFETY: rows y0..y1 belong to this band only.
                unsafe { self.tri(p, y0 as i64, y1 as i64 - 1) };
            }
        }
    }


    unsafe fn tri(&self, p: &Prim, band_y0: i64, band_y1: i64) {
        let st = p.st;
        let [a, b, c] = p.v;
        // Most triangles miss a given band: reject those before any setup.
        if a.y.max(b.y).max(c.y) < band_y0 as f32 || a.y.min(b.y).min(c.y) > band_y1 as f32 + 1.0 {
            return;
        }
        // Fully transparent vertex colour, blended without a depth write,
        // changes nothing (common for faded-out 2D panes).
        if st.blend != BlendMode::None
            && !st.z_update
            && matches!(p.sh, Sh::Modulate { .. } | Sh::Flat)
            && a.color[3] <= 0.0
            && b.color[3] <= 0.0
            && c.color[3] <= 0.0
        {
            return;
        }
        let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        if area.abs() < 1e-8 {
            return;
        }
        // GX front faces are clockwise in screen space (y down) => area > 0.
        match st.cull {
            1 if area > 0.0 => return,
            2 if area < 0.0 => return,
            _ => {}
        }
        let inv = 1.0 / area;
        let minx = floorf(a.x.min(b.x).min(c.x)).max(0.0) as i64;
        let maxx = (ceilf(a.x.max(b.x).max(c.x)) as i64).min(self.w as i64 - 1);
        let miny = (floorf(a.y.min(b.y).min(c.y)).max(0.0) as i64).max(band_y0);
        let maxy = (ceilf(a.y.max(b.y).max(c.y)) as i64).min(self.h as i64 - 1).min(band_y1);
        if maxx < minx || maxy < miny {
            return;
        }
        // Edge functions as planes in pixel space: w(x, y) = ex * x + ey * y + e0.
        let e = |p: &SVert, q: &SVert| {
            let ex = -(q.y - p.y) * inv;
            let ey = (q.x - p.x) * inv;
            // w at (x, y) for the vertex opposite edge p->q
            (ex, ey, ((q.y - p.y) * p.x - (q.x - p.x) * p.y) * inv)
        };
        let (e0, e1) = (e(&b, &c), e(&c, &a));
        let flat_w = a.rw == b.rw && b.rw == c.rw;
        let tcs = p.sh.texcoords();
        let (zero, one) = (F4::splat(0.0), F4::splat(1.0));
        for y in miny..=maxy {
            let fy = y as f32 + 0.5;
            // Clip the row to where all three weights are >= 0.
            let (mut lo, mut hi) = (minx as f32 + 0.5, maxx as f32 + 0.5);
            let mut empty = false;
            for (ex, ey, e0c) in [
                (e0.0, e0.1, e0.2),
                (e1.0, e1.1, e1.2),
                (-e0.0 - e1.0, -e0.1 - e1.1, 1.0 - e0.2 - e1.2),
            ] {
                let base = ey * fy + e0c;
                if ex.abs() < 1e-12 {
                    if base < -1e-6 {
                        empty = true;
                    }
                } else {
                    let x0 = -base / ex;
                    if ex > 0.0 { lo = lo.max(x0) } else { hi = hi.min(x0) }
                }
            }
            if empty || lo > hi {
                continue;
            }
            let xa = (ceilf(lo - 0.5) as i64).max(minx);
            let xb = (floorf(hi - 0.5) as i64).min(maxx);
            // Four pixels at a time, one per SIMD lane, in the same order of
            // operations as one at a time.
            let row = y as usize * self.w;
            let ey0 = F4::splat(e0.1 * fy);
            let ey1 = F4::splat(e1.1 * fy);
            let mut x = xa;
            let (zs, ones) = (F4::splat(0.0), F4::splat(1.0));
            while x <= xb {
                let n = ((xb - x + 1) as usize).min(4);
                let fx = F4::splat(x as f32) + F4::from([0.5, 1.5, 2.5, 3.5]);
                let w0 = (F4::splat(e0.0) * fx + ey0 + F4::splat(e0.2)).max(zero);
                let w1 = (F4::splat(e1.0) * fx + ey1 + F4::splat(e1.2)).max(zero);
                let w2 = (one - w0 - w1).max(zero);
                let z = w0 * F4::splat(a.z) + w1 * F4::splat(b.z) + w2 * F4::splat(c.z);
                let i0 = row + x as usize;
                x += 4;
                // SAFETY: lanes < n stay on this row and band; a full
                // group of four is read and written whole, a shorter one
                // (at the row's end) through a copy of its n lanes.
                let old_z = unsafe { load4(self.depth, i0, n) };
                let mut live = z.cmp_ge(zs) & z.cmp_le(ones) & LANES[n];
                if st.z_compare {
                    live = live & !z.cmp_gt(old_z);
                }
                if live.move_mask() == 0 {
                    continue;
                }
                // Perspective-correct weights (2D and orthographic
                // triangles share one 1/w and need no divide).
                let (p0, p1, p2) = if flat_w {
                    (w0, w1, w2)
                } else {
                    let (p0, p1, p2) = (w0 * F4::splat(a.rw), w1 * F4::splat(b.rw), w2 * F4::splat(c.rw));
                    let s = one / (p0 + p1 + p2);
                    (p0 * s, p1 * s, p2 * s)
                };
                let lerp = |va: f32, vb: f32, vc: f32| p0 * F4::splat(va) + p1 * F4::splat(vb) + p2 * F4::splat(vc);
                let color: [F4; 4] = core::array::from_fn(|k| lerp(a.color[k], b.color[k], c.color[k]));
                let mut uv = [[zero; 2]; MAX_TC];
                for t in 0..tcs {
                    for k in 0..2 {
                        uv[t][k] = lerp(a.uv[t][k], b.uv[t][k], c.uv[t][k]);
                    }
                }
                let (out, pass) = p.sh.shade4(color, &uv);
                if pass != [true; 4] {
                    live = live & F4::from(pass.map(|p| if p { f32::from_bits(!0) } else { 0.0 }));
                }
                let al = match st.blend {
                    BlendMode::None => zero,
                    _ => out[3].max(zero).min(one),
                };
                for k in 0..3 {
                    let d = unsafe { load4(self.color[k], i0, n) };
                    let v = match st.blend {
                        BlendMode::None => out[k],
                        BlendMode::Alpha => out[k] * al + d * (one - al),
                        BlendMode::Add => (d + out[k] * al).min(one),
                    };
                    unsafe { store4(self.color[k], i0, n, live.blend(v, d)) };
                }
                if st.z_update {
                    unsafe { store4(self.depth, i0, n, live.blend(z, old_z)) };
                }
            }
        }
    }
}

/// All-ones lanes for the first n of four.
const LANES: [F4; 5] = {
    const T: f32 = f32::from_bits(!0);
    [
        F4::new([0.0, 0.0, 0.0, 0.0]),
        F4::new([T, 0.0, 0.0, 0.0]),
        F4::new([T, T, 0.0, 0.0]),
        F4::new([T, T, T, 0.0]),
        F4::new([T, T, T, T]),
    ]
};

/// Lanes `i..i + n` of a plane (n <= 4); the others read as zero.
#[inline(always)]
unsafe fn load4(p: *const f32, i: usize, n: usize) -> F4 {
    if n == 4 {
        // SAFETY: the caller owns p[i..i + 4].
        F4::from(unsafe { core::ptr::read_unaligned(p.add(i) as *const [f32; 4]) })
    } else {
        let mut v = [0.0; 4];
        // SAFETY: the caller owns p[i..i + n].
        unsafe { core::ptr::copy_nonoverlapping(p.add(i), v.as_mut_ptr(), n) };
        F4::from(v)
    }
}

/// Write the first n lanes of `v` to `p[i..i + n]`.
#[inline(always)]
unsafe fn store4(p: *mut f32, i: usize, n: usize, v: F4) {
    let v = v.to_array();
    if n == 4 {
        // SAFETY: the caller owns p[i..i + 4].
        unsafe { core::ptr::write_unaligned(p.add(i) as *mut [f32; 4], v) };
    } else {
        // SAFETY: the caller owns p[i..i + n].
        unsafe { core::ptr::copy_nonoverlapping(v.as_ptr(), p.add(i), n) };
    }
}

/// floor()/ceil() without libm: x86-64's baseline SSE2 has no rounding
/// instruction, and libm's portable versions are slow on hot paths.
#[inline]
fn floorf(x: f32) -> f32 {
    let i = x as i32 as f32;
    if i > x { i - 1.0 } else { i }
}

#[inline]
fn ceilf(x: f32) -> f32 {
    let i = x as i32 as f32;
    if i < x { i + 1.0 } else { i }
}

/// How a frame maps onto the screen picture: the source columns each
/// picture column averages (one when enlarging), worked out once per size.
pub struct ScaleMap {
    pub sw: usize,
    pub sh: usize,
    pub pw: usize,
    pub ph: usize,
    span: Vec<(usize, usize)>,
    /// 1 / columns in each span.
    inv: Vec<f32>,
    /// Shrinking (box filter), or enlarging (nearest neighbour).
    down: bool,
}

impl ScaleMap {
    pub fn new(sw: usize, sh: usize, pw: usize, ph: usize) -> ScaleMap {
        let span: Vec<(usize, usize)> = (0..pw)
            .map(|x| {
                let x0 = x * sw / pw;
                (x0, ((x + 1) * sw / pw).max(x0 + 1).min(sw))
            })
            .collect();
        let inv = span.iter().map(|&(a, b)| 1.0 / (b - a) as f32).collect();
        ScaleMap { sw, sh, pw, ph, span, inv, down: sw >= pw && sh >= ph }
    }

    /// Scratch floats [`Target::scale_row`] can use when shrinking (none
    /// otherwise).
    pub fn scratch_len(&self) -> usize {
        if self.down && (self.sw, self.sh) != (self.pw, self.ph) { 3 * (self.sw + self.pw) } else { 0 }
    }

    fn rows(&self, y: usize) -> (usize, usize) {
        let r0 = y * self.sh / self.ph;
        (r0, ((y + 1) * self.sh / self.ph).max(r0 + 1).min(self.sh))
    }
}

/// A 0..1 color as a screen pixel, 0x00RRGGBB (the byte order of a GOP
/// `BltPixel`).
#[inline]
fn pack(r: f32, g: f32, b: f32) -> u32 {
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0) as u32;
    q(b) | q(g) << 8 | q(r) << 16
}

/// [`pack`] on four pixels.
#[inline(always)]
fn pack4(r: F4, g: F4, b: F4) -> [u32; 4] {
    let (zero, one, k) = (F4::splat(0.0), F4::splat(1.0), F4::splat(255.0));
    let q = |v: F4| -> wide::i32x4 { (v.max(zero).min(one) * k).fast_trunc_int() };
    let p: wide::i32x4 = q(b) | (q(g) << 8) | (q(r) << 16);
    p.to_array().map(|v| v as u32)
}

/// [`pack`] a row of pixels into `out`.
fn pack_row(r: &[f32], g: &[f32], b: &[f32], out: &mut [u32]) {
    let n = r.len();
    let mut x = 0;
    while x + 4 <= n {
        let ld = |p: &[f32]| F4::from([p[x], p[x + 1], p[x + 2], p[x + 3]]);
        out[x..x + 4].copy_from_slice(&pack4(ld(r), ld(g), ld(b)));
        x += 4;
    }
    for x in x..n {
        out[x] = pack(r[x], g[x], b[x]);
    }
}

impl Target {
    /// Picture row `y` of this frame scaled by `m`, as packed pixels
    /// (`m.pw` of them). Allocates nothing: other processors run this, and
    /// UEFI memory services are for the boot processor only. `sum`, if
    /// given (at least [`ScaleMap::scratch_len`] long), speeds up shrinking.
    pub fn scale_row(&self, m: &ScaleMap, y: usize, out: &mut [u32], sum: Option<&mut [f32]>) {
        let (pw, sw) = (m.pw, m.sw);
        let out = &mut out[..pw];
        let (r0, r1) = m.rows(y);
        let [cr, cg, cb] = &self.color;
        let o = r0 * sw;
        if sw == pw && r1 - r0 == 1 {
            // Same size: only convert.
            pack_row(&cr[o..o + sw], &cg[o..o + sw], &cb[o..o + sw], out);
            return;
        }
        if !m.down {
            // Enlarging (pw > sw): convert the source row into the end of
            // the output row, then repeat its pixels from the left. Source
            // pixel c of picture column x sits at pw - sw + c >= x, so it is
            // read before anything overwrites it.
            let tail = pw - sw;
            pack_row(&cr[o..o + sw], &cg[o..o + sw], &cb[o..o + sw], &mut out[tail..]);
            for x in 0..pw {
                out[x] = out[tail + m.span[x].0];
            }
            return;
        }
        let k_rows = 1.0 / (r1 - r0) as f32;
        if let Some(sum) = sum.filter(|s| s.len() >= m.scratch_len()) {
            // Box filter: add up the rows first (whole rows at a time), then
            // each picture column's span of that sum.
            let (sr, rest) = sum.split_at_mut(sw);
            let (sg, rest) = rest.split_at_mut(sw);
            let (sb, rest) = rest.split_at_mut(sw);
            for (s, p) in [(&mut *sr, cr), (&mut *sg, cg), (&mut *sb, cb)] {
                s.copy_from_slice(&p[o..o + sw]);
                for sy in r0 + 1..r1 {
                    for (a, v) in s.iter_mut().zip(&p[sy * sw..sy * sw + sw]) {
                        *a += v;
                    }
                }
            }
            // Averages into three rows, then packed four pixels at a time.
            let (ar, rest) = rest.split_at_mut(pw);
            let (ag, rest) = rest.split_at_mut(pw);
            let ab = &mut rest[..pw];
            for (x, (&(c0, c1), &inv)) in m.span.iter().zip(&m.inv).enumerate() {
                let add = |s: &[f32]| match c1 - c0 {
                    1 => s[c0],
                    2 => s[c0] + s[c0 + 1],
                    _ => s[c0..c1].iter().sum::<f32>(),
                };
                let k = k_rows * inv;
                (ar[x], ag[x], ab[x]) = (add(sr) * k, add(sg) * k, add(sb) * k);
            }
            pack_row(ar, ag, ab, out);
            return;
        }
        // Box filter without scratch space, four picture columns at a time.
        let avg = |x: usize| {
            let (c0, c1) = m.span[x];
            // Spans are one to a few columns wide; the short ones without
            // an inner loop.
            let add = |p: &[f32]| {
                let mut s = 0.0;
                for sy in r0..r1 {
                    let i = sy * sw + c0;
                    s += match c1 - c0 {
                        1 => p[i],
                        2 => p[i] + p[i + 1],
                        n => p[i..i + n].iter().sum::<f32>(),
                    };
                }
                s
            };
            let k = k_rows * m.inv[x];
            [add(cr) * k, add(cg) * k, add(cb) * k]
        };
        let mut x = 0;
        while x + 4 <= pw {
            let px: [[f32; 3]; 4] = core::array::from_fn(|l| avg(x + l));
            let ch = |k: usize| F4::from([px[0][k], px[1][k], px[2][k], px[3][k]]);
            out[x..x + 4].copy_from_slice(&pack4(ch(0), ch(1), ch(2)));
            x += 4;
        }
        for x in x..pw {
            let [r, g, b] = avg(x);
            out[x] = pack(r, g, b);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The scale as it was done before `scale_row` (per pixel box sums).
    fn reference(t: &Target, pw: usize, ph: usize) -> Vec<u32> {
        let (sw, sh) = (t.w, t.h);
        let down = sw >= pw && sh >= ph;
        let mut out = Vec::new();
        for y in 0..ph {
            let (r0, r1) = (y * sh / ph, ((y + 1) * sh / ph).max(y * sh / ph + 1).min(sh));
            for x in 0..pw {
                let c0 = x * sw / pw;
                let c1 = ((x + 1) * sw / pw).max(c0 + 1).min(sw);
                if !down {
                    let p = t.pixel(r0 * sw + c0);
                    out.push(pack(p[0], p[1], p[2]));
                    continue;
                }
                let mut a = [0.0f32; 3];
                for sy in r0..r1 {
                    for sx in c0..c1 {
                        let p = t.pixel(sy * sw + sx);
                        for k in 0..3 {
                            a[k] += p[k];
                        }
                    }
                }
                let k = 1.0 / ((r1 - r0) * (c1 - c0)) as f32;
                out.push(pack(a[0] * k, a[1] * k, a[2] * k));
            }
        }
        out
    }

    #[test]
    fn scale_matches_reference() {
        for (sw, sh, pw, ph) in [(64, 45, 64, 45), (67, 45, 67, 45), (128, 90, 64, 45), (100, 70, 64, 45), (40, 30, 64, 45), (64, 45, 37, 29)] {
            let mut t = Target::new(sw, sh);
            for i in 0..sw * sh {
                // Some values outside 0..1 too, to check the clamp.
                let v = |k: usize| ((i * 7 + k * 13) % 97) as f32 / 90.0 - 0.02;
                for k in 0..3 {
                    t.color[k][i] = v(k);
                }
            }
            let m = ScaleMap::new(sw, sh, pw, ph);
            let want = reference(&t, pw, ph);
            for scratch in [false, true] {
            let mut got = vec![0u32; pw * ph];
            let mut sum = vec![0.0; m.scratch_len()];
            for y in 0..ph {
                t.scale_row(&m, y, &mut got[y * pw..(y + 1) * pw], scratch.then_some(&mut sum[..]));
            }
            for (i, (g, w)) in got.iter().zip(&want).enumerate() {
                // Summing in another order may move a channel by one step.
                for s in [0, 8, 16] {
                    let (a, b) = ((g >> s) & 0xFF, (w >> s) & 0xFF);
                    assert!(a.abs_diff(b) <= 1, "{sw}x{sh}->{pw}x{ph} pixel {i}: {g:06x} vs {w:06x}");
                }
            }
            }
        }
    }
}
