//! A material's TEV stages compiled once into a compact form, and textures
//! converted to float texels, so the per-pixel path is plain arithmetic.
//! Semantics follow `Material::shade` (konst inputs read as 1.0 unless
//! [`Shader::set_konst`] sets them).
//!
//! The rasterizer shades four pixels at once ([`Shader::eval4`],
//! [`FastTex::sample4`]): one SIMD lane per pixel, with the same operations
//! in the same order as the one-pixel versions, so results are identical.

use crate::ipl::gx::{self, Texture};
use crate::ipl::j3d::{AlphaCompare, Material, TevStage};
use alloc::vec::Vec;
use wide::{f32x4, i32x4, CmpGt};

type I4 = i32x4;

/// Four pixels' worth of one value.
pub type F4 = f32x4;

pub struct FastTex {
    w: i32,
    h: i32,
    wrap_s: u8,
    wrap_t: u8,
    texels: Vec<[f32; 4]>,
}

/// floor() without a libm call: x86-64's baseline SSE2 has no rounding
/// instruction, and libm's portable floorf is slow on the per-pixel path.
#[inline]
fn floor(x: f32) -> f32 {
    let i = x as i32 as f32;
    if i > x { i - 1.0 } else { i }
}

#[inline(always)]
fn wrap(i: i32, n: i32, mode: u8) -> i32 {
    // Every IPL texture is a power of two, so wrap with masks when possible.
    if n & (n - 1) == 0 {
        return match mode {
            gx::REPEAT => i & (n - 1),
            gx::MIRROR => {
                let m = i & (2 * n - 1);
                if m >= n { 2 * n - 1 - m } else { m }
            }
            _ => i.clamp(0, n - 1),
        };
    }
    match mode {
        gx::REPEAT => i.rem_euclid(n),
        gx::MIRROR => {
            let m = i.rem_euclid(2 * n);
            if m >= n { 2 * n - 1 - m } else { m }
        }
        _ => i.clamp(0, n - 1),
    }
}

impl FastTex {
    pub fn new(t: &Texture) -> FastTex {
        let texels = if t.width == 0 || t.height == 0 {
            alloc::vec![[1.0; 4]]
        } else {
            t.rgba.chunks_exact(4).map(|p| [p[0], p[1], p[2], p[3]].map(|c| c as f32 * (1.0 / 255.0))).collect()
        };
        FastTex { w: (t.width as i32).max(1), h: (t.height as i32).max(1), wrap_s: t.wrap_s, wrap_t: t.wrap_t, texels }.fit()
    }

    /// Make sure there are `w * h` texels (missing ones read as white), so
    /// `sample4` can index without bounds checks.
    fn fit(mut self) -> FastTex {
        self.texels.resize((self.w * self.h) as usize, [1.0; 4]);
        self
    }

    /// A 2D-pane texture: clamped, and intensity formats become white with
    /// the intensity as alpha (how BS2's 2D TEV setup uses them).
    pub fn new_ui(t: &Texture) -> FastTex {
        let mut f = FastTex::new(t);
        f.wrap_s = gx::CLAMP;
        f.wrap_t = gx::CLAMP;
        if matches!(t.format, gx::I4 | gx::I8) {
            for p in f.texels.iter_mut() {
                *p = [1.0, 1.0, 1.0, p[3]];
            }
        }
        f
    }

    /// A clamped texture from `w * h` RGBA bytes (pictures made at run time,
    /// such as save icons and disc banners).
    pub fn from_rgba(w: usize, h: usize, rgba: &[u8]) -> FastTex {
        let texels = rgba.chunks_exact(4).map(|p| [p[0], p[1], p[2], p[3]].map(|c| c as f32 * (1.0 / 255.0))).collect();
        FastTex { w: w.max(1) as i32, h: h.max(1) as i32, wrap_s: gx::CLAMP, wrap_t: gx::CLAMP, texels }.fit()
    }

    /// A white texture with the given coverage as alpha.
    pub fn from_alpha(w: usize, h: usize, a: &[u8]) -> FastTex {
        let texels = a.iter().map(|&v| [1.0, 1.0, 1.0, v as f32 * (1.0 / 255.0)]).collect();
        FastTex { w: w.max(1) as i32, h: h.max(1) as i32, wrap_s: gx::CLAMP, wrap_t: gx::CLAMP, texels }.fit()
    }

    /// The same texture as white with its intensity as alpha, keeping the
    /// wrap modes (for tiled intensity patterns).
    pub fn intensity_alpha(mut self) -> FastTex {
        for p in self.texels.iter_mut() {
            *p = [1.0, 1.0, 1.0, p[0]];
        }
        self
    }

    /// Texture size in texels.
    pub fn size(&self) -> (f32, f32) {
        (self.w as f32, self.h as f32)
    }

    #[inline]
    pub fn sample(&self, s: f32, t: f32) -> [f32; 4] {
        let fx = s * self.w as f32 - 0.5;
        let fy = t * self.h as f32 - 0.5;
        let (x0, y0) = (floor(fx), floor(fy));
        let (ax, ay) = (fx - x0, fy - y0);
        let (x0, y0) = (x0 as i32, y0 as i32);
        // Wrap each row and column once, not once per texel.
        let (xa, xb) = (wrap(x0, self.w, self.wrap_s), wrap(x0 + 1, self.w, self.wrap_s));
        let (ya, yb) = (wrap(y0, self.h, self.wrap_t) * self.w, wrap(y0 + 1, self.h, self.wrap_t) * self.w);
        let at = |i: i32| self.texels.get(i as usize).unwrap_or(&[1.0; 4]);
        let (a, b, c, d) = (at(ya + xa), at(ya + xb), at(yb + xa), at(yb + xb));
        let mut o = [0.0; 4];
        for i in 0..4 {
            let top = a[i] + (b[i] - a[i]) * ax;
            let bot = c[i] + (d[i] - c[i]) * ax;
            o[i] = top + (bot - top) * ay;
        }
        o
    }
}

impl FastTex {
    /// [`FastTex::sample`] for four pixels; returns R, G, B, A.
    #[inline]
    pub fn sample4(&self, s: F4, t: F4) -> [F4; 4] {
        let fx = s * F4::splat(self.w as f32) - F4::splat(0.5);
        let fy = t * F4::splat(self.h as f32) - F4::splat(0.5);
        let (x0, y0) = (floor4(fx), floor4(fy));
        let (ax, ay) = ((fx - x0).to_array(), (fy - y0).to_array());
        let (x0, y0) = (x0.fast_trunc_int(), y0.fast_trunc_int());
        let one = I4::splat(1);
        let (xa, xb) = (wrap4(x0, self.w, self.wrap_s), wrap4(x0 + one, self.w, self.wrap_s));
        let w = I4::splat(self.w);
        let (ya, yb) = (wrap4(y0, self.h, self.wrap_t) * w, wrap4(y0 + one, self.h, self.wrap_t) * w);
        let (xa, xb, ya, yb) = (xa.to_array(), xb.to_array(), ya.to_array(), yb.to_array());
        debug_assert!(self.texels.len() >= (self.w * self.h) as usize);
        // SAFETY: every wrap mode maps a coordinate into 0..w and 0..h, and
        // the constructors keep w * h texels (see `FastTex::fit`).
        let texel = |i: i32| F4::from(unsafe { *self.texels.get_unchecked(i as usize) });
        // Filter each pixel's four RGBA texels as whole vectors (the same
        // operations per channel as `sample`), then turn the four pixels
        // into one vector per channel: one transpose instead of four.
        let px: [F4; 4] = core::array::from_fn(|l| {
            let (a, b) = (texel(ya[l] + xa[l]), texel(ya[l] + xb[l]));
            let (c, d) = (texel(yb[l] + xa[l]), texel(yb[l] + xb[l]));
            let (kx, ky) = (F4::splat(ax[l]), F4::splat(ay[l]));
            let top = a + (b - a) * kx;
            let bot = c + (d - c) * kx;
            top + (bot - top) * ky
        });
        F4::transpose(px)
    }
}

/// [`floor`] on four lanes (SSE2 has no rounding instruction).
#[inline(always)]
fn floor4(x: F4) -> F4 {
    let i = x.fast_trunc_int().round_float();
    i - (i.cmp_gt(x) & F4::splat(1.0))
}

/// [`wrap`] on four lanes.
#[inline(always)]
fn wrap4(i: I4, n: i32, mode: u8) -> I4 {
    if n & (n - 1) == 0 {
        return match mode {
            gx::REPEAT => i & I4::splat(n - 1),
            gx::MIRROR => {
                let m = i & I4::splat(2 * n - 1);
                m.cmp_gt(I4::splat(n - 1)).blend(I4::splat(2 * n - 1) - m, m)
            }
            _ => i.max(I4::splat(0)).min(I4::splat(n - 1)),
        };
    }
    I4::from(i.to_array().map(|v| wrap(v, n, mode)))
}

/// Textures a [`Shader`] reads by index.
pub trait Texs {
    fn tex(&self, i: usize) -> Option<&FastTex>;
}

impl Texs for [FastTex] {
    #[inline]
    fn tex(&self, i: usize) -> Option<&FastTex> {
        self.get(i)
    }
}

impl Texs for [Option<&FastTex>] {
    #[inline]
    fn tex(&self, i: usize) -> Option<&FastTex> {
        self.get(i).copied().flatten()
    }
}

#[derive(Clone)]
struct Stage {
    tex: Option<(usize, usize)>, // (texture index in model, texcoord)
    ras: u8,                     // 0 = COLOR0A0, 1 = COLOR1A1, 2 = zero
    st: TevStage,
    cscale: f32,
    cbias: f32,
    ascale: f32,
    abias: f32,
    /// What GX_CC_KONST and GX_CA_KONST read (1.0 unless set).
    kc: [f32; 3],
    ka: f32,
    /// Shortcuts for `eval4`, worked out once in `Shader::new`.
    plan: Plan,
}

/// What a TEV lerp `a * (1 - c) + b * c` reduces to when some of its
/// inputs are the constants 0 or 1. Each form gives the same result as the
/// full one (it only drops terms that are exactly zero).
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Lerp {
    #[default]
    Full,
    /// c = 0
    A,
    /// c = 1
    B,
    /// a = 0
    BC,
    /// b = 0
    A1C,
    /// a = b = 0
    Zero,
}

/// Per stage: which of the a, b, c inputs can be outside 0..1 and so need
/// the TEV's clamp (texels, rasterized colors and constants never are), the
/// lerp's form, and whether d, bias and scale do anything.
#[derive(Clone, Copy, Default)]
struct Plan {
    cclamp: [bool; 3],
    aclamp: [bool; 3],
    clerp: Lerp,
    alerp: Lerp,
    cd: bool,
    ad: bool,
    cbs: bool,
    abs: bool,
}

impl Plan {
    /// `crange`/`arange`: which registers' color and alpha are known to be
    /// in 0..1 before the stage.
    fn new(st: &TevStage, crange: &[bool; 4], arange: &[bool; 4], cbias: f32, cscale: f32, abias: f32, ascale: f32) -> Plan {
        // Color inputs 0-7 read registers; 14 is konst (set later, so
        // always clamped); the rest are texels, rasterized colors, 1, 0.5, 0.
        let cneed = |id: u8| match id {
            0 | 2 | 4 | 6 => !crange[(id / 2) as usize],
            1 | 3 | 5 | 7 => !arange[(id / 2) as usize],
            14 => true,
            _ => false,
        };
        let aneed = |id: u8| match id {
            0..=3 => !arange[id as usize],
            6 => true,
            _ => false,
        };
        let lerp = |a: bool, b: bool, c0: bool, c1: bool| {
            if c0 {
                Lerp::A
            } else if c1 {
                Lerp::B
            } else if a && b {
                Lerp::Zero
            } else if a {
                Lerp::BC
            } else if b {
                Lerp::A1C
            } else {
                Lerp::Full
            }
        };
        let [ca, cb, cc, cd] = st.color_in;
        let [aa, ab, ac, ad] = st.alpha_in;
        Plan {
            cclamp: [cneed(ca), cneed(cb), cneed(cc)],
            aclamp: [aneed(aa), aneed(ab), aneed(ac)],
            clerp: lerp(ca == 15, cb == 15, cc == 15, cc == 12),
            alerp: lerp(aa == 7, ab == 7, ac == 7, false),
            cd: cd != 15,
            ad: ad != 7,
            cbs: cbias != 0.0 || cscale != 1.0,
            abs: abias != 0.0 || ascale != 1.0,
        }
    }
}

#[derive(Clone)]
pub struct Shader {
    regs: [[f32; 4]; 4],
    stages: Vec<Stage>,
    alpha_always: bool,
    alpha_compare: AlphaCompare,
}

#[inline]
fn c01(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

fn scale(s: u8) -> f32 {
    match s {
        1 => 2.0,
        2 => 4.0,
        3 => 0.5,
        _ => 1.0,
    }
}

fn bias(b: u8) -> f32 {
    match b {
        1 => 0.5,
        2 => -0.5,
        _ => 0.0,
    }
}

impl Shader {
    pub fn new(m: &Material) -> Shader {
        let mut regs = [[0.0f32; 4]; 4];
        for (i, c) in m.tev_colors.iter().enumerate() {
            if let Some(c) = c {
                let r = if i == 3 { 0 } else { i + 1 };
                regs[r] = c.map(|x| x as f32 / 255.0);
            }
        }
        let stages = m
            .tev_stages
            .iter()
            .enumerate()
            .map(|(i, st)| {
                let ord = m.tev_orders.get(i).copied();
                let tex = ord.and_then(|o| {
                    if o.texmap == 0xFF {
                        return None;
                    }
                    let ti = m.textures.get(o.texmap as usize).copied().flatten()?;
                    Some((ti as usize, o.texcoord as usize))
                });
                let ras = match ord.map(|o| o.channel) {
                    Some(0 | 2 | 4) => 0,
                    Some(1 | 3 | 5) => 1,
                    _ => 2,
                };
                Stage {
                    tex,
                    ras,
                    st: *st,
                    cscale: scale(st.color_scale),
                    cbias: bias(st.color_bias),
                    ascale: scale(st.alpha_scale),
                    abias: bias(st.alpha_bias),
                    kc: [1.0; 3],
                    ka: 1.0,
                    plan: Plan::default(),
                }
            })
            .collect::<Vec<Stage>>();
        let mut stages = stages;
        let in01 = |v: f32| (0.0..=1.0).contains(&v);
        let mut crange: [bool; 4] = core::array::from_fn(|r| regs[r][..3].iter().all(|&v| in01(v)));
        let mut arange: [bool; 4] = core::array::from_fn(|r| in01(regs[r][3]));
        for s in stages.iter_mut() {
            s.plan = Plan::new(&s.st, &crange, &arange, s.cbias, s.cscale, s.abias, s.ascale);
            crange[(s.st.color_reg & 3) as usize] = s.st.color_clamp;
            arange[(s.st.alpha_reg & 3) as usize] = s.st.alpha_clamp;
        }
        let ac = m.alpha_compare;
        let alpha_always = (ac.op == 1 && (ac.comp0 == 7 || ac.comp1 == 7)) || (ac.op == 0 && ac.comp0 == 7 && ac.comp1 == 7);
        Shader { regs, stages, alpha_always, alpha_compare: ac }
    }

    /// How many texture coordinate sets the stages read.
    pub fn texcoords(&self) -> usize {
        self.stages.iter().filter_map(|s| s.tex.map(|(_, tc)| tc + 1)).max().unwrap_or(0)
    }

    /// Set the konst color and alpha stage `i` reads (`GXSetTevKColorSel`,
    /// `GXSetTevKAlphaSel`).
    pub fn set_konst(&mut self, i: usize, c: [f32; 3], a: f32) {
        if let Some(s) = self.stages.get_mut(i) {
            s.kc = c;
            s.ka = a;
        }
    }

    /// Run the stages over the textures in `texs` (a model's, or GX's
    /// loaded maps).
    #[inline]
    pub fn eval<T: Texs + ?Sized>(&self, ras0: [f32; 4], uv: &[[f32; 2]], texs: &T) -> Option<[f32; 4]> {
        let mut regs = self.regs;
        let mut last = 0usize;
        for s in &self.stages {
            let t = match s.tex {
                Some((ti, tc)) => match (texs.tex(ti), uv.get(tc)) {
                    (Some(tx), Some(c)) => tx.sample(c[0], c[1]),
                    _ => [1.0; 4],
                },
                None => [1.0; 4],
            };
            let r = match s.ras {
                0 => ras0,
                1 => [1.0; 4],
                _ => [0.0; 4],
            };
            // Resolve each of the four inputs once per stage (the GX TEV
            // input selects), then do the lerp on all three channels.
            let cin = |id: u8, regs: &[[f32; 4]; 4]| -> [f32; 3] {
                let v = match id {
                    0 | 2 | 4 | 6 => regs[(id / 2) as usize],
                    1 | 3 | 5 | 7 => [regs[(id / 2) as usize][3]; 4],
                    8 => t,
                    9 => [t[3]; 4],
                    10 => r,
                    11 => [r[3]; 4],
                    12 => [1.0; 4],
                    13 => [0.5; 4],
                    14 => return s.kc,
                    _ => [0.0; 4],
                };
                [v[0], v[1], v[2]]
            };
            let ain = |id: u8, regs: &[[f32; 4]; 4]| -> f32 {
                match id {
                    0..=3 => regs[id as usize][3],
                    4 => t[3],
                    5 => r[3],
                    6 => s.ka,
                    _ => 0.0,
                }
            };
            let st = &s.st;
            let [ca, cb, cc, cd] = st.color_in.map(|id| cin(id, &regs));
            let sub = st.color_op & 1 == 1;
            let mut outc = [0.0f32; 3];
            for k in 0..3 {
                let (a, b, c, d) = (c01(ca[k]), c01(cb[k]), c01(cc[k]), cd[k]);
                let l = a * (1.0 - c) + b * c;
                let v = ((if sub { d - l } else { d + l }) + s.cbias) * s.cscale;
                outc[k] = if st.color_clamp { c01(v) } else { v.clamp(-4.0, 4.0) };
            }
            let (a, b, c, d) = (
                c01(ain(st.alpha_in[0], &regs)),
                c01(ain(st.alpha_in[1], &regs)),
                c01(ain(st.alpha_in[2], &regs)),
                ain(st.alpha_in[3], &regs),
            );
            let l = a * (1.0 - c) + b * c;
            let v = ((if st.alpha_op & 1 == 1 { d - l } else { d + l }) + s.abias) * s.ascale;
            let outa = if st.alpha_clamp { c01(v) } else { v.clamp(-4.0, 4.0) };
            let cr = (st.color_reg & 3) as usize;
            regs[cr][0] = outc[0];
            regs[cr][1] = outc[1];
            regs[cr][2] = outc[2];
            regs[(st.alpha_reg & 3) as usize][3] = outa;
            last = cr;
        }
        let o = regs[last].map(c01);
        if !self.alpha_always && !self.alpha_compare.test((o[3] * 255.0) as u8) {
            return None;
        }
        Some(o)
    }

    /// [`Shader::eval`] for four pixels: `ras0` and `uv` per channel and
    /// coordinate. Returns R, G, B, A and which lanes pass the alpha test.
    #[inline]
    pub fn eval4<T: Texs + ?Sized>(&self, ras0: [F4; 4], uv: &[[F4; 2]], texs: &T) -> ([F4; 4], [bool; 4]) {
        let one = F4::splat(1.0);
        let c01 = |v: F4| v.max(F4::splat(0.0)).min(one);
        let mut regs: [[F4; 4]; 4] = self.regs.map(|r| r.map(F4::splat));
        let o = if let [s] = &self.stages[..] {
            // One stage (most materials): nothing reads what it writes, so
            // its result is the output and the registers stay constant.
            let (c, a) = Self::stage4(s, &regs, ras0, uv, texs);
            let cr = (s.st.color_reg & 3) as usize;
            let a = if (s.st.alpha_reg & 3) as usize == cr { a } else { regs[cr][3] };
            [c01(c[0]), c01(c[1]), c01(c[2]), c01(a)]
        } else {
            let mut last = 0usize;
            for s in &self.stages {
                let (c, a) = Self::stage4(s, &regs, ras0, uv, texs);
                let cr = (s.st.color_reg & 3) as usize;
                regs[cr][0] = c[0];
                regs[cr][1] = c[1];
                regs[cr][2] = c[2];
                regs[(s.st.alpha_reg & 3) as usize][3] = a;
                last = cr;
            }
            regs[last].map(c01)
        };
        let mut pass = [true; 4];
        if !self.alpha_always {
            let a = o[3].to_array();
            for l in 0..4 {
                pass[l] = self.alpha_compare.test((a[l] * 255.0) as u8);
            }
        }
        (o, pass)
    }

    /// One TEV stage on four pixels: its color and alpha results.
    #[inline(always)]
    fn stage4<T: Texs + ?Sized>(s: &Stage, regs: &[[F4; 4]; 4], ras0: [F4; 4], uv: &[[F4; 2]], texs: &T) -> ([F4; 3], F4) {
        let (zero, one) = (F4::splat(0.0), F4::splat(1.0));
        let c01 = |v: F4| v.max(zero).min(one);
        let t = match s.tex {
            Some((ti, tc)) => match (texs.tex(ti), uv.get(tc)) {
                (Some(tx), Some(c)) => tx.sample4(c[0], c[1]),
                _ => [one; 4],
            },
            None => [one; 4],
        };
        let r = match s.ras {
            0 => ras0,
            1 => [one; 4],
            _ => [zero; 4],
        };
        let cin = |id: u8| -> [F4; 3] {
            let v = match id {
                0 | 2 | 4 | 6 => regs[(id / 2) as usize],
                1 | 3 | 5 | 7 => [regs[(id / 2) as usize][3]; 4],
                8 => t,
                9 => [t[3]; 4],
                10 => r,
                11 => [r[3]; 4],
                12 => [one; 4],
                13 => [F4::splat(0.5); 4],
                14 => return s.kc.map(F4::splat),
                _ => [zero; 4],
            };
            [v[0], v[1], v[2]]
        };
        let ain = |id: u8| -> F4 {
            match id {
                0..=3 => regs[id as usize][3],
                4 => t[3],
                5 => r[3],
                6 => F4::splat(s.ka),
                _ => zero,
            }
        };
        let st = &s.st;
        let pl = &s.plan;
        let (lo, hi) = (F4::splat(-4.0), F4::splat(4.0));
        let cl = |v: F4, need: bool| if need { c01(v) } else { v };
        // The lerp in the reduced form the plan picked: the same value as
        // `a * (1 - c) + b * c` with clamped inputs.
        let lerp = |form: Lerp, a: F4, b: F4, c: F4| match form {
            Lerp::Full => a * (one - c) + b * c,
            Lerp::A => a,
            Lerp::B => b,
            Lerp::BC => b * c,
            Lerp::A1C => a * (one - c),
            Lerp::Zero => zero,
        };
        let combine = |d: Option<F4>, sub: bool, l: F4| match (d, sub) {
            (Some(d), false) => d + l,
            (Some(d), true) => d - l,
            (None, false) => l,
            (None, true) => zero - l,
        };
        let [ca, cb, cc] = [st.color_in[0], st.color_in[1], st.color_in[2]].map(cin);
        let cd = if pl.cd { Some(cin(st.color_in[3])) } else { None };
        let (cbias, cscale) = (F4::splat(s.cbias), F4::splat(s.cscale));
        let outc: [F4; 3] = core::array::from_fn(|k| {
            let (a, b, c) = (cl(ca[k], pl.cclamp[0]), cl(cb[k], pl.cclamp[1]), cl(cc[k], pl.cclamp[2]));
            let mut v = combine(cd.map(|d| d[k]), st.color_op & 1 == 1, lerp(pl.clerp, a, b, c));
            if pl.cbs {
                v = (v + cbias) * cscale;
            }
            if st.color_clamp { c01(v) } else { v.max(lo).min(hi) }
        });
        let (a, b, c) = (
            cl(ain(st.alpha_in[0]), pl.aclamp[0]),
            cl(ain(st.alpha_in[1]), pl.aclamp[1]),
            cl(ain(st.alpha_in[2]), pl.aclamp[2]),
        );
        let ad = if pl.ad { Some(ain(st.alpha_in[3])) } else { None };
        let mut v = combine(ad, st.alpha_op & 1 == 1, lerp(pl.alerp, a, b, c));
        if pl.abs {
            v = (v + F4::splat(s.abias)) * F4::splat(s.ascale);
        }
        let outa = if st.alpha_clamp { c01(v) } else { v.max(lo).min(hi) };
        (outc, outa)
    }
}