//! Visionneuse plein cadre : photos, retouche, amélioration IA et lecteur vidéo.
use crate::{ai, db::{Kind, Settings}, edit::{self, Edit}, media, mpv::Player, theme::{self, c, icon}, thumbs::color};
use crossbeam_channel::{Receiver, Sender, unbounded};
use egui::{Align2, Color32, ColorImage, Key, Pos2, Rect, RichText, Sense, TextureHandle, TextureOptions, Ui, Vec2, pos2, vec2};
use egui_phosphor::regular as ic;
use image::RgbaImage;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, PartialEq)]
pub struct Item {
    pub id: Option<i64>,
    pub src: String,
    pub kind: Kind,
}

/// Ce que la visionneuse demande à l'application.
pub enum Ask {
    Close,
    Fav(i64),
    Archive(i64),
    Trash(i64),
    AddTo(i64),
    Reveal(PathBuf),
    Print(PathBuf),
    Wallpaper(PathBuf),
    Copy(Arc<RgbaImage>),
    Saved { from: Option<i64>, path: PathBuf },
    Toast(String),
    Position(PathBuf, f64),
    OpenFile,
    OpenUrl,
}

enum Msg {
    Full(String, Result<(Arc<RgbaImage>, ColorImage), String>),
    Fit(FitKey, ColorImage),
    Saved(Option<i64>, Result<PathBuf, String>),
}
type FitKey = (String, bool, u32, u32);

struct Loaded {
    image: Arc<RgbaImage>,
    full: TextureHandle,
}
struct Enhanced {
    src: String,
    region: [u32; 4],
    image: Arc<RgbaImage>,
    tex: TextureHandle,
}
#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Adjust,
    Crop,
    Looks,
    Ink,
}
struct Editing {
    e: Edit,
    shown: Option<(Edit, bool)>,
    base: RgbaImage,
    tex: Option<TextureHandle>,
    tab: Tab,
    ratio: Option<f32>,
    drag: Option<usize>,
    pen: ([u8; 3], f32),
}
#[derive(PartialEq, Clone, Copy)]
enum Panel {
    None,
    Info,
    Audio,
    Subs,
    Video,
    Playlist,
}

pub struct Viewer {
    pub items: Vec<Item>,
    pub i: usize,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    loading: Vec<String>,
    images: HashMap<String, Result<Loaded, String>>,
    fit: Option<(FitKey, TextureHandle)>,
    fit_asked: Option<FitKey>,
    zoom: f32,
    pan: Vec2,
    panel: Panel,
    editing: Option<Editing>,
    enhanced: Option<Enhanced>,
    ai_asked: Option<(String, [u32; 4])>,
    ai_gen: u64,
    ai_error: Option<String>,
    still_since: f64,
    pub slideshow: bool,
    slide_at: f64,
    pub player: Option<Player>,
    playing: Option<String>,
    video_error: Option<String>,
    osd: Option<(String, f64)>,
    fullscreen: bool,
    seeking: Option<f32>,
    last_move: f64,
    resume_at: f64,
    note: Option<(i64, String)>,
}

pub struct Env<'a> {
    pub set: &'a mut Settings,
    pub ai: &'a mut Option<ai::Ai>,
    pub info: Option<&'a crate::db::Media>,
    pub resume: f64,
    pub thumbs: &'a mut crate::thumbs::Thumbs,
    pub media: &'a [crate::db::Media],
    pub index: &'a HashMap<i64, usize>,
}

pub fn clock(s: f64) -> String {
    let s = s.max(0.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}
const PENS: [[u8; 3]; 6] = [[224, 90, 45], [250, 245, 235], [20, 18, 17], [90, 175, 155], [242, 193, 60], [70, 110, 190]];
const STRIP: f32 = 66.0;
fn tex_opts() -> TextureOptions {
    TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear))
}

impl Viewer {
    pub fn new(items: Vec<Item>, i: usize) -> Self {
        let (tx, rx) = unbounded();
        Self {
            items, i, tx, rx, loading: vec![], images: HashMap::new(), fit: None, fit_asked: None, zoom: 1.0, pan: Vec2::ZERO,
            panel: Panel::None, editing: None, enhanced: None, ai_asked: None, ai_gen: 0, ai_error: None, still_since: 0.0,
            slideshow: false, slide_at: 0.0, player: None, playing: None, video_error: None, osd: None, fullscreen: false,
            seeking: None, last_move: 0.0, resume_at: 0.0, note: None,
        }
    }
    pub fn item(&self) -> &Item {
        &self.items[self.i]
    }
    fn go(&mut self, d: isize, env: &Env, ask: &mut Vec<Ask>) {
        let n = self.i as isize + d;
        if n >= 0 && (n as usize) < self.items.len() {
            self.jump(n as usize, env, ask);
        }
    }
    fn jump(&mut self, n: usize, env: &Env, ask: &mut Vec<Ask>) {
        self.save_pos(ask);
        self.i = n;
        self.reset(env.ai);
    }
    fn reset(&mut self, ai: &Option<ai::Ai>) {
        self.zoom = 1.0;
        self.pan = Vec2::ZERO;
        self.editing = None;
        self.enhanced = None;
        self.ai_asked = None;
        self.ai_error = None;
        self.slide_at = 0.0;
        self.video_error = None;
        self.playing = None;
        if let Some(a) = ai {
            self.ai_gen = a.cancel();
        }
        if self.item().kind == Kind::Photo {
            // Libère le lecteur (décodeur, son) dès qu'on revient à une photo.
            self.player = None;
        }
    }
    /// À appeler après le retrait d'un élément de la liste.
    pub fn remove_current(&mut self, ai: &Option<ai::Ai>) -> bool {
        self.items.remove(self.i);
        if self.items.is_empty() {
            return false;
        }
        self.i = self.i.min(self.items.len() - 1);
        self.reset(ai);
        true
    }
    pub fn save_pos(&self, ask: &mut Vec<Ask>) {
        if let (Some(p), Some(s)) = (&self.player, &self.playing)
            && !s.contains("://")
            && p.f("duration") > 60.0
        {
            let (t, d) = (p.f("time-pos"), p.f("duration"));
            ask.push(Ask::Position(s.into(), if t < 5.0 || t > d - 15.0 || p.ended { 0.0 } else { t }));
        }
    }
    pub fn add_subtitle(&self, p: &std::path::Path) -> bool {
        if let Some(pl) = &self.player {
            pl.cmd(&["sub-add", &p.to_string_lossy(), "select"]);
        }
        self.player.is_some()
    }

    pub fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame, env: &mut Env) -> Vec<Ask> {
        let mut ask = vec![];
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0, Color32::from_rgb(12, 11, 10));
        // La visionneuse reste toujours sombre, quel que soit le thème.
        ui.visuals_mut().override_text_color = Some(theme::NIGHT.text);
        if ctx.input(|i| i.pointer.delta() != Vec2::ZERO || i.pointer.any_down()) {
            self.last_move = now;
        }
        self.receive(&ctx, env, &mut ask);

        let video = self.item().kind == Kind::Video;
        let panel_w = if self.panel == Panel::None && self.editing.is_none() { 0.0 } else { 340.0f32.min(full.width() * 0.45) };
        let (stage, side) = full.split_left_right_at_x(full.right() - panel_w);
        if video {
            self.video(ui, frame, stage, env, now, &mut ask);
        } else {
            self.photo(ui, stage, env, now, &mut ask);
        }
        if panel_w > 0.0 {
            ui.scope_builder(egui::UiBuilder::new().max_rect(side), |ui| {
                ui.visuals_mut().override_text_color = None;
                ui.painter().rect_filled(side, 0, c().panel);
                egui::Frame::new().inner_margin(18).show(ui, |ui| {
                    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                        if self.editing.is_some() { self.edit_panel(ui, &mut ask) } else { self.side_panel(ui, env, &mut ask) }
                    });
                });
            });
        }
        self.keys(&ctx, env, &mut ask);
        ask
    }

    fn receive(&mut self, ctx: &egui::Context, env: &mut Env, ask: &mut Vec<Ask>) {
        for m in self.rx.try_iter() {
            match m {
                Msg::Full(s, r) => {
                    self.loading.retain(|l| *l != s);
                    let r = r.map(|(image, ci)| Loaded { image, full: ctx.load_texture("photo", ci, tex_opts()) });
                    self.images.insert(s, r);
                }
                Msg::Fit(k, i) => {
                    if self.fit_asked.as_ref() == Some(&k) {
                        self.fit = Some((k, ctx.load_texture("ajustée", i, TextureOptions::LINEAR)));
                    }
                }
                Msg::Saved(from, Ok(path)) => ask.push(Ask::Saved { from, path }),
                Msg::Saved(_, Err(e)) => ask.push(Ask::Toast(format!("Enregistrement impossible : {e}"))),
            }
        }
        if let Some(a) = env.ai {
            while let Ok(d) = a.rx.try_recv() {
                match (d.result, d.saved) {
                    (Ok(_), Some(path)) => ask.push(Ask::Saved { from: Some(d.media), path }),
                    (Err(e), Some(_)) => ask.push(Ask::Toast(format!("Export IA impossible : {e}"))),
                    (r, None) if d.generation == self.ai_gen => match r {
                        Ok(i) => {
                            let max = ctx.input(|i| i.max_texture_side) as u32;
                            let i = media::fit(&i, max, max);
                            let tex = ctx.load_texture("ia", color(&i), tex_opts());
                            self.enhanced = Some(Enhanced { src: self.item().src.clone(), region: d.region, image: Arc::new(i), tex });
                        }
                        Err(e) => self.ai_error = Some(e),
                    },
                    _ => {}
                }
            }
        }
    }

    fn load(&mut self, ctx: &egui::Context) {
        let near: Vec<String> = [0isize, 1, -1]
            .iter()
            .filter_map(|d| self.items.get((self.i as isize + d) as usize))
            .filter(|i| i.kind == Kind::Photo)
            .map(|i| i.src.clone())
            .collect();
        self.images.retain(|k, _| near.contains(k));
        for s in near {
            if self.images.contains_key(&s) || self.loading.contains(&s) || self.loading.len() >= 3 {
                continue;
            }
            self.loading.push(s.clone());
            let (tx, ctx) = (self.tx.clone(), ctx.clone());
            std::thread::spawn(move || {
                let max = ctx.input(|i| i.max_texture_side) as u32;
                let r = media::decode(std::path::Path::new(&s)).map(|i| {
                    let ci = if i.width().max(i.height()) > max { color(&media::fit(&i, max, max)) } else { color(&i) };
                    (Arc::new(i), ci)
                });
                let _ = tx.send(Msg::Full(s, r));
                ctx.request_repaint();
            });
        }
    }

    fn photo(&mut self, ui: &mut Ui, stage: Rect, env: &mut Env, now: f64, ask: &mut Vec<Ask>) {
        let ctx = ui.ctx().clone();
        self.load(&ctx);
        if self.editing.is_some() {
            return self.edit_stage(ui, stage);
        }
        let src = self.item().src.clone();
        let strip = if self.fullscreen || self.items.len() < 2 { 0.0 } else { STRIP };
        let view = if self.fullscreen { stage } else {
            Rect::from_min_max(stage.min + vec2(0.0, 52.0), stage.max - vec2(0.0, 52.0 + strip))
        };
        let resp = ui.interact(stage, ui.scope_id().with("photo"), Sense::click_and_drag());
        let mut holding = false;
        match self.images.get(&src) {
            None => {
                ui.put(Rect::from_center_size(stage.center(), Vec2::splat(34.0)), egui::Spinner::new().size(30.0).color(c().rust));
            }
            Some(Err(e)) => {
                let t = format!("Cette image ne peut pas être lue.\n{e}");
                ui.painter().text(stage.center(), Align2::CENTER_CENTER, t, theme::sans(15.0), theme::NIGHT.muted);
            }
            Some(Ok(l)) => {
                let (iw, ih) = (l.image.width() as f32, l.image.height() as f32);
                let ppp = ctx.pixels_per_point();
                // Ajustée à la vue ; les petites images s'agrandissent au plus 4× quand l'IA fournit le détail.
                let grow = if env.set.ai_enabled { 4.0 } else { 1.0 };
                let base = (view.width() / iw).min(view.height() / ih).min(grow / ppp);
                let max_zoom = (8.0 / ppp / base).max(4.0);
                if resp.hovered() {
                    let (scroll, pinch, ptr) = ctx.input(|i| (i.smooth_scroll_delta().y, i.zoom_delta(), i.pointer.hover_pos()));
                    let f = (scroll * 0.004).exp() * pinch;
                    if (f - 1.0).abs() > 1e-4 {
                        let z = (self.zoom * f).clamp(1.0, max_zoom);
                        if let Some(p) = ptr {
                            let d = p - view.center() - self.pan;
                            self.pan -= d * (z / self.zoom - 1.0);
                        }
                        self.zoom = z;
                    }
                }
                if resp.double_clicked() {
                    self.zoom = if self.zoom > 1.01 { 1.0 } else { (1.0 / ppp / base).max(2.0).min(max_zoom) };
                    self.pan = Vec2::ZERO;
                }
                if resp.dragged() {
                    self.pan += resp.drag_delta();
                }
                let size = vec2(iw, ih) * base * self.zoom;
                let lim = ((size - view.size()) / 2.0).max(Vec2::ZERO);
                self.pan = self.pan.clamp(-lim, lim);
                let mut r = Rect::from_center_size(view.center() + self.pan, size);
                // Aligné sur les pixels physiques : pas de flou de demi-pixel.
                r = Rect::from_min_size((r.min.to_vec2() * ppp).round().to_pos2() / ppp, (size * ppp).round() / ppp);
                let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
                let p = ui.painter().with_clip_rect(stage);
                checker(&p, r, &l.image);

                holding = ctx.input(|i| i.key_down(Key::O)) || ui.data(|d| d.get_temp(egui::Id::unique("comparer")).unwrap_or(false));
                let en = self.enhanced.as_ref().filter(|e| e.src == src && env.set.ai_enabled && !holding);
                let whole = |e: &&Enhanced| e.region == [0, 0, l.image.width(), l.image.height()];
                let best = en.filter(whole).map(|e| (&e.image, true)).unwrap_or((&l.image, false));
                p.image(if best.1 { en.unwrap().tex.id() } else { l.full.id() }, r, uv, Color32::WHITE);
                // En vue ajustée : rééchantillonnage Lanczos exactement à la taille des pixels de l'écran.
                let (fw, fh) = ((r.width() * ppp).round() as u32, (r.height() * ppp).round() as u32);
                if self.zoom < 1.01 && fw < best.0.width() && fw > 0 && fh > 0 {
                    let k: FitKey = (src.clone(), best.1, fw, fh);
                    match &self.fit {
                        Some((f, t)) if *f == k => {
                            p.image(t.id(), r, uv, Color32::WHITE);
                        }
                        _ if self.fit_asked.as_ref() != Some(&k) => {
                            self.fit_asked = Some(k.clone());
                            let (tx, i, ctx) = (self.tx.clone(), best.0.clone(), ctx.clone());
                            std::thread::spawn(move || {
                                let f = media::resize(&i, k.2, k.3);
                                let _ = tx.send(Msg::Fit(k, color(&f)));
                                ctx.request_repaint();
                            });
                        }
                        _ => {}
                    }
                }
                if let Some(e) = en.filter(|e| !whole(e)) {
                    let k = r.width() / iw;
                    let [x, y, w, h] = e.region.map(|v| v as f32 * k);
                    p.image(e.tex.id(), Rect::from_min_size(r.min + vec2(x, y), vec2(w, h)), uv, Color32::WHITE);
                }

                // Zone à améliorer : l'image entière si elle est raisonnable, sinon ce qui est visible.
                if env.set.ai_enabled && !self.slideshow {
                    let a = env.ai.get_or_insert_with(|| ai::Ai::new(ctx.clone()));
                    let cpu = a.shared.backend.lock().unwrap().starts_with("Processeur");
                    let limit = if cpu { 1.5e6 } else { 24e6 };
                    if ctx.input(|i| i.pointer.any_down() || i.smooth_scroll_delta() != Vec2::ZERO) {
                        self.still_since = now;
                    }
                    let k = r.width() / iw;
                    let vis = r.intersect(stage);
                    let region = if iw * ih <= limit {
                        [0, 0, l.image.width(), l.image.height()]
                    } else {
                        let x = ((vis.left() - r.left()) / k).max(0.0) as u32;
                        let y = ((vis.top() - r.top()) / k).max(0.0) as u32;
                        [x, y, ((vis.width() / k) as u32).min(l.image.width() - x), ((vis.height() / k) as u32).min(l.image.height() - y)]
                    };
                    let key = (src.clone(), region);
                    let px = region[2] as f32 * region[3] as f32;
                    if px > 0.0 && px <= limit && self.ai_asked.as_ref() != Some(&key) {
                        if now - self.still_since > 0.35 {
                            self.ai_gen = a.cancel();
                            self.ai_asked = Some(key);
                            self.ai_error = None;
                            a.send(ai::Job {
                                generation: self.ai_gen, media: 0, image: l.image.clone(), region, strength: env.set.ai_strength, deep: env.set.ai_deep,
                                budget: ai::VIEW_BUDGET, save_to: None,
                            });
                        } else {
                            ctx.request_repaint_after_secs(0.1);
                        }
                    }
                }
            }
        }

        if self.slideshow {
            if self.slide_at == 0.0 && self.images.contains_key(&src) {
                self.slide_at = now + env.set.slideshow_secs as f64;
            }
            if self.slide_at > 0.0 && now >= self.slide_at {
                if self.i + 1 < self.items.len() { self.go(1, env, ask) } else { self.slideshow = false }
            }
            ctx.request_repaint_after_secs(0.1);
        }
        if self.fullscreen && now - self.last_move > 2.0 {
            ctx.set_cursor_icon(egui::CursorIcon::None);
            return;
        }
        if self.fullscreen {
            ctx.request_repaint_after_secs(0.5);
        }
        self.top_bar(ui, stage, env, ask);
        if let Some(d) = self.arrows(ui, stage) {
            self.go(d, env, ask);
        }
        self.photo_bar(ui, stage, env, holding, ask);
        if strip > 0.0 {
            self.filmstrip(ui, Rect::from_min_max(pos2(stage.left(), stage.bottom() - 52.0 - strip), stage.max - vec2(0.0, 52.0)), env, ask);
        }
    }

    /// Bande de vignettes centrée sur l'élément courant.
    fn filmstrip(&mut self, ui: &mut Ui, r: Rect, env: &mut Env, ask: &mut Vec<Ask>) {
        ui.painter().rect_filled(r, 0, Color32::from_black_alpha(150));
        let (w, gap) = (50.0, 4.0);
        let half = (r.width() / (w + gap) / 2.0) as isize;
        let p = ui.painter().with_clip_rect(r);
        let mut to = None;
        for d in -half..=half {
            let n = self.i as isize + d;
            let Some(it) = (n >= 0).then(|| self.items.get(n as usize)).flatten() else { continue };
            let q = Rect::from_center_size(pos2(r.center().x + d as f32 * (w + gap), r.center().y), vec2(w, if d == 0 { 58.0 } else { 50.0 }));
            p.rect_filled(q, 2, theme::NIGHT.raised);
            if let Some(m) = it.id.and_then(|i| env.index.get(&i)).and_then(|i| env.media.get(*i)) {
                if let Some(t) = env.thumbs.get(m) {
                    p.image(t, q, cover_uv(m.aspect(), q.aspect_ratio()), Color32::WHITE);
                }
                if m.kind == Kind::Video {
                    p.text(q.center(), Align2::CENTER_CENTER, ic::PLAY, theme::sans(16.0), Color32::WHITE);
                }
            }
            if d == 0 {
                p.rect_stroke(q, 2, egui::Stroke::new(2.0, theme::NIGHT.rust), egui::StrokeKind::Outside);
            }
            if ui.interact(q, ui.scope_id().with(("bande", d)), Sense::click()).clicked() {
                to = Some(n as usize);
            }
        }
        if let Some(n) = to {
            self.jump(n, env, ask);
        }
    }

    fn photo_bar(&mut self, ui: &mut Ui, stage: Rect, env: &mut Env, holding: bool, ask: &mut Vec<Ask>) {
        let bar = Rect::from_min_max(pos2(stage.left(), stage.bottom() - 52.0), stage.max);
        ui.painter().rect_filled(bar, 0, Color32::from_black_alpha(150));
        ui.scope_builder(egui::UiBuilder::new().max_rect(bar.shrink2(vec2(14.0, 8.0))), |ui| {
            ui.horizontal_centered(|ui| {
                if icon(ui, ic::SPARKLE, "Amélioration IA (I)", env.set.ai_enabled).clicked() {
                    self.toggle_ai(env);
                }
                let txt = self.ai_text(env);
                ui.label(RichText::new(txt).size(13.0).color(theme::NIGHT.muted));
                if self.enhanced.is_some() && env.set.ai_enabled {
                    let r = ui.button(if holding { "Original" } else { "Comparer" }).on_hover_text("Maintenir pour voir l'original (O)");
                    let d = r.is_pointer_button_down_on();
                    ui.data_mut(|m| m.insert_temp(egui::Id::unique("comparer"), d));
                    if ui.button("Exporter en grand").on_hover_text("Enregistrer une copie agrandie et améliorée").clicked()
                        && let (Some(a), Some(Ok(l))) = (env.ai.as_ref(), self.images.get(&self.item().src))
                    {
                        let p = PathBuf::from(&self.item().src);
                        let out = copy_path(&p, "-ia");
                        ask.push(Ask::Toast("Export IA en cours…".into()));
                        a.send(ai::Job {
                            generation: 0, media: self.item().id.unwrap_or(0), image: l.image.clone(),
                            region: [0, 0, l.image.width(), l.image.height()], strength: env.set.ai_strength, deep: env.set.ai_deep,
                            budget: ai::EXPORT_BUDGET, save_to: Some(out),
                        });
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(format!("{} / {}", self.i + 1, self.items.len())).size(13.0));
                    if icon(ui, if self.fullscreen { ic::CORNERS_IN } else { ic::CORNERS_OUT }, "Plein écran (F)", false).clicked() {
                        self.toggle_fs(ui.ctx());
                    }
                    if icon(ui, if self.slideshow { ic::PAUSE } else { ic::PRESENTATION }, "Diaporama", self.slideshow).clicked() {
                        self.slideshow = !self.slideshow;
                        self.slide_at = 0.0;
                    }
                    if self.zoom > 1.01 {
                        ui.label(RichText::new(format!("×{:.1}", self.zoom)).size(13.0));
                    }
                });
            });
        });
    }
    fn toggle_ai(&mut self, env: &mut Env) {
        env.set.ai_enabled = !env.set.ai_enabled;
        self.enhanced = None;
        self.ai_asked = None;
        if let Some(a) = env.ai {
            self.ai_gen = a.cancel();
        }
    }
    fn ai_text(&self, env: &Env) -> String {
        if !env.set.ai_enabled {
            return "Amélioration IA désactivée".into();
        }
        if let Some(e) = &self.ai_error {
            return format!("IA indisponible : {e}");
        }
        let Some(a) = env.ai.as_ref() else { return String::new() };
        use std::sync::atomic::Ordering::Relaxed;
        let (d, t) = (a.shared.done.load(Relaxed), a.shared.total.load(Relaxed));
        if self.enhanced.is_some() {
            format!("Améliorée  ·  {}", a.shared.backend.lock().unwrap())
        } else if t > 0 {
            format!("Amélioration… {} %", d * 100 / t)
        } else if self.ai_asked.is_some() {
            "Préparation de l'IA…".into()
        } else {
            "Zoomez pour améliorer les détails de cette grande image".into()
        }
    }

    fn top_bar(&mut self, ui: &mut Ui, stage: Rect, env: &mut Env, ask: &mut Vec<Ask>) {
        let bar = Rect::from_min_size(stage.min, vec2(stage.width(), 52.0));
        ui.painter().rect_filled(bar, 0, Color32::from_black_alpha(150));
        let it = self.item().clone();
        ui.scope_builder(egui::UiBuilder::new().max_rect(bar.shrink2(vec2(10.0, 8.0))), |ui| {
            ui.horizontal_centered(|ui| {
                if icon(ui, ic::ARROW_LEFT, "Retour (Échap)", false).clicked() {
                    ask.push(Ask::Close);
                }
                let name = if it.src.contains("://") { it.src.clone() } else {
                    std::path::Path::new(&it.src).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
                };
                let w = (ui.available_width() - 460.0).max(60.0);
                ui.scope(|ui| {
                    ui.set_max_width(w);
                    ui.add(egui::Label::new(RichText::new(name).size(14.0)).truncate());
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let local = !it.src.contains("://");
                    if icon(ui, ic::INFO, "Informations", self.panel == Panel::Info).clicked() {
                        self.flip(Panel::Info);
                    }
                    if let Some(m) = env.info {
                        if icon(ui, ic::TRASH, "Mettre à la corbeille (Suppr)", false).clicked() {
                            ask.push(Ask::Trash(m.id));
                        }
                        if icon(ui, if m.archived { ic::TRAY_ARROW_UP } else { ic::ARCHIVE }, if m.archived { "Désarchiver" } else { "Archiver" }, m.archived).clicked() {
                            ask.push(Ask::Archive(m.id));
                        }
                        if icon(ui, ic::FOLDER_SIMPLE_PLUS, "Ajouter à un album", false).clicked() {
                            ask.push(Ask::AddTo(m.id));
                        }
                        if icon(ui, ic::HEART, "Favori (S)", m.fav).clicked() {
                            ask.push(Ask::Fav(m.id));
                        }
                    }
                    if local && icon(ui, ic::FOLDER_OPEN, "Afficher dans l'Explorateur", false).clicked() {
                        ask.push(Ask::Reveal(PathBuf::from(&it.src)));
                    }
                    if it.kind == Kind::Photo && let Some(Ok(l)) = self.images.get(&it.src) {
                        if icon(ui, ic::COPY, "Copier l'image (Ctrl+C)", false).clicked() {
                            ask.push(Ask::Copy(l.image.clone()));
                        }
                        ui.menu_button(ic::DOTS_THREE, |ui| {
                            let p = PathBuf::from(&it.src);
                            if ui.button(format!("{}  Imprimer…", ic::PRINTER)).clicked() { ask.push(Ask::Print(p.clone())) }
                            if ui.button(format!("{}  Définir en fond d'écran", ic::DESKTOP)).clicked() { ask.push(Ask::Wallpaper(p)) }
                        });
                        if icon(ui, ic::SLIDERS_HORIZONTAL, "Retoucher (E)", false).clicked() {
                            self.start_edit();
                        }
                    }
                });
            });
        });
    }
    fn flip(&mut self, p: Panel) {
        self.panel = if self.panel == p { Panel::None } else { p };
    }
    fn toggle_fs(&mut self, ctx: &egui::Context) {
        self.fullscreen = !self.fullscreen;
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
    }
    pub fn leave_fs(&mut self, ctx: &egui::Context) {
        if self.fullscreen {
            self.toggle_fs(ctx);
        }
    }

    fn arrows(&self, ui: &mut Ui, stage: Rect) -> Option<isize> {
        let mut step = None;
        for (d, g, x, tip) in [(-1isize, ic::CARET_LEFT, stage.left() + 34.0, "Précédent"), (1, ic::CARET_RIGHT, stage.right() - 34.0, "Suivant")] {
            let n = self.i as isize + d;
            if n < 0 || n as usize >= self.items.len() {
                continue;
            }
            // Cachée tant que la souris n'approche pas de ce bord.
            let r = Rect::from_center_size(pos2(x, stage.center().y), vec2(56.0, 120.0));
            let resp = ui.interact(r, ui.scope_id().with(tip), Sense::click());
            let near = ui.input(|i| i.pointer.hover_pos()).is_some_and(|q| {
                stage.contains(q) && (q.x - x).abs() < (stage.width() * 0.16).max(70.0) && (q.y - stage.center().y).abs() < stage.height() * 0.38
            });
            let a = ui.ctx().animate_bool(resp.id, near);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
            if a > 0.0 {
                let on = resp.hovered();
                ui.painter().circle_filled(r.center(), 22.0, Color32::from_black_alpha((a * if on { 200.0 } else { 90.0 }) as u8));
                ui.painter().text(r.center(), Align2::CENTER_CENTER, g, theme::sans(20.0), theme::NIGHT.text.gamma_multiply(a * if on { 1.0 } else { 0.7 }));
            }
            if resp.clicked() {
                step = Some(d);
            }
        }
        step
    }

    // ------------------------------------------------------------------ vidéo

    fn video(&mut self, ui: &mut Ui, frame: &mut eframe::Frame, stage: Rect, env: &mut Env, now: f64, ask: &mut Vec<Ask>) {
        let ctx = ui.ctx().clone();
        let src = self.item().src.clone();
        if self.player.is_none() && self.video_error.is_none() {
            match frame.gl().cloned().ok_or("OpenGL indisponible".to_string()).and_then(|g| Player::new(&ctx, g, env.set)) {
                Ok(p) => self.player = Some(p),
                Err(e) => self.video_error = Some(e),
            }
        }
        if let Some(p) = &mut self.player {
            if self.playing.as_ref() != Some(&src) {
                self.playing = Some(src.clone());
                self.last_move = now;
                self.resume_at = if env.set.resume { env.resume } else { 0.0 };
                p.load(&src, self.resume_at);
                if self.resume_at > 1.0 {
                    self.osd = Some((format!("Reprise à {}", clock(self.resume_at)), now + 2.5));
                }
            }
            p.poll();
            if let Some(t) = p.tune(env.set.video_ai, now) {
                self.osd = Some((t.into(), now + 3.0));
            }
            if let Some(e) = p.error.take() {
                self.video_error = Some(e);
            }
            let ppp = ctx.pixels_per_point();
            let (w, h) = ((stage.width() * ppp).round() as u32, (stage.height() * ppp).round() as u32);
            if w > 0 && h > 0 {
                p.render(frame, w, h);
                if let Some(t) = p.tex {
                    ui.painter().image(t, stage, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
                }
                p.swapped();
            }
            if p.yes("paused-for-cache") || (!p.loaded && self.video_error.is_none()) {
                ui.put(Rect::from_center_size(stage.center(), Vec2::splat(40.0)), egui::Spinner::new().size(34.0).color(c().rust));
            }
        }
        let resp = ui.interact(stage, ui.scope_id().with("video"), Sense::click());
        if resp.double_clicked() {
            self.toggle_fs(&ctx);
            self.toggle_pause();
        } else if resp.clicked() {
            self.toggle_pause();
        }
        if resp.hovered() {
            let s = ctx.input(|i| i.events.iter().map(|e| if let egui::Event::MouseWheel { delta, .. } = e { delta.y } else { 0.0 }).sum::<f32>());
            if s != 0.0 {
                self.volume(s.signum() as f64 * 5.0, env, now);
            }
        }
        if let Some(e) = &self.video_error {
            let t = format!("Lecture impossible\n{e}");
            ui.painter().text(stage.center(), Align2::CENTER_CENTER, t, theme::sans(15.0), theme::NIGHT.text);
        }
        if let Some((t, until)) = &self.osd {
            if now < *until {
                let g = ui.painter().layout_no_wrap(t.clone(), theme::sans(18.0), theme::NIGHT.text);
                let r = Rect::from_min_size(stage.min + vec2(24.0, 70.0), g.size() + vec2(24.0, 14.0));
                ui.painter().rect_filled(r, 6, Color32::from_black_alpha(190));
                ui.painter().galley(r.min + vec2(12.0, 7.0), g, theme::NIGHT.text);
                ctx.request_repaint_after_secs(0.2);
            } else {
                self.osd = None;
            }
        }
        let paused = self.player.as_ref().is_none_or(|p| p.yes("pause") || p.ended);
        let menu = egui::Popup::is_any_open(&ctx);
        if !paused && !menu && self.seeking.is_none() && self.panel == Panel::None && now - self.last_move > 2.5 {
            if self.fullscreen {
                ctx.set_cursor_icon(egui::CursorIcon::None);
            }
            return;
        }
        ctx.request_repaint_after_secs(0.25);
        if let Some(d) = self.arrows(ui, stage) {
            self.go(d, env, ask);
        }
        self.top_bar(ui, stage, env, ask);
        self.controls(ui, stage, env, now, ask);
    }
    fn toggle_pause(&mut self) {
        if let Some(p) = &self.player {
            if p.ended {
                p.cmd(&["seek", "0", "absolute"]);
                p.set("pause", "no");
            } else {
                p.cmd(&["cycle", "pause"]);
            }
        }
    }
    fn volume(&mut self, d: f64, env: &mut Env, now: f64) {
        if let Some(p) = &self.player {
            env.set.volume = (env.set.volume + d).clamp(0.0, 200.0);
            p.set("volume", &env.set.volume.to_string());
            p.set("mute", "no");
            self.osd = Some((format!("Volume {} %", env.set.volume), now + 1.2));
        }
    }
    fn seek(&mut self, d: f64, now: f64) {
        if let Some(p) = &self.player {
            p.cmd(&["seek", &d.to_string(), "relative+exact"]);
            let t = (p.f("time-pos") + d).clamp(0.0, p.f("duration"));
            self.osd = Some((format!("{}  /  {}", clock(t), clock(p.f("duration"))), now + 1.2));
        }
    }

    fn controls(&mut self, ui: &mut Ui, stage: Rect, env: &mut Env, now: f64, ask: &mut Vec<Ask>) {
        let Some(p) = &self.player else { return };
        let (t, d) = (p.f("time-pos"), p.f("duration"));
        let (paused, muted, speed) = (p.yes("pause") || p.ended, p.yes("mute"), p.f("speed"));
        let (ab, looped) = ((p.str("ab-loop-a").parse::<f64>().ok(), p.str("ab-loop-b").parse::<f64>().ok()), p.str("loop-file") == "inf");
        let marks: Vec<(f64, String)> = p.chapters.iter().map(|c| (c.time, c.title.clone().unwrap_or_default())).collect();
        let bar = Rect::from_min_max(pos2(stage.left(), stage.bottom() - 92.0), stage.max);
        ui.interact(bar, ui.scope_id().with("barre"), Sense::click());
        ui.painter().rect_filled(bar, 0, Color32::from_black_alpha(185));
        // Barre de progression
        let line = Rect::from_min_max(pos2(bar.left() + 20.0, bar.top() + 12.0), pos2(bar.right() - 20.0, bar.top() + 32.0));
        let r = ui.interact(line, ui.scope_id().with("temps"), Sense::click_and_drag());
        r.widget_info(|| egui::WidgetInfo::slider(true, t, "Position"));
        let track = Rect::from_center_size(line.center(), vec2(line.width(), if r.hovered() || r.dragged() { 6.0 } else { 4.0 }));
        let frac = |v: f64| if d > 0.0 { (v / d).clamp(0.0, 1.0) as f32 } else { 0.0 };
        if let Some(q) = r.interact_pointer_pos().filter(|_| r.is_pointer_button_down_on() || r.dragged()) {
            let f = ((q.x - line.left()) / line.width()).clamp(0.0, 1.0);
            if self.seeking != Some(f) {
                p.cmd(&["seek", &(f as f64 * d).to_string(), "absolute+keyframes"]);
            }
            self.seeking = Some(f);
        } else if let Some(f) = self.seeking.take() {
            p.cmd(&["seek", &(f as f64 * d).to_string(), "absolute+exact"]);
        }
        let f = self.seeking.unwrap_or(frac(t));
        let pt = ui.painter();
        pt.rect_filled(track, 3, Color32::from_white_alpha(60));
        pt.rect_filled(Rect::from_min_max(track.min, pos2(track.left() + track.width() * f, track.bottom())), 3, theme::NIGHT.rust);
        for (m, _) in &marks {
            pt.rect_filled(Rect::from_center_size(pos2(track.left() + track.width() * frac(*m), track.center().y), vec2(2.0, 9.0)), 0, theme::NIGHT.text);
        }
        for v in [ab.0, ab.1].into_iter().flatten() {
            pt.rect_filled(Rect::from_center_size(pos2(track.left() + track.width() * frac(v), track.center().y), vec2(3.0, 14.0)), 0, theme::NIGHT.patina);
        }
        pt.circle_filled(pos2(track.left() + track.width() * f, track.center().y), 7.0, theme::NIGHT.rust);
        if let Some(q) = r.hover_pos().filter(|_| d > 0.0) {
            let at = ((q.x - line.left()) / line.width()).clamp(0.0, 1.0) as f64 * d;
            let ch = marks.iter().rev().find(|m| m.0 <= at).map(|m| format!("  {}", m.1)).unwrap_or_default();
            pt.text(pos2(q.x, line.top() - 4.0), Align2::CENTER_BOTTOM, clock(at) + &ch, theme::sans(13.0), theme::NIGHT.text);
        }
        let mut pending: Vec<Vec<String>> = vec![];
        let mut cmd = |a: &[&str]| pending.push(a.iter().map(|s| s.to_string()).collect());
        let (mut step, mut fs, mut panel, mut vol) = (0, false, None, None);
        let row = Rect::from_min_max(pos2(bar.left() + 14.0, bar.top() + 38.0), bar.max - vec2(14.0, 8.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(row), |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                if icon(ui, ic::SKIP_BACK, "Précédent (P)", false).clicked() { step = -1 }
                if theme::icon_sized(ui, if paused { ic::PLAY } else { ic::PAUSE }, "Lecture / pause (Espace)", true, 42.0).clicked() {
                    if p.ended { cmd(&["seek", "0", "absolute"]) } else { cmd(&["cycle", "pause"]) }
                }
                if icon(ui, ic::SKIP_FORWARD, "Suivant (N)", false).clicked() { step = 1 }
                let g = if muted || env.set.volume == 0.0 { ic::SPEAKER_SLASH } else { ic::SPEAKER_HIGH };
                if icon(ui, g, "Couper le son (M)", false).clicked() { cmd(&["cycle", "mute"]) }
                let mut v = env.set.volume;
                ui.spacing_mut().slider_width = 90.0;
                if ui.add(egui::Slider::new(&mut v, 0.0..=200.0).show_value(false)).on_hover_text(format!("{v:.0} %")).changed() { vol = Some(v) }
                ui.add_space(8.0);
                ui.label(RichText::new(format!("{}  /  {}", clock(self.seeking.map(|f| f as f64 * d).unwrap_or(t)), clock(d))).size(13.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    if icon(ui, if self.fullscreen { ic::CORNERS_IN } else { ic::CORNERS_OUT }, "Plein écran (F)", false).clicked() { fs = true }
                    for (g, t, k) in [
                        (ic::PLAYLIST, "Liste de lecture et source", Panel::Playlist), (ic::MONITOR_PLAY, "Vidéo et chapitres", Panel::Video),
                        (ic::MUSIC_NOTES, "Audio", Panel::Audio), (ic::SUBTITLES, "Sous-titres", Panel::Subs),
                    ] {
                        if icon(ui, g, t, self.panel == k).clicked() { panel = Some(k) }
                    }
                    if icon(ui, ic::SPARKLE, "Amélioration IA de la vidéo (I)", env.set.video_ai).clicked() { env.set.video_ai = !env.set.video_ai }
                    if ui.available_width() > 200.0 {
                        if icon(ui, ic::CAMERA, "Capturer l'image (C)", false).clicked() { cmd(&["capture"]) }
                        let tip = match ab { (None, _) => "Boucle A-B : marquer le début", (Some(_), None) => "Boucle A-B : marquer la fin", _ => "Annuler la boucle A-B" };
                        if icon(ui, ic::ARROWS_LEFT_RIGHT, tip, ab.0.is_some()).clicked() { cmd(&["ab-loop"]) }
                        if icon(ui, ic::REPEAT_ONCE, "Lire en boucle", looped).clicked() { cmd(&["cycle-values", "loop-file", "inf", "no"]) }
                        if icon(ui, ic::SKIP_FORWARD_CIRCLE, "Image suivante (.)", false).clicked() { cmd(&["frame-step"]) }
                    }
                    ui.menu_button(format!("{speed}×"), |ui| {
                        for s in ["0.25", "0.5", "0.75", "1", "1.25", "1.5", "1.75", "2", "3", "4"] {
                            if ui.selectable_label(speed.to_string() == s, format!("{s}×")).clicked() { cmd(&["set", "speed", s]) }
                        }
                    }).response.on_hover_text("Vitesse ([ et ])");
                });
            });
        });
        for a in &pending {
            if a[0] == "capture" {
                self.capture(ask);
            } else {
                p.cmd(&a.iter().map(String::as_str).collect::<Vec<_>>());
            }
        }
        if let Some(v) = vol {
            self.volume(v - env.set.volume, env, now);
        }
        if fs {
            self.toggle_fs(ui.ctx());
        }
        if let Some(k) = panel {
            self.flip(k);
        }
        if step != 0 {
            self.go(step, env, ask);
        }
    }
    fn capture(&self, ask: &mut Vec<Ask>) {
        let Some(p) = &self.player else { return };
        let it = self.item();
        let src = PathBuf::from(&it.src);
        let dir = if it.src.contains("://") { None } else { src.parent().map(|p| p.to_path_buf()) }
            .or_else(|| std::env::var_os("USERPROFILE").map(|u| PathBuf::from(u).join("Pictures")))
            .unwrap_or_default();
        let stem = if it.src.contains("://") { "flux".into() } else { src.file_stem().unwrap_or_default().to_string_lossy().into_owned() };
        let out = media::free_path(&dir, &format!("{stem} {}", clock(p.f("time-pos")).replace(':', "-")), "png");
        p.cmd(&["screenshot-to-file", &out.to_string_lossy(), "subtitles"]);
        ask.push(Ask::Toast(format!("Image enregistrée : {}", out.file_name().unwrap_or_default().to_string_lossy())));
    }

    fn side_panel(&mut self, ui: &mut Ui, env: &mut Env, ask: &mut Vec<Ask>) {
        let title = match self.panel {
            Panel::Info => "Informations", Panel::Audio => "Audio", Panel::Subs => "Sous-titres", Panel::Video => "Vidéo", _ => "Source et liste",
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new(title).font(theme::serif(26.0)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon(ui, ic::X, "Fermer le panneau", false).clicked() {
                    self.panel = Panel::None;
                }
            });
        });
        ui.add_space(6.0);
        if self.panel == Panel::Info {
            return self.info(ui, env);
        }
        if self.panel == Panel::Playlist {
            ui.horizontal(|ui| {
                if ui.button(format!("{}  Fichier…", ic::FOLDER_OPEN)).clicked() { ask.push(Ask::OpenFile) }
                if ui.button(format!("{}  Flux réseau…", ic::GLOBE)).clicked() { ask.push(Ask::OpenUrl) }
            });
            ui.add_space(6.0);
            let mut to = None;
            let names: Vec<_> = self.items.iter().enumerate().filter(|(_, i)| i.kind == Kind::Video).collect();
            for (n, i) in names.iter().take(400) {
                let name = std::path::Path::new(&i.src).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| i.src.clone());
                if ui.add(egui::Button::selectable(*n == self.i, name).truncate().min_size(vec2(ui.available_width(), 30.0))).clicked() { to = Some(*n) }
            }
            if let Some(n) = to {
                self.jump(n, env, ask);
            }
            return;
        }
        let Some(p) = &self.player else {
            ui.label(theme::muted("Ouvrez une vidéo pour accéder à ces réglages."));
            return;
        };
        let tracks = |ui: &mut Ui, kind: &str, prop: &str, none: Option<&str>| {
            let v: Vec<_> = p.tracks.iter().filter(|t| t.kind == kind).collect();
            if let Some(n) = none && ui.radio(!v.iter().any(|t| t.selected), n).clicked() {
                p.set(prop, "no");
            }
            for t in &v {
                if ui.radio(t.selected, t.label()).clicked() {
                    p.set(prop, &t.id.to_string());
                }
            }
            if v.is_empty() {
                ui.label(theme::muted("Aucune piste dans ce fichier."));
            }
        };
        let delay = |ui: &mut Ui, k: &str| {
            let mut v = p.f(k);
            ui.label(theme::muted("Décalage"));
            ui.horizontal(|ui| {
                if ui.add(egui::DragValue::new(&mut v).speed(0.05).suffix(" s").fixed_decimals(2)).changed() { p.set(k, &v.to_string()) }
                for d in [-0.1, 0.1] {
                    if ui.button(format!("{d:+}")).clicked() { p.set(k, &(v + d).to_string()) }
                }
                if ui.button("0").clicked() { p.set(k, "0") }
            });
        };
        match self.panel {
            Panel::Subs => {
                tracks(ui, "sub", "sid", Some("Désactivés"));
                ui.add_space(8.0);
                if ui.button(format!("{}  Charger un fichier…", ic::FILE_PLUS)).clicked()
                    && let Some(f) = rfd::FileDialog::new().add_filter("Sous-titres", media::SUB_EXT).pick_file()
                {
                    p.cmd(&["sub-add", &f.to_string_lossy(), "select"]);
                }
                ui.add_space(10.0);
                delay(ui, "sub-delay");
                ui.label(theme::muted("Taille"));
                if ui.add(egui::Slider::new(&mut env.set.sub_size, 18.0..=110.0).fixed_decimals(0)).changed() {
                    p.set("sub-font-size", &env.set.sub_size.to_string());
                }
                ui.label(theme::muted("Position verticale"));
                let id = ui.scope_id().with("subpos");
                let mut v = ui.data(|d| d.get_temp(id).unwrap_or(100.0f64));
                if ui.add(egui::Slider::new(&mut v, 0.0..=100.0).fixed_decimals(0)).changed() {
                    p.set("sub-pos", &v.to_string());
                    ui.data_mut(|d| d.insert_temp(id, v));
                }
            }
            Panel::Audio => {
                tracks(ui, "audio", "aid", Some("Désactivé"));
                ui.add_space(10.0);
                delay(ui, "audio-delay");
                ui.add_space(6.0);
                let id = ui.scope_id().with("norm");
                let mut on = ui.data(|d| d.get_temp(id).unwrap_or(false));
                if theme::switch(ui, &mut on, "Égaliser les volumes", "Remonte les dialogues, calme les explosions") {
                    p.cmd(&["af", if on { "add" } else { "remove" }, if on { "@norm:lavfi=[dynaudnorm=g=11:p=0.85]" } else { "@norm" }]);
                    ui.data_mut(|d| d.insert_temp(id, on));
                }
                ui.add_space(10.0);
                ui.label(theme::muted("Sortie audio"));
                let cur = p.str("audio-device").to_string();
                for (n, d) in p.devices() {
                    if ui.add(egui::RadioButton::new(cur == n, d)).clicked() { p.set("audio-device", &n) }
                }
            }
            Panel::Video => {
                ui.label(theme::muted("Piste vidéo"));
                tracks(ui, "video", "vid", None);
                ui.add_space(8.0);
                ui.label(theme::muted("Format d'image"));
                ui.horizontal_wrapped(|ui| {
                    for (n, v) in [("Auto", "no"), ("16:9", "16:9"), ("4:3", "4:3"), ("21:9", "21:9"), ("1:1", "1:1"), ("9:16", "9:16")] {
                        if ui.button(n).clicked() { p.set("video-aspect-override", v) }
                    }
                });
                ui.horizontal(|ui| {
                    if ui.button("Remplir").on_hover_text("Rogne les bandes noires").clicked() { p.set("panscan", "1") }
                    if ui.button("Ajuster").clicked() { p.set("panscan", "0") }
                    if ui.button(format!("{}  Pivoter", ic::ARROW_CLOCKWISE)).clicked() { p.cmd(&["cycle-values", "video-rotate", "90", "180", "270", "0"]) }
                });
                let mut de = p.yes("deinterlace");
                if theme::switch(ui, &mut de, "Désentrelacer", "Pour les DVD et enregistrements TV") { p.set("deinterlace", if de { "yes" } else { "no" }) }
                ui.add_space(8.0);
                for (n, k) in [("Luminosité", "brightness"), ("Contraste", "contrast"), ("Saturation", "saturation"), ("Gamma", "gamma")] {
                    let id = ui.scope_id().with(k);
                    let mut v = ui.data(|d| d.get_temp(id).unwrap_or(0.0f64));
                    let r = ui.add(egui::Slider::new(&mut v, -100.0..=100.0).fixed_decimals(0).text(n));
                    if r.double_clicked() { v = 0.0 }
                    if r.changed() || r.double_clicked() {
                        p.set(k, &v.to_string());
                        ui.data_mut(|d| d.insert_temp(id, v));
                    }
                }
                if !p.chapters.is_empty() {
                    ui.add_space(10.0);
                    ui.label(theme::muted("Chapitres"));
                    for (n, c) in p.chapters.iter().enumerate() {
                        let t = c.title.clone().unwrap_or_else(|| format!("Chapitre {}", n + 1));
                        if ui.button(format!("{}   {t}", clock(c.time))).clicked() { p.cmd(&["seek", &c.time.to_string(), "absolute+exact"]) }
                    }
                }
                ui.add_space(10.0);
                let (w, h) = p.size();
                let hw = match p.str("hwdec-current") { "" | "no" => "processeur".into(), s => format!("carte graphique ({s})") };
                ui.label(theme::muted(format!("{w}×{h} à {:.0} images/s, décodage : {hw}, images perdues : {}{}", p.f("estimated-vf-fps"), p.f("frame-drop-count"), if p.ai_on { ", IA active" } else { "" })));
            }
            _ => {}
        }
    }

    fn info(&mut self, ui: &mut Ui, env: &mut Env) {
        let Some(m) = env.info else {
            ui.add(egui::Label::new(self.item().src.clone()).wrap());
            ui.label(theme::muted("Ce fichier n'est pas dans la photothèque."));
            return;
        };
        if self.note.as_ref().is_none_or(|n| n.0 != m.id) {
            self.note = Some((m.id, m.note.clone()));
        }
        let n = self.note.as_mut().unwrap();
        ui.add(egui::TextEdit::multiline(&mut n.1).hint_text("Ajouter une description").desired_rows(2).desired_width(f32::INFINITY));
        ui.add_space(8.0);
        let mut line = |g: &str, a: String, b: String| {
            if a.is_empty() { return }
            ui.horizontal(|ui| {
                ui.label(RichText::new(g).size(20.0).color(c().patina));
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.add(egui::Label::new(a).wrap());
                    if !b.is_empty() { ui.add(egui::Label::new(theme::muted(b).size(12.5)).wrap()); }
                });
            });
            ui.add_space(6.0);
        };
        line(ic::CALENDAR_BLANK, media::long_date(m.taken), media::dt(m.taken).format("%H:%M").to_string());
        let mut d = vec![];
        if m.w > 0 { d.push(format!("{}×{}", m.w, m.h)) }
        if m.w > 0 && m.kind == Kind::Photo { d.push(format!("{:.1} Mpx", m.w as f64 * m.h as f64 / 1e6)) }
        if m.duration > 0.0 { d.push(clock(m.duration)) }
        d.push(crate::app::bytes(m.size));
        line(ic::IMAGE, m.name(), d.join("  ·  "));
        line(ic::CAMERA, m.camera.clone(), m.exposure.clone());
        line(ic::MAP_PIN, m.place.clone(), m.lat.zip(m.lon).map(|(a, b)| format!("{a:.5}, {b:.5}")).unwrap_or_default());
        line(ic::FOLDER, m.path.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(), String::new());
    }
    /// Description modifiée depuis le dernier appel.
    pub fn take_note(&mut self, current: &crate::db::Media) -> Option<(i64, String)> {
        self.note.clone().filter(|n| n.0 == current.id && n.1 != current.note)
    }

    // --------------------------------------------------------------- retouche

    fn start_edit(&mut self) {
        if let Some(Ok(l)) = self.images.get(&self.item().src) {
            let base = media::fit(&l.image, 1500, 1500);
            self.editing = Some(Editing { e: Edit::default(), shown: None, base, tex: None, tab: Tab::Adjust, ratio: None, drag: None, pen: (PENS[0], 0.006) });
            self.slideshow = false;
        }
    }
    fn edit_stage(&mut self, ui: &mut Ui, stage: Rect) {
        let Some(ed) = &mut self.editing else { return };
        let cropping = ed.tab == Tab::Crop;
        let inking = ed.tab == Tab::Ink;
        let key = (if cropping || inking { Edit { crop: [0.0, 0.0, 1.0, 1.0], ..ed.e.clone() } } else { ed.e.clone() }, cropping);
        if ed.shown.as_ref() != Some(&key) {
            let i = color(&edit::apply(&ed.base, &key.0));
            match &mut ed.tex {
                Some(t) => t.set(i, TextureOptions::LINEAR),
                None => ed.tex = Some(ui.ctx().load_texture("retouche", i, TextureOptions::LINEAR)),
            }
            ed.shown = Some(key);
        }
        let t = ed.tex.as_ref().unwrap();
        let area = stage.shrink(40.0);
        let s = t.resolution_vec2();
        let r = Rect::from_center_size(area.center(), s * (area.width() / s.x).min(area.height() / s.y));
        ui.painter().image(t.id(), r, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
        if inking {
            let resp = ui.interact(r, ui.scope_id().with("encre"), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::Crosshair);
            if let Some(q) = resp.interact_pointer_pos().filter(|_| resp.is_pointer_button_down_on()) {
                let n = ((q - r.min) / r.size()).clamp(Vec2::ZERO, Vec2::splat(1.0));
                if ed.drag.is_none() {
                    ed.drag = Some(5);
                    ed.e.strokes.push(edit::Stroke { pts: vec![], color: ed.pen.0, width: ed.pen.1 });
                }
                if let Some(s) = ed.e.strokes.last_mut() && s.pts.last() != Some(&[n.x, n.y]) {
                    s.pts.push([n.x, n.y]);
                }
            } else {
                ed.drag = None;
            }
            return;
        }
        if !cropping {
            return;
        }
        let k = &mut ed.e.crop;
        let at = |x: f32, y: f32| pos2(r.left() + x * r.width(), r.top() + y * r.height());
        let cr = Rect::from_min_max(at(k[0], k[1]), at(k[2], k[3]));
        let resp = ui.interact(r.expand(14.0), ui.scope_id().with("cadre"), Sense::drag());
        let corners = [cr.left_top(), cr.right_top(), cr.right_bottom(), cr.left_bottom()];
        if resp.drag_started() && let Some(p) = ui.ctx().input(|i| i.pointer.press_origin()) {
            ed.drag = corners.iter().position(|q| q.distance(p) < 26.0).or(cr.contains(p).then_some(4));
        }
        if resp.dragged() && let Some(n) = ed.drag {
            let d = resp.drag_delta() / r.size();
            if n == 4 {
                let (dx, dy) = (d.x.clamp(-k[0], 1.0 - k[2]), d.y.clamp(-k[1], 1.0 - k[3]));
                *k = [k[0] + dx, k[1] + dy, k[2] + dx, k[3] + dy];
            } else {
                let (xi, yi) = (if n == 0 || n == 3 { 0 } else { 2 }, if n < 2 { 1 } else { 3 });
                let m = 0.05;
                k[xi] = if xi == 0 { (k[0] + d.x).clamp(0.0, k[2] - m) } else { (k[2] + d.x).clamp(k[0] + m, 1.0) };
                if let Some(q) = ed.ratio {
                    // Hauteur imposée par le format, bornée à l'image.
                    let h = (k[2] - k[0]) * s.x / s.y / q;
                    let room = if yi == 1 { k[3] } else { 1.0 - k[1] };
                    let h2 = h.min(room);
                    if h2 < h {
                        let w = h2 * q * s.y / s.x;
                        if xi == 0 { k[0] = k[2] - w } else { k[2] = k[0] + w }
                    }
                    if yi == 1 { k[1] = k[3] - h2 } else { k[3] = k[1] + h2 }
                } else {
                    k[yi] = if yi == 1 { (k[1] + d.y).clamp(0.0, k[3] - m) } else { (k[3] + d.y).clamp(k[1] + m, 1.0) };
                }
            }
        }
        if resp.drag_stopped() {
            ed.drag = None;
        }
        let p = ui.painter();
        let shade = Color32::from_black_alpha(150);
        for q in [
            Rect::from_min_max(r.min, pos2(r.right(), cr.top())), Rect::from_min_max(pos2(r.left(), cr.bottom()), r.max),
            Rect::from_min_max(pos2(r.left(), cr.top()), cr.left_bottom()), Rect::from_min_max(cr.right_top(), pos2(r.right(), cr.bottom())),
        ] {
            p.rect_filled(q, 0, shade);
        }
        let st = egui::Stroke::new(1.0, Color32::from_white_alpha(90));
        for i in 1..3 {
            let f = i as f32 / 3.0;
            p.vline(cr.left() + cr.width() * f, cr.y_range(), st);
            p.hline(cr.x_range(), cr.top() + cr.height() * f, st);
        }
        p.rect_stroke(cr, 0, egui::Stroke::new(1.5, theme::NIGHT.text), egui::StrokeKind::Inside);
        for q in corners {
            p.circle_filled(q, 7.0, theme::NIGHT.rust);
        }
    }
    fn edit_panel(&mut self, ui: &mut Ui, ask: &mut Vec<Ask>) {
        let mut close = false;
        let mut save = false;
        let ed = self.editing.as_mut().unwrap();
        ui.label(RichText::new("Retoucher").font(theme::serif(26.0)));
        ui.horizontal(|ui| {
            for (t, n) in [(Tab::Adjust, "Réglages"), (Tab::Crop, "Cadrage"), (Tab::Looks, "Ambiances"), (Tab::Ink, "Dessin")] {
                ui.spacing_mut().item_spacing.x = 2.0;
                ui.spacing_mut().button_padding.x = 9.0;
                if ui.selectable_label(ed.tab == t, n).clicked() { ed.tab = t }
            }
        });
        ui.add_space(8.0);
        let e = &mut ed.e;
        match ed.tab {
            Tab::Adjust => {
                if ui.button(format!("{}  Automatique", ic::MAGIC_WAND)).clicked() { edit::auto(&ed.base, e) }
                ui.add_space(6.0);
                for (n, v, lo) in [
                    ("Lumière", &mut e.light, -1.0), ("Contraste", &mut e.contrast, -1.0), ("Hautes lumières", &mut e.highlights, -1.0),
                    ("Ombres", &mut e.shadows, -1.0), ("Saturation", &mut e.saturation, -1.0), ("Chaleur", &mut e.warmth, -1.0),
                    ("Teinte", &mut e.tint, -1.0), ("Netteté", &mut e.sharp, 0.0), ("Vignettage", &mut e.vignette, 0.0),
                ] {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.label(theme::muted(n).size(12.5));
                    let r = ui.add(egui::Slider::new(v, lo..=1.0).custom_formatter(|v, _| format!("{:.0}", v * 100.0)));
                    if r.double_clicked() { *v = 0.0 }
                    ui.add_space(3.0);
                }
            }
            Tab::Crop => {
                let s = ed.tex.as_ref().map(|t| t.resolution_vec2()).unwrap_or(vec2(1.0, 1.0));
                ui.horizontal_wrapped(|ui| {
                    for (n, q) in [("Libre", None), ("Original", Some(s.x / s.y)), ("1:1", Some(1.0)), ("4:3", Some(4.0 / 3.0)), ("3:2", Some(1.5)), ("16:9", Some(16.0 / 9.0)), ("9:16", Some(9.0 / 16.0)), ("4:5", Some(0.8))] {
                        if ui.button(n).clicked() {
                            ed.ratio = q;
                            e.crop = match q {
                                None => [0.0, 0.0, 1.0, 1.0],
                                Some(q) => {
                                    let (w, h) = if s.x / s.y > q { (q * s.y / s.x, 1.0) } else { (1.0, s.x / s.y / q) };
                                    [(1.0 - w) / 2.0, (1.0 - h) / 2.0, (1.0 + w) / 2.0, (1.0 + h) / 2.0]
                                }
                            };
                        }
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button(format!("{}  Pivoter", ic::ARROW_CLOCKWISE)).clicked() {
                        e.quarter = (e.quarter + 1) % 4;
                        e.crop = [0.0, 0.0, 1.0, 1.0];
                        ed.ratio = None;
                    }
                    if ui.button(format!("{}  Miroir", ic::FLIP_HORIZONTAL)).clicked() { e.flip = !e.flip }
                });
                ui.add_space(6.0);
                ui.label(theme::muted("Redresser"));
                let r = ui.add(egui::Slider::new(&mut e.angle, -45.0..=45.0).suffix("°").fixed_decimals(1));
                if r.double_clicked() { e.angle = 0.0 }
            }
            Tab::Ink => {
                ui.label(theme::muted("Couleur"));
                ui.horizontal(|ui| {
                    for p in PENS {
                        let (q, resp) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::click());
                        ui.painter().circle_filled(q.center(), 12.0, Color32::from_rgb(p[0], p[1], p[2]));
                        if ed.pen.0 == p { ui.painter().circle_stroke(q.center(), 15.0, egui::Stroke::new(2.0, c().rust)); }
                        if resp.clicked() { ed.pen.0 = p }
                    }
                });
                ui.label(theme::muted("Épaisseur"));
                ui.add(egui::Slider::new(&mut ed.pen.1, 0.001..=0.05).logarithmic(true).show_value(false));
                ui.horizontal(|ui| {
                    if ui.button(format!("{}  Annuler le trait", ic::ARROW_COUNTER_CLOCKWISE)).clicked() { e.strokes.pop(); }
                    if ui.button("Tout effacer").clicked() { e.strokes.clear() }
                });
            }
            Tab::Looks => {
                for (n, l) in edit::LOOKS.iter().enumerate() {
                    if ui.add(egui::Button::selectable(e.look == n, *l).min_size(vec2(ui.available_width(), 34.0))).clicked() { e.look = n }
                }
                if e.look > 0 {
                    ui.label(theme::muted("Intensité"));
                    ui.add(egui::Slider::new(&mut e.look_mix, 0.0..=1.0).custom_formatter(|v, _| format!("{:.0} %", v * 100.0)));
                }
            }
        }
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            save = ui.add_enabled_ui(ed.e != Edit::default(), |ui| theme::primary(ui, "Enregistrer une copie")).inner.clicked();
            close = ui.button("Annuler").clicked();
        });
        ui.label(theme::muted("L'original n'est jamais modifié.").size(12.5));
        if save && let Some(Ok(l)) = self.images.get(&self.items[self.i].src) {
            let (i, e, tx, ctx) = (l.image.clone(), ed.e.clone(), self.tx.clone(), ui.ctx().clone());
            let out = copy_path(std::path::Path::new(&self.items[self.i].src), "-retouche");
            let id = self.items[self.i].id;
            ask.push(Ask::Toast("Enregistrement…".into()));
            std::thread::spawn(move || {
                let r = media::save(&edit::apply(&i, &e), &out).map(|_| out);
                let _ = tx.send(Msg::Saved(id, r));
                ctx.request_repaint();
            });
            close = true;
        }
        if close {
            self.editing = None;
        }
    }

    // ---------------------------------------------------------------- clavier

    fn keys(&mut self, ctx: &egui::Context, env: &mut Env, ask: &mut Vec<Ask>) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let now = ctx.input(|i| i.time);
        let k = |k: Key| ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, k));
        if k(Key::Escape) {
            if self.editing.is_some() {
                self.editing = None;
            } else if self.fullscreen {
                self.toggle_fs(ctx);
            } else {
                ask.push(Ask::Close);
            }
            return;
        }
        if self.editing.is_some() {
            return;
        }
        if k(Key::F) || k(Key::F11) {
            self.toggle_fs(ctx);
        }
        if let Some(m) = env.info {
            if k(Key::S) { ask.push(Ask::Fav(m.id)) }
            if k(Key::Delete) { ask.push(Ask::Trash(m.id)) }
        }
        if self.item().kind == Kind::Photo {
            if k(Key::ArrowRight) || k(Key::Space) || k(Key::PageDown) { self.go(1, env, ask) }
            else if k(Key::ArrowLeft) || k(Key::PageUp) { self.go(-1, env, ask) }
            else if k(Key::I) { self.toggle_ai(env) }
            else if k(Key::E) { self.start_edit() }
            else if ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy)))
                && let Some(Ok(l)) = self.images.get(&self.item().src)
            {
                ask.push(Ask::Copy(l.image.clone()));
            }
            return;
        }
        for (key, d) in [(Key::ArrowRight, 5.0), (Key::ArrowLeft, -5.0)] {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, key)) { self.seek(d * 12.0, now) }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, key)) { self.seek(d / 5.0, now) }
            if k(key) { self.seek(d, now) }
        }
        if k(Key::Space) || k(Key::K) { self.toggle_pause() }
        if k(Key::ArrowUp) { self.volume(5.0, env, now) }
        if k(Key::ArrowDown) { self.volume(-5.0, env, now) }
        if k(Key::N) || k(Key::PageDown) { return self.go(1, env, ask) }
        if k(Key::P) || k(Key::PageUp) { return self.go(-1, env, ask) }
        if k(Key::I) { env.set.video_ai = !env.set.video_ai }
        if k(Key::C) { self.capture(ask) }
        let Some(p) = &self.player else { return };
        if k(Key::M) { p.cmd(&["cycle", "mute"]) }
        if k(Key::Period) { p.cmd(&["frame-step"]) }
        if k(Key::Comma) { p.cmd(&["frame-back-step"]) }
        if k(Key::V) { p.cmd(&["cycle", "sid"]) }
        if k(Key::B) { p.cmd(&["cycle", "aid"]) }
        if k(Key::G) { p.cmd(&["add", "sub-delay", "-0.05"]) }
        if k(Key::H) { p.cmd(&["add", "sub-delay", "0.05"]) }
        for (key, f) in [(Key::OpenBracket, 1.0 / 1.1), (Key::CloseBracket, 1.1)] {
            if k(key) {
                let s = ((p.f("speed") * f).clamp(0.1, 8.0) * 100.0).round() / 100.0;
                p.set("speed", &s.to_string());
                self.osd = Some((format!("Vitesse {s}×"), now + 1.2));
            }
        }
    }
}

/// « photo-retouche.jpg » à côté de l'original ; les formats non inscriptibles passent en JPEG.
fn copy_path(p: &std::path::Path, suffix: &str) -> PathBuf {
    let e = media::ext(p);
    let e = if ["png", "webp", "bmp", "tif", "tiff"].contains(&e.as_str()) { e } else { "jpg".into() };
    let stem = p.file_stem().unwrap_or_default().to_string_lossy();
    media::free_path(p.parent().unwrap_or(std::path::Path::new(".")), &format!("{stem}{suffix}"), &e)
}

/// Portion de texture qui remplit un cadre sans déformer l'image.
pub fn cover_uv(img: f32, frame: f32) -> Rect {
    let (w, h) = if img > frame { (frame / img, 1.0) } else { (1.0, img / frame) };
    Rect::from_center_size(pos2(0.5, 0.5), vec2(w, h))
}

fn checker(p: &egui::Painter, r: Rect, i: &RgbaImage) {
    // Un simple fond gris derrière les images réellement transparentes (coins testés).
    let (w, h) = (i.width() - 1, i.height() - 1);
    if [(0, 0), (w, 0), (0, h), (w, h)].iter().any(|(x, y)| i.get_pixel(*x, *y)[3] < 255) {
        p.rect_filled(r, 0, Color32::from_gray(48));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Les flèches n'apparaissent que près de leur bord, et un clic change d'élément, photo ou vidéo.
    #[test]
    fn edge_arrows() {
        let it = |s: &str, kind| Item { id: None, src: s.into(), kind };
        let mut v = Viewer::new(vec![it("a.jpg", Kind::Photo), it("b.mp4", Kind::Video), it("c.jpg", Kind::Photo)], 1);
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 600.0));
        let mut t = 0.0;
        let mut frame = |v: &mut Viewer, events: Vec<egui::Event>| {
            t += 0.5;
            let input = egui::RawInput { screen_rect: Some(screen), time: Some(t), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                if let Some(d) = v.arrows(ui, screen) {
                    v.i = (v.i as isize + d) as usize;
                }
            });
            out.textures_delta.clear();
            out.shapes.iter().filter(|s| matches!(s.shape, egui::Shape::Circle(_))).count()
        };
        let to = |x: f32| vec![egui::Event::PointerMoved(pos2(x, 300.0))];
        let click = |x: f32, pressed| vec![egui::Event::PointerButton { pos: pos2(x, 300.0), button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }];
        let mut shown = |v: &mut Viewer, x: f32| {
            for _ in 0..3 { frame(v, to(x)); }
            frame(v, vec![])
        };
        assert_eq!(shown(&mut v, 500.0), 0);
        assert_eq!(shown(&mut v, 120.0), 1);
        assert_eq!(shown(&mut v, 966.0), 1);
        frame(&mut v, click(966.0, true));
        frame(&mut v, click(966.0, false));
        assert_eq!(v.i, 2);
        for _ in 0..2 {
            frame(&mut v, to(34.0));
            frame(&mut v, vec![]);
            frame(&mut v, click(34.0, true));
            frame(&mut v, click(34.0, false));
        }
        assert_eq!(v.i, 0);
    }
}
