//! Retouche : réglages non destructifs, appliqués seulement à une copie.
use image::{RgbaImage, imageops};

#[derive(Clone, PartialEq, Debug)]
pub struct Stroke {
    /// Points entre 0 et 1 dans l'image pivotée, avant recadrage.
    pub pts: Vec<[f32; 2]>,
    pub color: [u8; 3],
    /// Épaisseur relative à la largeur de l'image.
    pub width: f32,
}
#[derive(Clone, PartialEq, Debug)]
pub struct Edit {
    pub strokes: Vec<Stroke>,
    pub quarter: u8,
    pub flip: bool,
    pub angle: f32,
    /// x0, y0, x1, y1 entre 0 et 1, après rotation.
    pub crop: [f32; 4],
    pub light: f32,
    pub contrast: f32,
    pub shadows: f32,
    pub highlights: f32,
    pub saturation: f32,
    pub warmth: f32,
    pub tint: f32,
    pub sharp: f32,
    pub vignette: f32,
    pub look: usize,
    pub look_mix: f32,
}
impl Default for Edit {
    fn default() -> Self {
        Self {
            strokes: vec![], quarter: 0, flip: false, angle: 0.0, crop: [0.0, 0.0, 1.0, 1.0], light: 0.0, contrast: 0.0, shadows: 0.0,
            highlights: 0.0, saturation: 0.0, warmth: 0.0, tint: 0.0, sharp: 0.0, vignette: 0.0, look: 0, look_mix: 1.0,
        }
    }
}
pub const LOOKS: &[&str] = &["Aucun", "Rouille", "Vert-de-gris", "Papier", "Argentique", "Brume", "Minuit", "Verger"];

fn look(n: usize, [r, g, b]: [f32; 3]) -> [f32; 3] {
    let l = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let s = |k: f32| [l + (r - l) * k, l + (g - l) * k, l + (b - l) * k];
    match n {
        1 => { let v = s(0.8); [v[0] * 1.08 + 0.03, v[1] * 0.98 + 0.01, v[2] * 0.82] }
        2 => { let v = s(0.75); [v[0] * 0.92, v[1] * 1.02 + 0.015, v[2] * 0.98 + 0.03] }
        3 => { let v = s(0.7); [v[0] * 0.9 + 0.08, v[1] * 0.88 + 0.07, v[2] * 0.82 + 0.06] }
        4 => { let k = l + (l - 0.5) * 0.25; [k; 3] }
        5 => { let v = s(0.6); [v[0] * 0.8 + 0.15, v[1] * 0.82 + 0.15, v[2] * 0.84 + 0.17] }
        6 => { let v = s(0.7); [v[0] * 0.8, v[1] * 0.88, v[2] * 1.05 + 0.03] }
        7 => { let v = s(1.3); [v[0] * 1.02, v[1] * 1.03, v[2] * 0.94] }
        _ => [r, g, b],
    }
}

pub fn geometry(i: &RgbaImage, e: &Edit) -> RgbaImage {
    let mut o = match e.quarter % 4 {
        1 => imageops::rotate90(i),
        2 => imageops::rotate180(i),
        3 => imageops::rotate270(i),
        _ => i.clone(),
    };
    if e.flip {
        imageops::flip_horizontal_in_place(&mut o);
    }
    if e.angle.abs() > 0.01 {
        let (w, h) = (o.width() as f32, o.height() as f32);
        let (s, c) = e.angle.to_radians().sin_cos();
        // Agrandissement minimal pour qu'aucun coin vide n'apparaisse.
        let z = (c.abs() + s.abs() * h / w).max(c.abs() + s.abs() * w / h);
        let src = o.clone();
        let row = src.width() as usize * 4;
        par_rows(&mut o, |y, line| {
            for (x, px) in line.chunks_exact_mut(4).enumerate() {
                let (dx, dy) = ((x as f32 + 0.5 - w / 2.0) / z, (y as f32 + 0.5 - h / 2.0) / z);
                let u = (dx * c + dy * s + w / 2.0 - 0.5).clamp(0.0, w - 1.0);
                let v = (dy * c - dx * s + h / 2.0 - 0.5).clamp(0.0, h - 1.0);
                let (x0, y0) = (u as usize, v as usize);
                let (x1, y1) = ((x0 + 1).min(w as usize - 1), (y0 + 1).min(h as usize - 1));
                let (fx, fy) = (u.fract(), v.fract());
                let r = src.as_raw();
                for k in 0..4 {
                    let g = |x: usize, y: usize| r[y * row + x * 4 + k] as f32;
                    let t = g(x0, y0) * (1.0 - fx) + g(x1, y0) * fx;
                    let b = g(x0, y1) * (1.0 - fx) + g(x1, y1) * fx;
                    px[k] = (t * (1.0 - fy) + b * fy + 0.5) as u8;
                }
            }
        });
    }
    o
}
pub fn crop(i: &RgbaImage, c: [f32; 4]) -> RgbaImage {
    let (w, h) = (i.width() as f32, i.height() as f32);
    let (x, y) = ((c[0] * w).round() as u32, (c[1] * h).round() as u32);
    let (cw, ch) = ((((c[2] - c[0]) * w).round() as u32).max(1), (((c[3] - c[1]) * h).round() as u32).max(1));
    imageops::crop_imm(i, x.min(i.width() - 1), y.min(i.height() - 1), cw, ch).to_image()
}

fn par_rows(i: &mut RgbaImage, f: impl Fn(usize, &mut [u8]) + Sync) {
    let (row, h) = (i.width() as usize * 4, i.height() as usize);
    let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(16);
    let per = h.div_ceil(n).max(1);
    std::thread::scope(|s| {
        for (k, part) in i.chunks_mut(per * row).enumerate() {
            let f = &f;
            s.spawn(move || part.chunks_mut(row).enumerate().for_each(|(y, l)| f(k * per + y, l)));
        }
    });
}

pub fn colors(i: &RgbaImage, e: &Edit) -> RgbaImage {
    let mut o = i.clone();
    let (w, h) = (i.width() as usize, i.height() as usize);
    let raw = i.as_raw();
    let gain = 2f32.powf(e.light * 1.2);
    let smooth = |a: f32, b: f32, x: f32| { let t = ((x - a) / (b - a)).clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) };
    par_rows(&mut o, |y, line| {
        for (x, px) in line.chunks_exact_mut(4).enumerate() {
            let mut v = [0, 1, 2].map(|k| px[k] as f32 / 255.0);
            if e.sharp > 0.0 {
                for (k, v) in v.iter_mut().enumerate() {
                    let g = |x: usize, y: usize| raw[(y * w + x) * 4 + k] as f32 / 255.0;
                    let n = (g(x.saturating_sub(1), y) + g((x + 1).min(w - 1), y) + g(x, y.saturating_sub(1)) + g(x, (y + 1).min(h - 1))) / 4.0;
                    *v += (*v - n) * e.sharp * 1.6;
                }
            }
            v = [v[0] * gain * (1.0 + e.warmth * 0.18), v[1] * gain * (1.0 - e.tint * 0.12), v[2] * gain * (1.0 - e.warmth * 0.18)];
            let l = (0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2]).clamp(0.0, 1.0);
            let d = e.shadows * 0.35 * (1.0 - smooth(0.0, 0.55, l)) * (l + 0.12) + e.highlights * 0.3 * smooth(0.45, 1.0, l);
            for v in &mut v {
                *v += d;
                *v = (*v - 0.5) * (1.0 + e.contrast * 0.7) + 0.5;
            }
            let l = 0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2];
            v = v.map(|v| (l + (v - l) * (1.0 + e.saturation)).clamp(0.0, 1.0));
            if e.look > 0 {
                let t = look(e.look, v);
                v = [0, 1, 2].map(|k| v[k] + (t[k] - v[k]) * e.look_mix);
            }
            if e.vignette > 0.0 {
                let (dx, dy) = (x as f32 / w as f32 - 0.5, y as f32 / h as f32 - 0.5);
                let k = 1.0 - e.vignette * smooth(0.15, 0.6, dx * dx * 1.2 + dy * dy * 1.2);
                v = v.map(|v| v * k);
            }
            for k in 0..3 {
                px[k] = (v[k].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            }
        }
    });
    o
}
pub fn apply(i: &RgbaImage, e: &Edit) -> RgbaImage {
    let g = geometry(i, e);
    let (w, h) = (g.width() as f32, g.height() as f32);
    let mut o = colors(&crop(&g, e.crop), e);
    for s in &e.strokes {
        draw(&mut o, s, w, h, [e.crop[0] * w, e.crop[1] * h]);
    }
    o
}
fn draw(o: &mut RgbaImage, s: &Stroke, w: f32, h: f32, off: [f32; 2]) {
    let r = (s.width * w / 2.0).max(0.6);
    let at = |p: &[f32; 2]| (p[0] * w - off[0], p[1] * h - off[1]);
    let first = s.pts.iter().take(1).chain(&s.pts);
    for (a, b) in first.zip(&s.pts) {
        let ((ax, ay), (bx, by)) = (at(a), at(b));
        let x0 = (ax.min(bx) - r - 1.0).max(0.0) as u32;
        let y0 = (ay.min(by) - r - 1.0).max(0.0) as u32;
        let x1 = (ax.max(bx) + r + 2.0).clamp(0.0, o.width() as f32) as u32;
        let y1 = (ay.max(by) + r + 2.0).clamp(0.0, o.height() as f32) as u32;
        let (dx, dy) = (bx - ax, by - ay);
        let len = (dx * dx + dy * dy).max(1e-6);
        for y in y0..y1 {
            for x in x0..x1 {
                let (px, py) = (x as f32 + 0.5 - ax, y as f32 + 0.5 - ay);
                let t = ((px * dx + py * dy) / len).clamp(0.0, 1.0);
                let k = (r + 0.5 - (px - t * dx).hypot(py - t * dy)).clamp(0.0, 1.0);
                if k > 0.0 {
                    let q = o.get_pixel_mut(x, y);
                    for c in 0..3 {
                        q[c] = (q[c] as f32 + (s.color[c] as f32 - q[c] as f32) * k + 0.5) as u8;
                    }
                }
            }
        }
    }
}

/// Réglages automatiques d'après l'histogramme de luminance.
pub fn auto(i: &RgbaImage, e: &mut Edit) {
    let mut h = [0u32; 256];
    let mut n = 0;
    for p in i.pixels().step_by(7) {
        h[((p[0] as u32 * 54 + p[1] as u32 * 183 + p[2] as u32 * 19) >> 8) as usize] += 1;
        n += 1;
    }
    let pc = |f: f32| {
        let mut a = 0;
        h.iter().position(|v| { a += v; a as f32 >= n as f32 * f }).unwrap_or(255) as f32 / 255.0
    };
    let (lo, mid, hi) = (pc(0.02), pc(0.5).max(0.02), pc(0.98));
    e.light = ((0.46 / mid).log2() * 0.4).clamp(-0.35, 0.45);
    e.contrast = ((0.92 - (hi - lo)) * 0.6).clamp(0.0, 0.4);
    e.shadows = ((0.3 - pc(0.25)) * 1.2).clamp(0.0, 0.5);
    e.highlights = if hi > 0.97 { -0.25 } else { 0.0 };
    e.saturation = 0.1;
    e.sharp = 0.15;
}

pub fn collage(imgs: &[RgbaImage], gap: u32) -> RgbaImage {
    // Rangées justifiées dans une page de 3 000 px de large.
    let w = 3000u32;
    let per = (imgs.len() as f32).sqrt().ceil() as usize;
    let mut rows = vec![];
    for r in imgs.chunks(per.max(1)) {
        let sum: f32 = r.iter().map(|i| i.width() as f32 / i.height() as f32).sum();
        rows.push((r, ((w - gap * (r.len() as u32 + 1)) as f32 / sum) as u32));
    }
    let h = rows.iter().map(|r| r.1 + gap).sum::<u32>() + gap;
    let mut o = RgbaImage::from_pixel(w, h, image::Rgba([247, 243, 236, 255]));
    let mut y = gap;
    for (r, rh) in rows {
        let mut x = gap;
        for (n, i) in r.iter().enumerate() {
            let iw = if n + 1 == r.len() { w - gap - x } else { (rh as f32 * i.width() as f32 / i.height() as f32) as u32 };
            imageops::overlay(&mut o, &crate::media::resize(i, iw, rh), x as i64, y as i64);
            x += iw + gap;
        }
        y += rh + gap;
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    fn img() -> RgbaImage {
        RgbaImage::from_fn(60, 40, |x, y| image::Rgba([x as u8 * 4, y as u8 * 6, 90, 255]))
    }
    #[test]
    fn neutral_is_identity() {
        assert_eq!(apply(&img(), &Edit::default()), img());
    }
    #[test]
    fn geometry_and_crop() {
        let e = Edit { quarter: 1, crop: [0.0, 0.5, 0.5, 1.0], ..Default::default() };
        assert_eq!(apply(&img(), &e).dimensions(), (20, 30));
        let e = Edit { angle: 10.0, ..Default::default() };
        let o = apply(&img(), &e);
        assert_eq!(o.dimensions(), (60, 40));
        // Le centre ne bouge pas.
        assert!((o.get_pixel(30, 20)[0] as i32 - img().get_pixel(30, 20)[0] as i32).abs() <= 4);
    }
    #[test]
    fn ink_follows_crop() {
        let s = Stroke { pts: vec![[0.5, 0.5]], color: [255, 0, 0], width: 0.1 };
        let e = Edit { strokes: vec![s], crop: [0.5, 0.5, 1.0, 1.0], ..Default::default() };
        let o = apply(&img(), &e);
        assert_eq!(o.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_ne!(o.get_pixel(20, 15)[0], 255);
    }
    #[test]
    fn looks_and_collage() {
        for look in 1..LOOKS.len() {
            assert_ne!(apply(&img(), &Edit { look, ..Default::default() }), img());
        }
        assert_eq!(collage(&vec![img(); 5], 20).width(), 3000);
    }
}
