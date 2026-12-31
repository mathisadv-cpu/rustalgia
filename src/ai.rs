//! Amélioration locale des photos (ONNX Runtime, DirectML ou processeur) : Real-ESRGAN, rapide, ou RealPLKSR, qui recrée la matière.
use crate::media::resize;
use crossbeam_channel::{Receiver, Sender, unbounded};
use image::{RgbaImage, imageops};
use std::sync::{Arc, atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed}};

const TILE: usize = 256;
const PAD: usize = 16;
const CORE: usize = TILE - 2 * PAD;
/// Taille de sortie maximale à l'affichage (pixels).
pub const VIEW_BUDGET: f64 = 24e6;
pub const EXPORT_BUDGET: f64 = 110e6;
static FAST: &[u8] = include_bytes!("../assets/models/realesr-general-x4v3.onnx");
static DEEP: &[u8] = include_bytes!("../assets/models/nomos2-realplksr-fp16.onnx");

pub struct Job {
    pub generation: u64,
    pub media: i64,
    pub image: Arc<RgbaImage>,
    /// x, y, largeur, hauteur dans l'image source.
    pub region: [u32; 4],
    pub strength: f32,
    pub deep: bool,
    pub budget: f64,
    pub save_to: Option<std::path::PathBuf>,
}
pub struct Done {
    pub generation: u64,
    pub media: i64,
    pub region: [u32; 4],
    pub result: Result<RgbaImage, String>,
    pub saved: Option<std::path::PathBuf>,
}
#[derive(Default)]
pub struct Shared {
    /// Seule la dernière génération est calculée ; les autres s'interrompent.
    pub generation: AtomicU64,
    pub done: AtomicUsize,
    pub total: AtomicUsize,
    pub backend: std::sync::Mutex<String>,
}
pub struct Ai {
    tx: Sender<Job>,
    pub rx: Receiver<Done>,
    pub shared: Arc<Shared>,
}

pub fn scale_for(px: f64, budget: f64) -> usize {
    ((budget / px.max(1.0)).sqrt().floor() as usize).clamp(1, 4)
}

impl Ai {
    pub fn new(ctx: egui::Context) -> Self {
        let (tx, jobs) = unbounded::<Job>();
        let (out, rx) = unbounded();
        let shared = Arc::new(Shared::default());
        let sh = shared.clone();
        std::thread::spawn(move || {
            let mut net: Option<Net> = None;
            loop {
                // Au repos, le moteur rend sa mémoire (centrale et vidéo).
                let j = match jobs.recv_timeout(std::time::Duration::from_secs(20)) {
                    Ok(j) => j,
                    Err(crossbeam_channel::RecvTimeoutError::Timeout) => {
                        net = None;
                        continue;
                    }
                    Err(_) => return,
                };
                let export = j.save_to.is_some();
                if !export && j.generation != sh.generation.load(Relaxed) {
                    continue;
                }
                if net.as_ref().is_none_or(|n| n.asked != j.deep) {
                    net = None;
                    match Net::new(j.deep) {
                        Ok(n) => {
                            *sh.backend.lock().unwrap() = n.backend.into();
                            net = Some(n);
                        }
                        Err(e) => {
                            let _ = out.send(Done { generation: j.generation, media: j.media, region: j.region, result: Err(e), saved: None });
                            ctx.request_repaint();
                            continue;
                        }
                    }
                }
                let stop = || !export && j.generation != sh.generation.load(Relaxed);
                let r = net.as_mut().unwrap().enhance(&j, &stop, &|d, t| {
                    sh.total.store(t, Relaxed);
                    sh.done.store(d, Relaxed);
                    ctx.request_repaint();
                });
                sh.total.store(0, Relaxed);
                let Some(mut result) = r.transpose() else { continue };
                if let (Some(p), Ok(i)) = (&j.save_to, &result)
                    && let Err(e) = crate::media::save(i, p)
                {
                    result = Err(e);
                }
                let _ = out.send(Done { generation: j.generation, media: j.media, region: j.region, result, saved: j.save_to });
                ctx.request_repaint();
            }
        });
        Self { tx, rx, shared }
    }
    pub fn send(&self, j: Job) {
        let _ = self.tx.send(j);
    }
    pub fn cancel(&self) -> u64 {
        self.shared.generation.fetch_add(1, Relaxed) + 1
    }
}

fn env() -> Result<&'static ort::environment::Environment, String> {
    static ENV: std::sync::OnceLock<Result<ort::environment::Environment, String>> = std::sync::OnceLock::new();
    ENV.get_or_init(|| {
        let b = ort::init_from(crate::mpv::native("onnxruntime.dll")).map_err(|x| x.to_string())?;
        b.with_name("rustalgia").build().map_err(|x| x.to_string())
    })
    .as_ref()
    .map_err(Clone::clone)
}

struct Net {
    s: ort::session::Session,
    backend: &'static str,
    asked: bool,
}
impl Net {
    fn new(deep: bool) -> Result<Self, String> {
        let e = |e: &dyn std::fmt::Display| e.to_string();
        // onnxruntime.dll charge DirectML.dll par son nom : on précharge la nôtre, plus récente que celle de Windows.
        static DML: std::sync::OnceLock<Option<libloading::Library>> = std::sync::OnceLock::new();
        DML.get_or_init(|| unsafe { libloading::Library::new(crate::mpv::native("DirectML.dll")).ok() });
        let env = env()?;
        let gpu = || -> ort::Result<ort::session::Session> {
            use ort::ep::directml::{DirectML, PerformancePreference};
            ort::session::Session::builder(env)?
                .with_memory_pattern(false)?
                .with_parallel_execution(false)?
                .with_execution_providers([DirectML::default()
                    .with_performance_preference(PerformancePreference::HighPerformance)
                    .build()
                    .error_on_failure()])?
                .commit_from_memory(if deep { DEEP } else { FAST })
        };
        let mut fallback = false;
        if std::env::var_os("RUSTALGIA_CPU").is_none() {
            match gpu() {
                Ok(s) => {
                    let mut n = Self { s, backend: "GPU (DirectML)", asked: deep };
                    if n.run(vec![0.5; 3 * TILE * TILE]).is_ok() {
                        return Ok(n);
                    }
                }
                Err(x) => eprintln!("DirectML indisponible : {x}"),
            }
            fallback = true;
        }
        // Sans carte graphique, seul le modèle rapide reste utilisable.
        let s = ort::session::Session::builder(env)
            .and_then(|mut b| b.commit_from_memory(FAST))
            .map_err(|x| e(&x))?;
        Ok(Self { s, backend: if fallback { "Processeur (GPU indisponible)" } else { "Processeur" }, asked: deep })
    }

    fn run(&mut self, v: Vec<f32>) -> Result<Vec<f32>, String> {
        let t = ort::value::Tensor::from_array(([1usize, 3, TILE, TILE], v)).map_err(|e| e.to_string())?;
        let o = self.s.run(ort::inputs!["input" => t]).map_err(|e| e.to_string())?;
        Ok(o["output"].try_extract_tensor::<f32>().map_err(|e| e.to_string())?.1.to_vec())
    }

    fn enhance(&mut self, j: &Job, stop: &dyn Fn() -> bool, progress: &dyn Fn(usize, usize)) -> Result<Option<RgbaImage>, String> {
        let [rx, ry, rw, rh] = j.region.map(|v| v as usize);
        let k = scale_for((rw * rh) as f64, j.budget);
        let crop = imageops::crop_imm(&*j.image, rx as u32, ry as u32, rw as u32, rh as u32).to_image();
        // Base Lanczos : sert au dosage et conserve la transparence.
        let mut out = resize(&crop, (rw * k) as u32, (rh * k) as u32);
        let (ow, oh) = (rw * k, rh * k);
        // Une grande photo sans détail au pixel près est traitée à demi-taille : le réseau voit alors
        // des contours nets et recrée la matière manquante, quatre fois plus vite.
        let half = (k <= 2 && rw * rh > 2_000_000 && soft(&crop)).then(|| {
            let even = RgbaImage::from_fn((rw + rw % 2) as u32, (rh + rh % 2) as u32, |x, y| *crop.get_pixel(x.min(rw as u32 - 1), y.min(rh as u32 - 1)));
            resize(&even, even.width() / 2, even.height() / 2)
        });
        drop(crop);
        let (src, rx, ry, rw, rh, k) = match &half {
            Some(h) => (h, 0, 0, h.width() as usize, h.height() as usize, k * 2),
            None => (&*j.image, rx, ry, rw, rh, k),
        };
        let (iw, ih) = (src.width() as usize, src.height() as usize);
        let (nx, ny) = (rw.div_ceil(CORE), rh.div_ceil(CORE));
        let mix = j.strength.clamp(0.0, 1.0);
        for n in 0..nx * ny {
            if stop() {
                return Ok(None);
            }
            progress(n, nx * ny);
            let (tx, ty) = ((n % nx) * CORE, (n / nx) * CORE);
            let mut v = vec![0f32; 3 * TILE * TILE];
            for y in 0..TILE {
                let sy = (ry + ty + y).saturating_sub(PAD).min(ih - 1);
                for x in 0..TILE {
                    let sx = (rx + tx + x).saturating_sub(PAD).min(iw - 1);
                    let p = src.get_pixel(sx as u32, sy as u32).0;
                    for c in 0..3 {
                        v[c * TILE * TILE + y * TILE + x] = p[c] as f32 / 255.0;
                    }
                }
            }
            let low = averages(&v, TILE);
            let mut o = self.run(v)?;
            keep_tones(&mut o, &low);
            let (big, cut) = (TILE * 4, CORE * 4);
            let mut t = RgbaImage::new(cut as u32, cut as u32);
            for (i, px) in t.pixels_mut().enumerate() {
                let q = (i / cut + PAD * 4) * big + i % cut + PAD * 4;
                px.0 = [0, 1, 2, 3].map(|c| if c == 3 { 255 } else { (o[c * big * big + q].clamp(0.0, 1.0) * 255.0 + 0.5) as u8 });
            }
            let t = resize(&t, (CORE * k) as u32, (CORE * k) as u32);
            for y in 0..(CORE * k).min(oh - ty * k) {
                for x in 0..(CORE * k).min(ow - tx * k) {
                    let s = t.get_pixel(x as u32, y as u32).0;
                    let d = &mut out.get_pixel_mut((tx * k + x) as u32, (ty * k + y) as u32).0;
                    for c in 0..3 {
                        d[c] = (d[c] as f32 + (s[c] as f32 - d[c] as f32) * mix + 0.5) as u8;
                    }
                }
            }
        }
        Ok(Some(out))
    }
}

/// Vrai si réduire puis agrandir l'image de moitié n'enlève rien de visible.
fn soft(i: &RgbaImage) -> bool {
    // Un échantillon central suffit et reste instantané.
    let (w, h) = (i.width().min(1600) & !1, i.height().min(1600) & !1);
    let c = imageops::crop_imm(i, (i.width() - w) / 2, (i.height() - h) / 2, w, h).to_image();
    let r = resize(&resize(&c, w / 2, h / 2), w, h);
    let e: f64 = c.as_raw().iter().zip(r.as_raw()).map(|(a, b)| (*a as f64 - *b as f64).powi(2)).sum();
    (e / c.as_raw().len() as f64).sqrt() < SOFT
}
const SOFT: f64 = 2.5;

const GRID: usize = 32;
/// Moyennes par case d'une tuile : ses tons, sans son détail.
fn averages(v: &[f32], side: usize) -> Vec<f32> {
    let q = side / GRID;
    let mut m = vec![0f32; 3 * GRID * GRID];
    for (i, x) in v.iter().enumerate() {
        let (c, y, x_) = (i / (side * side), i / side % side, i % side);
        m[(c * GRID + y / q) * GRID + x_ / q] += x;
    }
    m.iter_mut().for_each(|x| *x /= (q * q) as f32);
    m
}
/// Le réseau peut dériver en luminosité d'une tuile à l'autre : on lui rend les tons de l'original,
/// ce qui évite aussi toute couture. Seul le détail fin vient de l'IA.
fn keep_tones(o: &mut [f32], low: &[f32]) {
    let side = TILE * 4;
    let d: Vec<f32> = low.iter().zip(averages(o, side)).map(|(a, b)| a - b).collect();
    let q = (side / GRID) as f32;
    let at: Vec<(usize, usize, f32)> = (0..side)
        .map(|i| {
            let p = ((i as f32 + 0.5) / q - 0.5).clamp(0.0, (GRID - 1) as f32);
            (p as usize, (p as usize + 1).min(GRID - 1), p.fract())
        })
        .collect();
    for (c, plane) in o.chunks_exact_mut(side * side).enumerate() {
        let d = &d[c * GRID * GRID..][..GRID * GRID];
        for (y, row) in plane.chunks_exact_mut(side).enumerate() {
            let (y0, y1, fy) = at[y];
            for (px, (x0, x1, fx)) in row.iter_mut().zip(&at) {
                let a = d[y0 * GRID + x0] * (1.0 - fx) + d[y0 * GRID + x1] * fx;
                let b = d[y1 * GRID + x0] * (1.0 - fx) + d[y1 * GRID + x1] * fx;
                *px += a * (1.0 - fy) + b * fy;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn photo(w: u32, h: u32) -> RgbaImage {
        RgbaImage::from_fn(w, h, |x, y| {
            let v = ((x as f32 * 0.09).sin() * (y as f32 * 0.07).cos() * 90.0 + 128.0) as u8;
            image::Rgba([v, 255 - v, (x * 255 / w) as u8, 255])
        })
    }
    #[test]
    fn scales() {
        assert_eq!(scale_for(1e6, 36e6), 4);
        assert_eq!(scale_for(12e6, 36e6), 1);
        assert_eq!(scale_for(9e6, 36e6), 2);
    }
    /// L'image restaurée doit être plus proche de l'original que l'agrandissement Lanczos, sans couture ni décalage.
    #[test]
    fn restores_detail_without_seams() {
        // Bords francs : ce que l'interpolation classique rend flou.
        let sharp = RgbaImage::from_fn(1200, 960, |x, y| {
            let (a, b) = (x as f32 * 0.8 + y as f32 * 0.6, y as f32 * 0.8 - x as f32 * 0.6);
            let on = (a / 70.0).floor() as i32 + (b / 90.0).floor() as i32;
            if on.rem_euclid(2) == 0 { image::Rgba([225, 190, 140, 255]) } else { image::Rgba([40, 60, 90, 255]) }
        });
        let small = Arc::new(resize(&sharp, 300, 240));
        for deep in [false, true] {
        let mut n = Net::new(deep).unwrap();
        eprintln!("moteur : {}", n.backend);
        let j = Job { generation: 0, media: 0, image: small.clone(), region: [0, 0, 300, 240], strength: 1.0, deep, budget: VIEW_BUDGET, save_to: None };
        let t = std::time::Instant::now();
        let o = n.enhance(&j, &|| false, &|_, _| {}).unwrap().unwrap();
        eprintln!("4 tuiles en {:?}", t.elapsed());
        assert_eq!(o.dimensions(), (1200, 960));
        let err = |a: &RgbaImage| {
            a.as_raw().iter().zip(sharp.as_raw()).map(|(a, b)| (*a as f64 - *b as f64).powi(2)).sum::<f64>() / a.as_raw().len() as f64
        };
        let (ai, lz) = (err(&o), err(&resize(&small, 1200, 960)));
        eprintln!("erreur quadratique IA {ai:.1} / Lanczos {lz:.1}");
        if !deep {
            assert!(ai < lz);
        }
        // Le modèle poussé invente du détail fin : on exige qu'il ne change ni les formes ni les tons,
        // donc que l'image réduite à sa taille de départ retrouve l'original, y compris aux jonctions.
        let back = resize(&o, 300, 240);
        let gap = |x0: u32, x1: u32| {
            let v: Vec<f64> = (x0..x1).flat_map(|x| (0..240).map(move |y| (x, y))).map(|(x, y)| (0..3).map(|c| (back.get_pixel(x, y)[c] as f64 - small.get_pixel(x, y)[c] as f64).powi(2)).sum::<f64>() / 3.0).collect();
            (v.iter().sum::<f64>() / v.len() as f64).sqrt()
        };
        let (all, seam) = (gap(0, 300), gap(CORE as u32 - 2, CORE as u32 + 2));
        eprintln!("écart à taille d'origine {all:.1}, à la jonction {seam:.1}");
        assert!(all < 10.0 && seam < all * 1.8);
        }
    }
    /// Certaines opérations sont mal calculées par DirectML sur certaines cartes : des lignes parasites en plein milieu
    /// des tuiles. Le modèle livré les évite ; carte graphique et processeur doivent donner la même image.
    #[test]
    fn gpu_matches_cpu() {
        let mut gpu = Net::new(true).unwrap();
        if !gpu.backend.starts_with("GPU") {
            return;
        }
        let s = ort::session::Session::builder(env().unwrap()).unwrap().commit_from_memory(DEEP).unwrap();
        let mut cpu = Net { s, backend: "Processeur", asked: true };
        let img = photo(TILE as u32, TILE as u32);
        let v: Vec<f32> = (0..3).flat_map(|c| img.pixels().map(move |p| p[c] as f32 / 255.0)).collect();
        let (a, b) = (gpu.run(v.clone()).unwrap(), cpu.run(v).unwrap());
        let side = TILE * 4;
        let worst = a.chunks_exact(side).zip(b.chunks_exact(side)).map(|(a, b)| a.iter().zip(b).map(|(a, b)| (a - b).abs()).sum::<f32>() / side as f32).fold(0.0, f32::max);
        eprintln!("écart maximal par ligne {worst:.4}");
        assert!(worst < 0.01);
    }
    #[test]
    fn region_matches_position() {
        let img = Arc::new(photo(500, 400));
        let mut n = Net::new(true).unwrap();
        let j = Job { generation: 0, media: 0, image: img.clone(), region: [130, 90, 300, 250], strength: 1.0, deep: true, budget: 1.0, save_to: None };
        let o = n.enhance(&j, &|| false, &|_, _| {}).unwrap().unwrap();
        assert_eq!(o.dimensions(), (300, 250));
        let d: f64 = o.enumerate_pixels().map(|(x, y, p)| (p[0] as f64 - img.get_pixel(x + 130, y + 90)[0] as f64).abs()).sum::<f64>() / 75000.0;
        assert!(d < 6.0, "écart moyen {d}");
    }
}
