//! Liaison minimale avec libmpv (chargée à la demande) : lecteur OpenGL et captures logicielles.
use image::RgbaImage;
use libloading::Library;
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

#[repr(C)]
struct Param {
    kind: c_int,
    data: *mut c_void,
}
#[repr(C)]
struct Event {
    id: c_int,
    error: c_int,
    user: u64,
    data: *mut c_void,
}
#[repr(C)]
struct EventProp {
    name: *const c_char,
    format: c_int,
    data: *mut c_void,
}
#[repr(C)]
struct EndFile {
    reason: c_int,
    error: c_int,
}
#[repr(C)]
struct GlInit {
    get: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
    ctx: *mut c_void,
}
#[repr(C)]
struct GlFbo {
    fbo: c_int,
    w: c_int,
    h: c_int,
    format: c_int,
}
type H = *mut c_void;

macro_rules! api {
    ($($n:ident: fn($($a:ty),*) $(-> $r:ty)?;)*) => {
        struct Api { $($n: unsafe extern "C" fn($($a),*) $(-> $r)?,)* _lib: Library }
        impl Api {
            unsafe fn load(lib: Library) -> Result<Self, libloading::Error> {
                unsafe { Ok(Self { $($n: *lib.get(concat!("mpv_", stringify!($n), "\0").as_bytes())?,)* _lib: lib }) }
            }
        }
    };
}
api! {
    create: fn() -> H;
    initialize: fn(H) -> c_int;
    terminate_destroy: fn(H);
    set_option_string: fn(H, *const c_char, *const c_char) -> c_int;
    set_property_string: fn(H, *const c_char, *const c_char) -> c_int;
    get_property_string: fn(H, *const c_char) -> *mut c_char;
    observe_property: fn(H, u64, *const c_char, c_int) -> c_int;
    command: fn(H, *const *const c_char) -> c_int;
    command_async: fn(H, u64, *const *const c_char) -> c_int;
    wait_event: fn(H, f64) -> *const Event;
    error_string: fn(c_int) -> *const c_char;
    free: fn(*mut c_void);
    render_context_create: fn(*mut H, H, *const Param) -> c_int;
    render_context_set_update_callback: fn(H, Option<unsafe extern "C" fn(*mut c_void)>, *mut c_void);
    render_context_update: fn(H) -> u64;
    render_context_render: fn(H, *const Param) -> c_int;
    render_context_report_swap: fn(H);
    render_context_free: fn(H);
}

/// Dossier des bibliothèques natives : à côté de l'exécutable, sinon `vendor/` en développement.
pub fn native(name: &str) -> PathBuf {
    let exe = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join(name)));
    match exe {
        Some(p) if p.exists() => p,
        _ => Path::new(env!("CARGO_MANIFEST_DIR")).join("vendor").join(name),
    }
}

fn api() -> Result<&'static Api, String> {
    static A: OnceLock<Result<Api, String>> = OnceLock::new();
    A.get_or_init(|| unsafe {
        let l = Library::new(native("libmpv-2.dll")).map_err(|e| format!("libmpv introuvable : {e}"))?;
        Api::load(l).map_err(|e| e.to_string())
    })
    .as_ref()
    .map_err(Clone::clone)
}

fn cs(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap()
}

struct Core {
    a: &'static Api,
    h: H,
}
impl Core {
    fn new(opts: &[(&str, &str)]) -> Result<Self, String> {
        let a = api()?;
        let h = unsafe { (a.create)() };
        if h.is_null() {
            return Err("création du lecteur impossible".into());
        }
        let c = Self { a, h };
        for (k, v) in [
            ("config", "no"), ("load-scripts", "no"), ("ytdl", "no"), ("osc", "no"), ("terminal", "no"),
            ("input-default-bindings", "no"), ("input-vo-keyboard", "no"), ("vo", "libmpv"), ("idle", "yes"),
        ].iter().chain(opts) {
            unsafe { (a.set_option_string)(h, cs(k).as_ptr(), cs(v).as_ptr()) };
        }
        c.check(unsafe { (a.initialize)(h) })?;
        Ok(c)
    }
    fn check(&self, e: c_int) -> Result<(), String> {
        if e >= 0 { Ok(()) } else { Err(self.err(e)) }
    }
    fn err(&self, e: c_int) -> String {
        unsafe { CStr::from_ptr((self.a.error_string)(e)) }.to_string_lossy().into_owned()
    }
    fn cmd(&self, args: &[&str], wait: bool) -> Result<(), String> {
        let v: Vec<CString> = args.iter().map(|s| cs(s)).collect();
        let mut p: Vec<*const c_char> = v.iter().map(|s| s.as_ptr()).collect();
        p.push(std::ptr::null());
        self.check(unsafe {
            if wait { (self.a.command)(self.h, p.as_ptr()) } else { (self.a.command_async)(self.h, 0, p.as_ptr()) }
        })
    }
    fn get(&self, k: &str) -> Option<String> {
        unsafe {
            let p = (self.a.get_property_string)(self.h, cs(k).as_ptr());
            if p.is_null() {
                return None;
            }
            let s = CStr::from_ptr(p).to_string_lossy().into_owned();
            (self.a.free)(p.cast());
            Some(s)
        }
    }
    fn num(&self, k: &str) -> f64 {
        self.get(k).and_then(|s| s.parse().ok()).unwrap_or(0.0)
    }
}
impl Drop for Core {
    fn drop(&mut self) {
        unsafe { (self.a.terminate_destroy)(self.h) }
    }
}

pub struct Grab {
    pub image: RgbaImage,
    pub w: u32,
    pub h: u32,
    pub duration: f64,
    pub created: Option<i64>,
}

/// Capture une image à la fraction `at` de la durée. `max` = plus grand côté (0 : taille réelle).
pub fn grab(p: &Path, at: f64, max: u32) -> Result<Grab, String> {
    let start = format!("{}%", (at * 100.0) as u32);
    let c = Core::new(&[
        ("ao", "null"), ("aid", "no"), ("sid", "no"), ("hwdec", "no"), ("pause", "yes"), ("start", &start),
        ("hr-seek", "no"), ("image-display-duration", "inf"), ("vd-lavc-threads", "4"), ("audio-file-auto", "no"),
        ("sub-auto", "no"),
    ])?;
    let a = c.a;
    let mut r: H = null_mut();
    let ps = [Param { kind: 1, data: c"sw".as_ptr() as *mut _ }, Param { kind: 0, data: null_mut() }];
    c.check(unsafe { (a.render_context_create)(&mut r, c.h, ps.as_ptr()) })?;
    struct Rc(&'static Api, H);
    impl Drop for Rc {
        fn drop(&mut self) {
            unsafe { (self.0.render_context_free)(self.1) }
        }
    }
    let r = Rc(a, r);
    c.cmd(&["loadfile", &p.to_string_lossy()], true)?;
    let t = Instant::now();
    let mut ready = false;
    while t.elapsed() < Duration::from_secs(12) {
        let e = unsafe { &*(a.wait_event)(c.h, 0.02) };
        match e.id {
            7 => {
                let f = unsafe { &*(e.data as *const EndFile) };
                return Err(if f.error < 0 { c.err(f.error) } else { "aucune image".into() });
            }
            21 => ready = true,
            _ => {}
        }
        let frame = unsafe { (a.render_context_update)(r.1) } & 1 != 0;
        if !(ready && (frame || t.elapsed() > Duration::from_secs(3))) {
            continue;
        }
        let (w, h) = (c.num("dwidth") as u32, c.num("dheight") as u32);
        // dwidth/dheight ignorent la rotation, que le rendu applique bien.
        let (w, h) = if c.num("video-params/rotate") as i32 % 180 == 90 { (h, w) } else { (w, h) };
        if w == 0 || h == 0 {
            return Err("aucune piste vidéo".into());
        }
        let s = if max == 0 { 1.0 } else { (max as f64 / w.max(h) as f64).min(1.0) };
        let (ow, oh) = (((w as f64 * s) as u32).max(1), ((h as f64 * s) as u32).max(1));
        let mut size = [ow as c_int, oh as c_int];
        let stride = (ow as usize * 4).next_multiple_of(64);
        // u64 : garantit l'alignement demandé au moins à 8 octets.
        let mut buf = vec![0u64; stride * oh as usize / 8];
        let mut st = stride;
        let ps = [
            Param { kind: 17, data: size.as_mut_ptr().cast() },
            Param { kind: 18, data: c"rgb0".as_ptr() as *mut _ },
            Param { kind: 19, data: (&mut st as *mut usize).cast() },
            Param { kind: 20, data: buf.as_mut_ptr().cast() },
            Param { kind: 0, data: null_mut() },
        ];
        c.check(unsafe { (a.render_context_render)(r.1, ps.as_ptr()) })?;
        let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u8, buf.len() * 8) };
        let mut out = Vec::with_capacity((ow * oh * 4) as usize);
        for row in bytes.chunks_exact(stride) {
            for px in row[..ow as usize * 4].chunks_exact(4) {
                out.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
        }
        let created = c.get("metadata/by-key/creation_time").and_then(|s| {
            let d = chrono::DateTime::parse_from_rfc3339(&s).ok()?;
            (d.timestamp() > 631_152_000).then(|| d.with_timezone(&chrono::Local).naive_local().and_utc().timestamp())
        });
        return Ok(Grab {
            image: RgbaImage::from_raw(ow, oh, out).ok_or("image invalide")?,
            w,
            h,
            duration: c.num("duration"),
            created,
        });
    }
    Err("délai dépassé".into())
}

unsafe extern "C" fn gl_proc(_: *mut c_void, name: *const c_char) -> *mut c_void {
    type Wgl = unsafe extern "system" fn(*const c_char) -> *mut c_void;
    static GL: OnceLock<Option<Library>> = OnceLock::new();
    unsafe {
        let Some(l) = GL.get_or_init(|| Library::new("opengl32.dll").ok()) else { return null_mut() };
        if let Ok(f) = l.get::<Wgl>(b"wglGetProcAddress\0") {
            let p = f(name);
            if !matches!(p as isize, -1..=3) {
                return p;
            }
        }
        l.get::<*mut c_void>(CStr::from_ptr(name).to_bytes_with_nul()).map(|s| *s).unwrap_or(null_mut())
    }
}
unsafe extern "C" fn on_update(ctx: *mut c_void) {
    unsafe { &*(ctx as *const egui::Context) }.request_repaint();
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(default)]
pub struct Track {
    pub id: i64,
    #[serde(rename = "type")]
    pub kind: String,
    pub title: Option<String>,
    pub lang: Option<String>,
    pub codec: Option<String>,
    pub selected: bool,
    pub external: bool,
    #[serde(rename = "demux-w")]
    pub w: Option<i64>,
    #[serde(rename = "demux-h")]
    pub h: Option<i64>,
    #[serde(rename = "demux-channel-count")]
    pub channels: Option<i64>,
}
impl Track {
    pub fn label(&self) -> String {
        let mut v = vec![self.title.clone().unwrap_or_else(|| format!("Piste {}", self.id))];
        v.extend(self.lang.clone().map(|l| l.to_uppercase()));
        v.extend(self.codec.clone());
        if let (Some(w), Some(h)) = (self.w, self.h) {
            v.push(format!("{w}×{h}"));
        }
        v.extend(self.channels.map(|c| match c {
            1 => "mono".into(),
            2 => "stéréo".into(),
            6 => "5.1".into(),
            8 => "7.1".into(),
            c => format!("{c} canaux"),
        }));
        if self.external {
            v.push("externe".into());
        }
        v.join("  ·  ")
    }
}
#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(default)]
pub struct Chapter {
    pub title: Option<String>,
    pub time: f64,
}

const OBSERVED: &[&str] = &[
    "time-pos", "duration", "pause", "volume", "mute", "speed", "track-list", "chapter-list", "sub-delay", "audio-delay",
    "eof-reached", "dwidth", "dheight", "hwdec-current", "paused-for-cache", "video-aspect-override", "loop-file",
    "ab-loop-a", "ab-loop-b", "deinterlace", "audio-device", "audio-device-list", "video-params/rotate", "seekable", "frame-drop-count", "estimated-vf-fps",
];

pub struct Player {
    core: Core,
    render: H,
    cb: *mut egui::Context,
    gl: std::sync::Arc<eframe::glow::Context>,
    target: Option<(eframe::glow::Framebuffer, eframe::glow::Texture, u32, u32)>,
    pub tex: Option<egui::TextureId>,
    props: HashMap<String, String>,
    pub tracks: Vec<Track>,
    pub chapters: Vec<Chapter>,
    pub error: Option<String>,
    pub loaded: bool,
    pub ended: bool,
    pub ai_on: bool,
    ai_tired: bool,
    ai_since: f64,
    ai_drops: f64,
    ai_slow: u8,
}

/// mpv ne lit les shaders que depuis un fichier.
fn shader() -> std::io::Result<PathBuf> {
    let (name, code) = ("ArtCNN_C4F16_DS.glsl", include_str!("../assets/shaders/ArtCNN_C4F16_DS.glsl"));
    // D'origine, le réseau ne tourne que si l'image est agrandie ; ici il sert aussi à nettoyer.
    let code = code.replace("/ 1.3 >", "/ 0.5 >");
    let dir = crate::db::data_dir().join("shaders");
    let p = dir.join(name);
    if std::fs::read_to_string(&p).ok().as_deref() != Some(&code) {
        std::fs::create_dir_all(&dir)?;
        std::fs::write(&p, code)?;
    }
    Ok(p)
}

impl Player {
    /// Doit être créé avec le contexte OpenGL de la fenêtre actif.
    pub fn new(ctx: &egui::Context, gl: std::sync::Arc<eframe::glow::Context>, s: &crate::db::Settings) -> Result<Self, String> {
        // « auto » chargerait tous les pilotes possibles (≈ 200 Mo) ; D3D11 couvre AMD, Intel et NVIDIA,
        // et mpv se replie de lui-même sur le processeur.
        let hw = if s.hwdec { "d3d11va-copy" } else { "no" };
        let vol = s.volume.to_string();
        let sub = s.sub_size.to_string();
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(8).to_string();
        let mut o = vec![
            ("hwdec", hw), ("keep-open", "yes"), ("volume-max", "200"), ("volume", vol.as_str()), ("slang", s.sub_lang.as_str()),
            ("alang", s.audio_lang.as_str()), ("sub-auto", "fuzzy"), ("sub-font-size", sub.as_str()), ("hr-seek", "yes"),
            ("video-timing-offset", "0"), ("audio-client-name", "Rustalgia"), ("screenshot-format", "png"),
            // Mémoire : cache de lecture borné, et pas une image en vol par cœur logique.
            ("hwdec-extra-frames", "2"), ("demuxer-max-bytes", "48MiB"), ("demuxer-max-back-bytes", "12MiB"), ("vd-lavc-threads", threads.as_str()),
        ];
        if s.hq_video {
            o.extend([
                ("scale", "ewa_lanczossharp"), ("cscale", "ewa_lanczossharp"), ("dscale", "mitchell"),
                ("correct-downscaling", "yes"), ("sigmoid-upscaling", "yes"), ("deband", "yes"), ("dither-depth", "auto"),
            ]);
        }
        let extra = std::env::var("RUSTALGIA_MPV").unwrap_or_default();
        o.extend(extra.split(';').filter_map(|p| p.split_once('=')));
        let core = Core::new(&o)?;
        let a = core.a;
        let mut init = GlInit { get: gl_proc, ctx: null_mut() };
        let ps = [
            Param { kind: 1, data: c"opengl".as_ptr() as *mut _ },
            Param { kind: 2, data: (&mut init as *mut GlInit).cast() },
            Param { kind: 0, data: null_mut() },
        ];
        let mut render: H = null_mut();
        core.check(unsafe { (a.render_context_create)(&mut render, core.h, ps.as_ptr()) })?;
        let cb = Box::into_raw(Box::new(ctx.clone()));
        unsafe { (a.render_context_set_update_callback)(render, Some(on_update), cb.cast()) };
        for p in OBSERVED {
            unsafe { (a.observe_property)(core.h, 0, cs(p).as_ptr(), 1) };
        }
        Ok(Self {
            core, render, cb, gl, target: None, tex: None, props: HashMap::new(), tracks: vec![], chapters: vec![],
            error: None, loaded: false, ended: false,
            ai_on: false, ai_tired: false, ai_since: 0.0, ai_drops: 0.0, ai_slow: 0,
        })
    }

    /// Règle l'IA vidéo selon la définition, et la coupe si des images sont perdues. Renvoie un message éventuel.
    pub fn tune(&mut self, wanted: bool, now: f64) -> Option<&'static str> {
        if !wanted {
            self.ai_tired = false;
        }
        let px = self.f("dwidth") * self.f("dheight");
        if !self.loaded || px < 1.0 {
            self.ai_since = now;
            return None;
        }
        // Au-delà du 1440p, l'image a déjà plus de points que la plupart des écrans.
        let on = wanted && px <= 4.0e6 && !self.ai_tired;
        let drops = self.f("frame-drop-count");
        let mut msg = None;
        if on != self.ai_on {
            self.ai_on = on;
            self.core.cmd(&["change-list", "glsl-shaders", "clr", ""], false).ok();
            if on {
                match shader() {
                    Ok(p) => drop(self.core.cmd(&["change-list", "glsl-shaders", "append", &p.to_string_lossy()], false)),
                    Err(e) => eprintln!("shader : {e}"),
                }
            }
            (self.ai_since, self.ai_drops, self.ai_slow) = (now + 3.0, drops, 0);
        } else if on && now - self.ai_since > 2.0 {
            // Trois fenêtres de suite avec plus de 10 % d'images perdues : la carte graphique ne suit pas.
            let lost = (drops - self.ai_drops) / ((now - self.ai_since) * self.f("estimated-vf-fps").max(10.0));
            self.ai_slow = if lost > 0.1 && !self.yes("pause") { self.ai_slow + 1 } else { 0 };
            if self.ai_slow >= 3 {
                self.ai_tired = true;
                msg = Some("IA vidéo coupée pour rester fluide");
            }
            (self.ai_since, self.ai_drops) = (now, drops);
        }
        msg
    }

    pub fn load(&mut self, url: &str, start: f64) {
        self.error = None;
        self.loaded = false;
        self.ended = false;
        self.ai_tired = false;
        self.set("start", &format!("{start}"));
        self.set("pause", "no");
        for (k, v) in [("sub-delay", "0"), ("audio-delay", "0"), ("ab-loop-a", "no"), ("ab-loop-b", "no"), ("vid", "auto"), ("aid", "auto"), ("sid", "auto")] {
            self.set(k, v);
        }
        self.cmd(&["loadfile", url]);
    }
    pub fn cmd(&self, a: &[&str]) {
        if let Err(e) = self.core.cmd(a, false) {
            eprintln!("mpv {a:?} : {e}");
        }
    }
    pub fn set(&self, k: &str, v: &str) {
        unsafe { (self.core.a.set_property_string)(self.core.h, cs(k).as_ptr(), cs(v).as_ptr()) };
    }
    pub fn str(&self, k: &str) -> &str {
        self.props.get(k).map(String::as_str).unwrap_or("")
    }
    pub fn f(&self, k: &str) -> f64 {
        self.str(k).parse().unwrap_or(0.0)
    }
    pub fn yes(&self, k: &str) -> bool {
        self.str(k) == "yes"
    }
    pub fn devices(&self) -> Vec<(String, String)> {
        serde_json::from_str::<Vec<HashMap<String, String>>>(self.str("audio-device-list"))
            .unwrap_or_default()
            .into_iter()
            .map(|m| (m.get("name").cloned().unwrap_or_default(), if m.get("name").is_some_and(|n| n == "auto") { "Automatique".into() } else { m.get("description").cloned().unwrap_or_default() }))
            .collect()
    }

    pub fn poll(&mut self) {
        loop {
            let e = unsafe { &*(self.core.a.wait_event)(self.core.h, 0.0) };
            match e.id {
                0 => break,
                7 => {
                    let f = unsafe { &*(e.data as *const EndFile) };
                    if f.reason == 4 {
                        self.error = Some(self.core.err(f.error));
                    }
                }
                8 => self.loaded = true,
                22 => {
                    let p = unsafe { &*(e.data as *const EventProp) };
                    let k = unsafe { CStr::from_ptr(p.name) }.to_string_lossy().into_owned();
                    let v = if p.format == 1 && !p.data.is_null() {
                        unsafe { CStr::from_ptr(*(p.data as *const *const c_char)) }.to_string_lossy().into_owned()
                    } else {
                        String::new()
                    };
                    match k.as_str() {
                        "track-list" => self.tracks = serde_json::from_str(&v).unwrap_or_default(),
                        "chapter-list" => self.chapters = serde_json::from_str(&v).unwrap_or_default(),
                        "eof-reached" => self.ended = v == "yes",
                        _ => {}
                    }
                    self.props.insert(k, v);
                }
                _ => {}
            }
        }
    }

    /// Dimensions affichées, rotation comprise.
    pub fn size(&self) -> (f64, f64) {
        let (w, h) = (self.f("dwidth"), self.f("dheight"));
        if self.f("video-params/rotate") as i32 % 180 == 90 { (h, w) } else { (w, h) }
    }

    /// Rend l'image courante dans une texture aux dimensions physiques demandées.
    pub fn render(&mut self, frame: &mut eframe::Frame, w: u32, h: u32) {
        use eframe::glow::{self, HasContext};
        let fresh = unsafe { (self.core.a.render_context_update)(self.render) } & 1 != 0;
        let resized = self.target.is_none_or(|t| (t.2, t.3) != (w, h));
        if !fresh && !resized {
            return;
        }
        unsafe {
            let gl = &self.gl;
            if resized {
                let (fbo, tex) = match self.target {
                    Some(t) => (t.0, t.1),
                    None => {
                        let (Ok(f), Ok(t)) = (gl.create_framebuffer(), gl.create_texture()) else { return };
                        self.tex = Some(frame.register_native_glow_texture(t));
                        (f, t)
                    }
                };
                gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, w as i32, h as i32, 0, glow::RGBA, glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(None));
                for (k, v) in [
                    (glow::TEXTURE_MIN_FILTER, glow::LINEAR), (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                    (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE), (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
                ] {
                    gl.tex_parameter_i32(glow::TEXTURE_2D, k, v as i32);
                }
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
                gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(tex), 0);
                self.target = Some((fbo, tex, w, h));
            }
            let fbo = self.target.unwrap().0;
            let mut t = GlFbo { fbo: fbo.0.get() as c_int, w: w as c_int, h: h as c_int, format: glow::RGBA8 as c_int };
            let (mut flip, mut block): (c_int, c_int) = (0, 0);
            let ps = [
                Param { kind: 3, data: (&mut t as *mut GlFbo).cast() },
                Param { kind: 4, data: (&mut flip as *mut c_int).cast() },
                Param { kind: 12, data: (&mut block as *mut c_int).cast() },
                Param { kind: 0, data: null_mut() },
            ];
            (self.core.a.render_context_render)(self.render, ps.as_ptr());
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            // La vidéo est opaque : on force l'alpha à 1 pour la composition d'egui.
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.disable(glow::SCISSOR_TEST);
            gl.color_mask(false, false, false, true);
            gl.clear_color(0.0, 0.0, 0.0, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
            gl.color_mask(true, true, true, true);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        }
    }
    pub fn swapped(&self) {
        unsafe { (self.core.a.render_context_report_swap)(self.render) }
    }
}
/// Textures à détruire à l'image suivante, une fois qu'egui ne les dessine plus.
static GRAVE: std::sync::Mutex<Vec<eframe::glow::Texture>> = std::sync::Mutex::new(vec![]);
pub fn bury(gl: &eframe::glow::Context) {
    use eframe::glow::HasContext;
    for t in GRAVE.lock().unwrap().drain(..) {
        unsafe { gl.delete_texture(t) };
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        use eframe::glow::HasContext;
        unsafe {
            (self.core.a.render_context_set_update_callback)(self.render, None, null_mut());
            (self.core.a.render_context_free)(self.render);
            drop(Box::from_raw(self.cb));
            // La texture reste au peintre d'egui, qui peut encore la dessiner sur cette image.
            if let Some(t) = self.target {
                self.gl.delete_framebuffer(t.0);
                GRAVE.lock().unwrap().push(t.1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grabs_frames() {
        let d = std::env::temp_dir().join(format!("rustalgia-v{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        // Nécessite ffmpeg pour fabriquer les échantillons ; ignoré sinon.
        for (f, codec) in [("a.mkv", "libx264"), ("b.webm", "libvpx-vp9"), ("c.avi", "mpeg4"), ("d.mp4", "libx265"), ("e.wmv", "wmv2"), ("f.mkv", "libsvtav1")] {
            let p = d.join(f);
            let Ok(o) = std::process::Command::new("ffmpeg")
                .args(["-y", "-v", "error", "-f", "lavfi", "-i", "color=red:s=320x180:d=2", "-pix_fmt", "yuv420p", "-c:v", codec])
                .arg(&p).status() else { return };
            assert!(o.success(), "{codec}");
            let g = grab(&p, 0.3, 160).unwrap_or_else(|e| panic!("{f}: {e}"));
            assert_eq!((g.w, g.h, g.image.dimensions()), (320, 180, (160, 90)), "{f}");
            assert!((g.duration - 2.0).abs() < 0.2);
            let c = g.image.get_pixel(80, 45);
            assert!(c[0] > 200 && c[1] < 60, "{f} {c:?}");
        }
        std::fs::write(d.join("bad.mp4"), b"nope").unwrap();
        assert!(grab(&d.join("bad.mp4"), 0.1, 100).is_err());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
