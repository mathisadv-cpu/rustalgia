//! Vignettes : cache disque, décodage en arrière-plan et textures limitées en mémoire.
use crate::{db::{Db, Kind, Media}, media, mpv};
use crossbeam_channel::{Receiver, Sender, unbounded};
use egui::{ColorImage, TextureHandle, TextureOptions};
use sha2::Digest;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};

const SIDE: u32 = 400;
const BUDGET: usize = 96 << 20;

type Queue = Arc<(Mutex<Vec<(i64, PathBuf, i64)>>, Condvar)>;

pub struct Thumbs {
    photos: Queue,
    videos: Queue,
    rx: Receiver<(i64, Option<ColorImage>)>,
    tex: HashMap<i64, (TextureHandle, u64, usize)>,
    pending: HashSet<i64>,
    pub failed: HashSet<i64>,
    tick: u64,
    bytes: usize,
    /// Une vidéo vient de révéler ses dimensions ou sa date.
    pub meta: Arc<std::sync::atomic::AtomicBool>,
}

fn file(p: &std::path::Path, m: i64) -> PathBuf {
    let h = sha2::Sha256::digest(format!("{}|{m}", p.to_string_lossy()));
    let n: String = h.iter().take(12).map(|b| format!("{b:02x}")).collect();
    media::data_thumb(&n)
}
pub fn color(i: &image::RgbaImage) -> ColorImage {
    ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], i.as_raw())
}

fn make(db: &Option<Db>, p: &std::path::Path, m: i64, video: bool, meta: &std::sync::atomic::AtomicBool, cache: &Sender<(PathBuf, image::RgbImage)>) -> Option<ColorImage> {
    let f = file(p, m);
    if let Ok(i) = image::open(&f) {
        return Some(color(&i.into_rgba8()));
    }
    let i = if video {
        let g = mpv::grab(p, 0.1, SIDE).ok()?;
        if let Some(d) = db {
            let named = p.file_name().and_then(|n| media::date_in_name(&n.to_string_lossy())).is_some();
            let _ = d.video_info(p, g.w, g.h, g.duration, g.created.filter(|_| !named));
            meta.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        g.image
    } else {
        let i = media::decode(p).ok()?;
        if let Some(d) = db
            && ["heic", "heif", "avif", "jxl", "dng", "cr2", "cr3", "nef", "arw", "orf", "rw2", "raf", "pef", "srw"]
                .contains(&media::ext(p).as_str())
        {
            let _ = d.image_size(p, i.width(), i.height());
            meta.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        media::fit(&i, SIDE, SIDE)
    };
    // Fond sombre sous la transparence : le cache est en JPEG.
    let mut rgb = image::RgbImage::new(i.width(), i.height());
    for (d, s) in rgb.pixels_mut().zip(i.pixels()) {
        let a = s[3] as u32;
        d.0 = [0, 1, 2].map(|c| ((s[c] as u32 * a + 0x30 * (255 - a)) / 255) as u8);
    }
    let out = ColorImage::from_rgb([rgb.width() as usize, rgb.height() as usize], rgb.as_raw());
    let _ = cache.send((f, rgb));
    Some(out)
}

/// Écrit le cache à part : un disque lent ou un antivirus ne retarde jamais l'affichage.
fn store((f, rgb): (PathBuf, image::RgbImage)) {
    let tmp = f.with_extension("tmp");
    if let Ok(o) = std::fs::File::create(&tmp)
        && image::codecs::jpeg::JpegEncoder::new_with_quality(std::io::BufWriter::new(o), 88).encode_image(&rgb).is_ok()
    {
        let _ = std::fs::rename(&tmp, &f);
    }
}

impl Thumbs {
    pub fn new(ctx: &egui::Context) -> Self {
        let (tx, rx) = unbounded();
        let (photos, videos): (Queue, Queue) = Default::default();
        let meta = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let n = std::thread::available_parallelism().map(|n| n.get() / 2).unwrap_or(2).clamp(2, 4);
        let (cache, writes) = crossbeam_channel::bounded(256);
        std::thread::spawn(move || writes.into_iter().for_each(store));
        let spawn = |q: &Queue, video: bool, tx: &Sender<_>| {
            let (q, tx, ctx, meta, cache) = (q.clone(), tx.clone(), ctx.clone(), meta.clone(), cache.clone());
            std::thread::spawn(move || {
                let db = Db::open().ok();
                loop {
                    let (id, p, m) = {
                        let mut g = q.0.lock().unwrap();
                        loop {
                            // Dernier demandé, premier servi : ce qui est à l'écran passe avant.
                            if let Some(j) = g.pop() {
                                break j;
                            }
                            g = q.1.wait(g).unwrap();
                        }
                    };
                    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| make(&db, &p, m, video, &meta, &cache)));
                    if tx.send((id, r.ok().flatten())).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            });
        };
        (0..n).for_each(|_| spawn(&photos, false, &tx));
        (0..1).for_each(|_| spawn(&videos, true, &tx));
        Self { photos, videos, rx, tex: HashMap::new(), pending: HashSet::new(), failed: HashSet::new(), tick: 0, bytes: 0, meta }
    }

    pub fn begin(&mut self, ctx: &egui::Context) {
        self.tick += 1;
        for (id, i) in self.rx.try_iter().take(16) {
            self.pending.remove(&id);
            let Some(i) = i else {
                self.failed.insert(id);
                continue;
            };
            let b = i.width() * i.height() * 4;
            let o = TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear));
            let t = ctx.load_texture("vignette", i, o);
            if let Some(o) = self.tex.insert(id, (t, self.tick, b)) {
                self.bytes -= o.2;
            }
            self.bytes += b;
        }
        if !self.rx.is_empty() {
            ctx.request_repaint();
        }
        if !self.pending.is_empty() {
            ctx.request_repaint_after_secs(0.25);
        }
        if self.bytes > BUDGET {
            let mut v: Vec<_> = self.tex.iter().filter(|t| t.1.1 + 2 < self.tick).map(|(k, t)| (t.1, *k)).collect();
            v.sort_unstable();
            for (_, k) in v {
                if self.bytes < BUDGET * 3 / 4 {
                    break;
                }
                self.bytes -= self.tex.remove(&k).unwrap().2;
            }
        }
        // Oublie les demandes devenues hors écran après un défilement rapide.
        for q in [&self.photos, &self.videos] {
            let mut g = q.0.lock().unwrap();
            if g.len() > 300 {
                let n = g.len() - 200;
                for (id, ..) in g.drain(..n) {
                    self.pending.remove(&id);
                }
            }
        }
    }
    /// Rend la mémoire des vignettes qui ne sont pas affichées (ouverture de la visionneuse).
    pub fn trim(&mut self) {
        let t = self.tick;
        self.tex.retain(|_, x| x.1 + 2 >= t);
        self.bytes = self.tex.values().map(|x| x.2).sum();
    }
    pub fn get(&mut self, m: &Media) -> Option<egui::TextureId> {
        if let Some(t) = self.tex.get_mut(&m.id) {
            t.1 = self.tick;
            return Some(t.0.id());
        }
        if !self.failed.contains(&m.id) && self.pending.insert(m.id) {
            let q = if m.kind == Kind::Video { &self.videos } else { &self.photos };
            q.0.lock().unwrap().push((m.id, m.path.clone(), m.mtime));
            q.1.notify_one();
        }
        None
    }
}
