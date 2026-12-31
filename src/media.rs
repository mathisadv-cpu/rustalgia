//! Décodage des images, métadonnées et indexation des dossiers.
use crate::db::{Db, Kind, Media};
use chrono::{Datelike, Local, NaiveDate, NaiveDateTime};
use image::{DynamicImage, ImageDecoder, ImageReader, RgbaImage};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed}};

pub const PHOTO_EXT: &[&str] = &[
    "jpg", "jpeg", "jpe", "jfif", "png", "gif", "webp", "bmp", "tif", "tiff", "ico", "tga", "qoi", "hdr", "heic", "heif",
    "avif", "jxl", "dng", "cr2", "cr3", "nef", "arw", "orf", "rw2", "raf", "pef", "srw",
];
pub const VIDEO_EXT: &[&str] = &[
    "mp4", "m4v", "mkv", "webm", "mov", "avi", "wmv", "flv", "f4v", "mpg", "mpeg", "m2v", "m2ts", "mts", "ts", "vob",
    "ogv", "ogm", "3gp", "3g2", "asf", "rm", "rmvb", "divx", "mxf", "dv", "mpv", "y4m", "wtv", "nut",
];
pub const SUB_EXT: &[&str] = &["srt", "ass", "ssa", "vtt", "sub", "idx", "sup", "smi", "lrc", "ttml"];

pub fn ext(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}
pub fn kind_of(p: &Path) -> Option<Kind> {
    let e = ext(p);
    if PHOTO_EXT.contains(&e.as_str()) {
        Some(Kind::Photo)
    } else if VIDEO_EXT.contains(&e.as_str()) {
        Some(Kind::Video)
    } else {
        None
    }
}
pub fn now() -> i64 {
    Local::now().naive_local().and_utc().timestamp()
}
pub fn dt(t: i64) -> NaiveDateTime {
    chrono::DateTime::from_timestamp(t, 0).unwrap_or_default().naive_utc()
}
fn stamp(t: std::time::SystemTime) -> i64 {
    chrono::DateTime::<Local>::from(t).naive_local().and_utc().timestamp()
}

/// Cherche une date AAAAMMJJ (séparateurs - _ . tolérés) et éventuellement HHMMSS dans un nom de fichier.
pub fn date_in_name(name: &str) -> Option<i64> {
    let b = name.as_bytes();
    let num = |i: usize, n: usize| -> Option<u32> {
        let s = b.get(i..i + n)?;
        s.iter().all(u8::is_ascii_digit).then(|| std::str::from_utf8(s).ok()?.parse().ok())?
    };
    let sep = |i: usize| b.get(i).is_some_and(|c| b"-_. ".contains(c)) as usize;
    for i in 0..b.len().saturating_sub(7) {
        if i > 0 && b[i - 1].is_ascii_digit() {
            continue;
        }
        let Some(y) = num(i, 4).filter(|y| (1990..=2100).contains(y)) else { continue };
        let j = i + 4 + sep(i + 4);
        let Some(m) = num(j, 2) else { continue };
        let k = j + 2 + sep(j + 2);
        let Some(d) = num(k, 2).and_then(|d| NaiveDate::from_ymd_opt(y as i32, m, d)) else { continue };
        let mut e = k + 2;
        // Une suite de chiffres plus longue n'est pas une date mais un identifiant.
        let glued = b.get(e).is_some_and(u8::is_ascii_digit);
        e += sep(e);
        let time = (|| {
            let h = num(e, 2)?;
            let e = e + 2;
            let e = e + sep(e);
            let mi = num(e, 2)?;
            let e = e + 2;
            let e = e + sep(e);
            d.and_hms_opt(h, mi, num(e, 2)?)
        })();
        if glued && time.is_none() {
            continue;
        }
        return Some(time.or_else(|| d.and_hms_opt(12, 0, 0))?.and_utc().timestamp());
    }
    None
}

struct Exif {
    taken: Option<i64>,
    camera: String,
    exposure: String,
    gps: Option<(f64, f64)>,
}

fn read_exif(p: &Path) -> Option<Exif> {
    use exif::{In, Tag, Value};
    let f = std::fs::File::open(p).ok()?;
    // Beaucoup de logiciels écrivent un EXIF légèrement hors norme : on garde les champs lisibles.
    let x = exif::Reader::new()
        .continue_on_error(true)
        .read_from_container(&mut std::io::BufReader::new(f))
        .or_else(|e| e.distill_partial_result(|_| {}))
        .ok()?;
    let txt = |t: Tag| {
        x.get_field(t, In::PRIMARY)
            .map(|f| f.display_value().to_string().replace('"', "").trim().trim_end_matches([',', ' ']).to_string())
            .unwrap_or_default()
    };
    let taken = [Tag::DateTimeOriginal, Tag::DateTimeDigitized, Tag::DateTime].iter().find_map(|t| {
        let f = x.get_field(*t, In::PRIMARY)?;
        let Value::Ascii(v) = &f.value else { return None };
        let d = exif::DateTime::from_ascii(v.first()?).ok()?;
        NaiveDate::from_ymd_opt(d.year as i32, d.month as u32, d.day as u32)?
            .and_hms_opt(d.hour as u32, d.minute as u32, d.second as u32)
            .filter(|d| d.year() > 1900)
            .map(|d| d.and_utc().timestamp())
    });
    let coord = |t: Tag, r: Tag, neg: char| -> Option<f64> {
        let Value::Rational(v) = &x.get_field(t, In::PRIMARY)?.value else { return None };
        let g = |i: usize| v.get(i).map(|r| r.to_f64()).filter(|v| v.is_finite()).unwrap_or(0.0);
        let d = g(0) + g(1) / 60.0 + g(2) / 3600.0;
        Some(if txt(r).starts_with(neg) { -d } else { d })
    };
    let gps = coord(Tag::GPSLatitude, Tag::GPSLatitudeRef, 'S')
        .zip(coord(Tag::GPSLongitude, Tag::GPSLongitudeRef, 'W'))
        .filter(|(a, b)| (*a != 0.0 || *b != 0.0) && a.abs() <= 90.0 && b.abs() <= 180.0);
    let (make, model) = (txt(Tag::Make), txt(Tag::Model));
    let camera = if model.to_lowercase().starts_with(&make.to_lowercase()) { model } else { format!("{make} {model}").trim().into() };
    let mut e = vec![];
    for (t, pre, suf) in [
        (Tag::FNumber, "f/", ""),
        (Tag::ExposureTime, "", " s"),
        (Tag::FocalLength, "", " mm"),
        (Tag::PhotographicSensitivity, "ISO ", ""),
    ] {
        let v = txt(t);
        if !v.is_empty() {
            e.push(format!("{pre}{v}{suf}"));
        }
    }
    Some(Exif { taken, camera, exposure: e.join("  ·  "), gps })
}

/// Base des villes : chargée au premier besoin, libérée à la fin de l'indexation.
static GEO: std::sync::Mutex<Option<Arc<reverse_geocoder::ReverseGeocoder>>> = std::sync::Mutex::new(None);
fn place_of(lat: f64, lon: f64) -> String {
    let g = GEO.lock().unwrap().get_or_insert_with(|| Arc::new(reverse_geocoder::ReverseGeocoder::new())).clone();
    let r = g.search((lat, lon)).record;
    format!("{}, {}", r.name, r.cc)
}

pub fn inspect(p: &Path) -> Option<Media> {
    let kind = kind_of(p)?;
    let md = std::fs::metadata(p).ok()?;
    let mtime = stamp(md.modified().ok()?);
    let ex = if kind == Kind::Photo { read_exif(p) } else { None };
    let (mut w, mut h) = (0, 0);
    if kind == Kind::Photo
        && let Ok(r) = ImageReader::open(p).and_then(|r| r.with_guessed_format())
        && let Ok(mut d) = r.into_decoder()
    {
        (w, h) = d.dimensions();
        use image::metadata::Orientation::*;
        if matches!(d.orientation(), Ok(Rotate90 | Rotate270 | Rotate90FlipH | Rotate270FlipH)) {
            (w, h) = (h, w);
        }
    }
    let name = p.file_name()?.to_string_lossy().into_owned();
    let taken = ex.as_ref().and_then(|e| e.taken).or_else(|| date_in_name(&name)).unwrap_or(mtime);
    let gps = ex.as_ref().and_then(|e| e.gps);
    Some(Media {
        id: 0,
        path: p.to_path_buf(),
        size: md.len() as i64,
        mtime,
        taken,
        kind,
        w,
        h,
        duration: 0.0,
        place: gps.map(|g| place_of(g.0, g.1)).unwrap_or_default(),
        lat: gps.map(|g| g.0),
        lon: gps.map(|g| g.1),
        camera: ex.as_ref().map(|e| e.camera.clone()).unwrap_or_default(),
        exposure: ex.map(|e| e.exposure).unwrap_or_default(),
        fav: false,
        archived: false,
        trashed: None,
        note: String::new(),
    })
}

/// Décode une image, orientation EXIF appliquée : décodeurs Rust, puis codecs Windows (HEIC, RAW), puis FFmpeg.
pub fn decode(p: &Path) -> Result<RgbaImage, String> {
    let native = || -> image::ImageResult<RgbaImage> {
        let mut r = ImageReader::open(p)?.with_guessed_format()?;
        let mut l = image::Limits::default();
        l.max_alloc = Some(2 << 30);
        r.limits(l);
        let mut d = r.into_decoder()?;
        let o = d.orientation()?;
        let mut i = DynamicImage::from_decoder(d)?;
        i.apply_orientation(o);
        Ok(i.into_rgba8())
    };
    // Les RAW sont des conteneurs TIFF : le décodeur TIFF n'en lirait que la vignette.
    let raw = ["dng", "cr2", "cr3", "nef", "arw", "orf", "rw2", "raf", "pef", "srw"].contains(&ext(p).as_str());
    let first = if raw { Err("RAW".to_string()) } else { native().map_err(|e| e.to_string()) };
    first
        .or_else(|e| wic(p).map_err(|_| e))
        .or_else(|e| crate::mpv::grab(p, 0.0, 0).map(|g| g.image).map_err(|_| e))
}

fn wic(p: &Path) -> windows::core::Result<RgbaImage> {
    use windows::Win32::{Foundation::GENERIC_READ, Graphics::Imaging::*, System::Com::*};
    use windows::core::HSTRING;
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let d = f.CreateDecoderFromFilename(&HSTRING::from(p), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
        let fr = d.GetFrame(0)?;
        let c = f.CreateFormatConverter()?;
        c.Initialize(&fr, &GUID_WICPixelFormat32bppRGBA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let (mut w, mut h) = (0, 0);
        c.GetSize(&mut w, &mut h)?;
        let mut b = vec![0u8; w as usize * h as usize * 4];
        c.CopyPixels(std::ptr::null(), w * 4, &mut b)?;
        RgbaImage::from_raw(w, h, b).ok_or_else(windows::core::Error::empty)
    }
}

pub fn resize(i: &RgbaImage, w: u32, h: u32) -> RgbaImage {
    use fast_image_resize as f;
    let (w, h) = (w.max(1), h.max(1));
    if i.dimensions() == (w, h) {
        return i.clone();
    }
    let go = || -> Option<RgbaImage> {
        let src = f::images::ImageRef::new(i.width(), i.height(), i.as_raw(), f::PixelType::U8x4).ok()?;
        let mut dst = f::images::Image::new(w, h, f::PixelType::U8x4);
        let o = f::ResizeOptions::new().resize_alg(f::ResizeAlg::Convolution(f::FilterType::Lanczos3));
        f::Resizer::new().resize(&src, &mut dst, &o).ok()?;
        RgbaImage::from_raw(w, h, dst.into_vec())
    };
    go().unwrap_or_else(|| image::imageops::resize(i, w, h, image::imageops::FilterType::Triangle))
}
pub fn fit(i: &RgbaImage, mw: u32, mh: u32) -> RgbaImage {
    let s = (mw as f64 / i.width() as f64).min(mh as f64 / i.height() as f64).min(1.0);
    resize(i, (i.width() as f64 * s).round() as u32, (i.height() as f64 * s).round() as u32)
}

pub fn save(i: &RgbaImage, p: &Path) -> Result<(), String> {
    let e = ext(p);
    if e == "jpg" || e == "jpeg" {
        let f = std::fs::File::create(p).map_err(|e| e.to_string())?;
        let rgb = DynamicImage::ImageRgba8(i.clone()).into_rgb8();
        image::codecs::jpeg::JpegEncoder::new_with_quality(std::io::BufWriter::new(f), 95)
            .encode_image(&rgb)
            .map_err(|e| e.to_string())
    } else {
        i.save(p).map_err(|e| e.to_string())
    }
}

/// Chemin libre « nom<suffixe>.ext », « nom<suffixe> (2).ext », … : n'écrase jamais un fichier.
pub fn free_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let mut p = dir.join(format!("{stem}.{ext}"));
    let mut n = 2;
    while p.exists() {
        p = dir.join(format!("{stem} ({n}).{ext}"));
        n += 1;
    }
    p
}

#[derive(Default)]
pub struct ScanState {
    pub running: AtomicBool,
    pub again: AtomicBool,
    pub done: AtomicUsize,
    pub total: AtomicUsize,
    pub changed: AtomicBool,
}

pub fn scan(folders: Vec<PathBuf>, st: Arc<ScanState>, ctx: egui::Context) {
    if st.running.swap(true, Relaxed) {
        st.again.store(true, Relaxed);
        return;
    }
    std::thread::spawn(move || {
        if let Err(e) = scan_inner(&folders, &st, &ctx) {
            eprintln!("indexation : {e}");
        }
        *GEO.lock().unwrap() = None;
        st.running.store(false, Relaxed);
        st.changed.store(true, Relaxed);
        ctx.request_repaint();
    });
}

fn scan_inner(folders: &[PathBuf], st: &ScanState, ctx: &egui::Context) -> Result<(), String> {
    let db = Db::open().map_err(|e| e.to_string())?;
    let old = db.stamps().map_err(|e| e.to_string())?;
    st.done.store(0, Relaxed);
    st.total.store(0, Relaxed);
    let mut seen = std::collections::HashSet::new();
    let mut todo = vec![];
    // Racines entièrement lisibles : les seules où l'absence d'un fichier est une certitude.
    let mut reliable = vec![];
    for root in folders.iter().filter(|r| r.is_dir()) {
        let mut ok = true;
        let it = walkdir::WalkDir::new(root).into_iter().filter_entry(|e| {
            let n = e.file_name().to_string_lossy();
            e.depth() == 0 || !(n.starts_with('.') || n.starts_with('$') || n == "node_modules")
        });
        for e in it {
            let Ok(e) = e else { ok = false; continue };
            if !e.file_type().is_file() || kind_of(e.path()).is_none() || !seen.insert(e.path().to_path_buf()) {
                continue;
            }
            let Ok(md) = e.metadata() else { continue };
            let m = md.modified().map(stamp).unwrap_or(0);
            match old.get(e.path()) {
                Some((a, b, missing)) if (*a - m).abs() % 3600 < 2 && *b == md.len() as i64 => {
                    if *missing {
                        let _ = db.set_present(e.path());
                    }
                }
                _ => todo.push(e.path().to_path_buf()),
            }
        }
        if ok {
            reliable.push(root);
        }
    }
    for p in old.keys().filter(|p| !seen.contains(*p)) {
        let covered = folders.iter().any(|f| p.starts_with(f));
        if !covered || reliable.iter().any(|r| p.starts_with(r)) {
            let _ = db.set_missing(p);
        }
    }
    st.total.store(todo.len(), Relaxed);
    st.changed.store(true, Relaxed);
    let next = AtomicUsize::new(0);
    let (tx, rx) = crossbeam_channel::bounded::<Media>(256);
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, 8);
    std::thread::scope(|s| {
        for _ in 0..threads {
            let (tx, next, todo) = (tx.clone(), &next, &todo);
            s.spawn(move || {
                while let Some(p) = todo.get(next.fetch_add(1, Relaxed)) {
                    if let Some(m) = inspect(p) {
                        let _ = tx.send(m);
                    }
                    st.done.fetch_add(1, Relaxed);
                }
            });
        }
        drop(tx);
        while let Ok(first) = rx.recv() {
            let _ = db.0.execute_batch("BEGIN");
            let _ = db.upsert(&first);
            for m in rx.try_iter().take(500) {
                let _ = db.upsert(&m);
            }
            let _ = db.0.execute_batch("COMMIT");
            st.changed.store(true, Relaxed);
            ctx.request_repaint();
        }
    });
    Ok(())
}

/// Groupes de fichiers strictement identiques (taille puis SHA-256).
pub fn duplicates(items: Vec<(i64, PathBuf, i64)>) -> Vec<Vec<i64>> {
    use sha2::Digest;
    use std::collections::HashMap;
    let mut by_size: HashMap<i64, Vec<(i64, PathBuf)>> = HashMap::new();
    for (id, p, s) in items {
        by_size.entry(s).or_default().push((id, p));
    }
    let mut out = vec![];
    for (_, g) in by_size.into_iter().filter(|(s, g)| *s > 0 && g.len() > 1) {
        let mut h: HashMap<Vec<u8>, Vec<i64>> = HashMap::new();
        for (id, p) in g {
            let Ok(mut f) = std::fs::File::open(&p) else { continue };
            let (mut d, mut buf) = (sha2::Sha256::new(), vec![0u8; 1 << 20]);
            let ok = loop {
                match std::io::Read::read(&mut f, &mut buf) {
                    Ok(0) => break true,
                    Ok(n) => d.update(&buf[..n]),
                    Err(_) => break false,
                }
            };
            if ok {
                h.entry(d.finalize().to_vec()).or_default().push(id);
            }
        }
        out.extend(h.into_values().filter(|v| v.len() > 1));
    }
    out
}

pub fn month(m: u32) -> &'static str {
    ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"]
        [(m as usize - 1).min(11)]
}
pub fn long_date(t: i64) -> String {
    let d = dt(t);
    let j = ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"][d.weekday().num_days_from_monday() as usize];
    format!("{j} {} {} {}", d.day(), month(d.month()), d.year())
}
/// Minuscules sans accents, pour la recherche.
pub fn fold(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'â' | 'ä' | 'á' | 'ã' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' | 'í' => 'i',
            'ô' | 'ö' | 'ó' => 'o',
            'û' | 'ü' | 'ù' | 'ú' => 'u',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

pub fn data_thumb(n: &str) -> PathBuf {
    static D: OnceLock<PathBuf> = OnceLock::new();
    D.get_or_init(|| crate::db::data_dir().join("thumbs")).join(format!("{n}.jpg"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dates_in_names() {
        let t = |s: &str| date_in_name(s).map(|t| dt(t).to_string());
        assert_eq!(t("IMG_20230514_183005.jpg").unwrap(), "2023-05-14 18:30:05");
        assert_eq!(t("Screenshot 2024-02-29 at 08.09.10.png").unwrap(), "2024-02-29 12:00:00");
        assert_eq!(t("2021-12-31 23-59-58.mp4").unwrap(), "2021-12-31 23:59:58");
        assert_eq!(t("20230514183005.jpg").unwrap(), "2023-05-14 18:30:05");
        assert_eq!(t("DSC_0042.jpg"), None);
        assert_eq!(t("2023051.jpg"), None);
        assert_eq!(t("202399991234567.jpg"), None);
    }
    /// Sous-IFD Exif suivi d'un pointeur interdit par la norme, comme en produisent certains logiciels.
    #[test]
    fn tolerates_sloppy_exif() {
        let mut t = b"MM\0*\0\0\0\x08".to_vec();
        t.extend(b"\0\x01\x87\x69\0\x04\0\0\0\x01\0\0\0\x1a\0\0\0\0"); // IFD0 : pointeur vers 26
        t.extend(b"\0\x01\x90\x03\0\x02\0\0\0\x14\0\0\0\x2c\0\0\0\x07"); // Exif : date en 44, « suite » invalide
        t.extend(b"2019:07:04 10:20:30\0");
        let p = std::env::temp_dir().join(format!("rustalgia-e{}.tif", std::process::id()));
        std::fs::write(&p, t).unwrap();
        let e = read_exif(&p);
        std::fs::remove_file(&p).unwrap();
        assert_eq!(dt(e.unwrap().taken.unwrap()).to_string(), "2019-07-04 10:20:30");
    }
    #[test]
    fn never_overwrites() {
        let d = std::env::temp_dir().join(format!("rustalgia-t{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let a = free_path(&d, "x", "jpg");
        std::fs::write(&a, b"1").unwrap();
        assert_ne!(free_path(&d, "x", "jpg"), a);
        std::fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn finds_duplicates() {
        let d = std::env::temp_dir().join(format!("rustalgia-d{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let v: Vec<_> = [("a", "same"), ("b", "same"), ("c", "diff")]
            .iter()
            .enumerate()
            .map(|(i, (n, c))| {
                std::fs::write(d.join(n), c).unwrap();
                (i as i64, d.join(n), 4)
            })
            .collect();
        let mut g = duplicates(v);
        g[0].sort();
        assert_eq!(g, vec![vec![0, 1]]);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
