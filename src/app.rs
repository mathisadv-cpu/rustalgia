//! Fenêtre principale : galerie, dossiers, albums, recherche, corbeille et réglages.
use crate::{ai::Ai, db::{Album, Db, Kind, Media, Settings, Sort}, media::{self, ScanState}, theme::{self, c, icon}, thumbs::Thumbs, update};
use crate::viewer::{Ask, Env, Item, Viewer, clock, cover_uv};
use chrono::Datelike;
use egui::{Align2, Color32, Key, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use egui_phosphor::regular as ic;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, atomic::Ordering::Relaxed};

pub fn bytes(b: i64) -> String {
    let b = b as f64;
    let v = if b >= 1e9 { format!("{:.1} Go", b / 1e9) } else if b >= 1e6 { format!("{:.1} Mo", b / 1e6) } else { format!("{:.0} Ko", b / 1e3) };
    v.replace('.', ",")
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
enum View {
    Gallery,
    Videos,
    Favorites,
    Memories,
    Explore,
    Albums,
    Album(i64),
    Folder(PathBuf),
    Place(String),
    Camera(String),
    Screenshots,
    Archive,
    Trash,
    Duplicates,
    Settings,
}

enum Modal {
    NewAlbum(Vec<i64>, String),
    Rename(i64, String),
    DeleteAlbum(i64),
    AddTo(Vec<i64>),
    Purge(Vec<i64>),
    Url(String),
}

enum Act {
    Go(View),
    Open(Vec<i64>, usize),
    Toggle(i64),
    Range(Vec<i64>, i64),
    Fav(Vec<i64>, bool),
    Archive(Vec<i64>, bool),
    Trash(Vec<i64>),
    Restore(Vec<i64>),
    Modal(Modal),
    AddTo(i64, Vec<i64>),
    RemoveFrom(i64, Vec<i64>),
    Export(Vec<i64>),
    Collage(Vec<i64>),
    Reveal(PathBuf),
    Print(PathBuf),
    Wallpaper(PathBuf),
    CopyPath(PathBuf),
    AddFolder,
    RemoveFolder(PathBuf),
    Import,
    OpenFile,
    FindDuplicates,
    Rescan,
    Defaults,
}

struct Cell {
    id: i64,
    x: f32,
    w: f32,
}
enum RowKind {
    Header(String),
    Cells(Vec<Cell>),
}
struct Row {
    y: f32,
    h: f32,
    kind: RowKind,
}
#[derive(Default)]
struct Layout {
    key: Option<(u64, View, String, u32, u32)>,
    ids: Arc<Vec<i64>>,
    rows: Vec<Row>,
    years: Vec<(i32, f32)>,
    height: f32,
}

pub struct App {
    db: Db,
    set: Settings,
    saved: Settings,
    save_at: f64,
    media: Vec<Media>,
    index: HashMap<i64, usize>,
    albums: Vec<Album>,
    rev: u64,
    reload_at: f64,
    view: View,
    search: String,
    sel: HashSet<i64>,
    anchor: Option<i64>,
    layout: Layout,
    thumbs: Thumbs,
    ai: Option<Ai>,
    viewer: Option<Viewer>,
    scan: Arc<ScanState>,
    upd: update::Shared,
    defaults: Option<(std::time::Instant, crate::defaults::Status)>,
    toast: Option<(String, f64)>,
    modal: Option<Modal>,
    dups: Option<Vec<Vec<i64>>>,
    jobs: (crossbeam_channel::Sender<Job>, crossbeam_channel::Receiver<Job>),
    dup_running: bool,
    scroll_to: Option<f32>,
    cjk: bool,
    trim_at: f64,
    cjk_rev: u64,
}
enum Job {
    Dups(Vec<Vec<i64>>),
    Toast(String),
    Added(PathBuf, Option<i64>),
    Rescan,
}

fn users(d: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join(d)
}

impl App {
    pub fn new(cc: &eframe::CreationContext, args: Vec<String>) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let ctx = &cc.egui_ctx;
        let db = Db::open()?;
        let set = db.settings();
        theme::fonts(ctx, false);
        theme::apply(ctx, set.dark);
        let mut a = Self {
            thumbs: Thumbs::new(ctx), db, saved: set.clone(), set, save_at: 0.0, media: vec![], index: HashMap::new(), albums: vec![],
            rev: 0, reload_at: 0.0, view: View::Gallery, search: String::new(), sel: HashSet::new(), anchor: None,
            layout: Layout::default(), ai: None, viewer: None, scan: Arc::default(), upd: Default::default(), defaults: None, toast: None,
            modal: None, dups: None, jobs: crossbeam_channel::unbounded(), dup_running: false, scroll_to: None, cjk: false, trim_at: f64::MAX, cjk_rev: 0,
        };
        a.reload();
        if a.set.setup_done {
            media::scan(a.set.folders.clone(), a.scan.clone(), ctx.clone());
        }
        if a.set.auto_update && !cfg!(debug_assertions) {
            update::check(a.upd.clone(), ctx.clone());
        }
        a.open_paths(args);
        Ok(a)
    }

    fn reload(&mut self) {
        match self.db.all() {
            Ok(m) => self.media = m,
            Err(e) => self.toast = Some((format!("Lecture de l'index impossible : {e}"), f64::MAX)),
        }
        self.index = self.media.iter().enumerate().map(|(i, m)| (m.id, i)).collect();
        self.albums = self.db.albums().unwrap_or_default();
        self.sel.retain(|i| self.index.contains_key(i));
        self.rev += 1;
    }
    fn get(&self, id: i64) -> Option<&Media> {
        self.index.get(&id).map(|i| &self.media[*i])
    }
    fn say(&mut self, ctx: &egui::Context, s: impl Into<String>) {
        self.toast = Some((s.into(), ctx.input(|i| i.time) + 4.0));
        ctx.request_repaint();
    }

    fn open_paths(&mut self, args: Vec<String>) {
        let mut items = vec![];
        for a in args.into_iter().filter(|a| !a.starts_with('/')) {
            if a.contains("://") {
                items.push(Item { id: None, src: a, kind: Kind::Video });
                continue;
            }
            let p = std::path::absolute(&a).unwrap_or(PathBuf::from(&a));
            if p.is_dir() {
                self.view = View::Folder(p);
            } else if p.is_file() {
                // Une extension inconnue est confiée au lecteur, qui sait lire presque tout.
                items.push(self.item(&p, media::kind_of(&p).unwrap_or(Kind::Video)));
            }
        }
        // Un seul fichier : on navigue aussi dans ses voisins, comme dans une visionneuse classique.
        if let [one] = &items[..]
            && !one.src.contains("://")
            && let Some(dir) = Path::new(&one.src).parent()
            && let Ok(rd) = std::fs::read_dir(dir)
        {
            let one = one.clone();
            let mut v: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| media::kind_of(p).is_some()).collect();
            v.sort_by_key(|p| p.to_string_lossy().to_lowercase());
            let mut n: Vec<_> = v.iter().map(|p| self.item(p, media::kind_of(p).unwrap())).collect();
            let i = n.iter().position(|i| i.src == one.src).unwrap_or_else(|| {
                n.insert(0, one);
                0
            });
            self.viewer = Some(Viewer::new(n, i));
        } else if !items.is_empty() {
            self.viewer = Some(Viewer::new(items, 0));
        }
    }
    fn item(&self, p: &Path, kind: Kind) -> Item {
        Item { id: self.media.iter().find(|m| m.path == p).map(|m| m.id), src: p.to_string_lossy().into_owned(), kind }
    }

    // --------------------------------------------------------------- filtrage

    fn matches(&self, m: &Media, words: &[String]) -> bool {
        if words.is_empty() {
            return true;
        }
        let d = media::dt(m.taken);
        let albums: Vec<_> = self.albums.iter().filter(|a| a.items.contains(&m.id)).map(|a| a.name.as_str()).collect();
        let t = media::fold(&format!(
            "{} {} {} {} {} {} {} {} {}",
            m.path.to_string_lossy(), m.camera, m.place, m.note, d.day(), media::month(d.month()), d.year(),
            if m.kind == Kind::Video { "video" } else { "photo" }, albums.join(" ")
        ));
        words.iter().all(|w| t.contains(w.as_str()))
    }
    fn select_ids(&self) -> Vec<i64> {
        let words: Vec<String> = media::fold(&self.search).split_whitespace().map(String::from).collect();
        let today = media::dt(media::now());
        let album: Option<HashSet<i64>> = match &self.view {
            View::Album(a) => Some(self.albums.iter().find(|x| x.id == *a).map(|x| x.items.iter().copied().collect()).unwrap_or_default()),
            _ => None,
        };
        let mut v: Vec<&Media> = self
            .media
            .iter()
            .filter(|m| {
                if (self.view == View::Trash) != m.trashed.is_some() {
                    return false;
                }
                let live = !m.archived;
                let keep = match &self.view {
                    View::Trash | View::Favorites if m.trashed.is_some() || m.fav => true,
                    View::Favorites => false,
                    View::Videos => live && m.kind == Kind::Video,
                    View::Memories => {
                        let d = media::dt(m.taken);
                        live && d.year() < today.year() && d.ordinal0().abs_diff(today.ordinal0()).min(365 - d.ordinal0().abs_diff(today.ordinal0()).min(365)) <= 3
                    }
                    View::Album(_) => album.as_ref().unwrap().contains(&m.id),
                    View::Folder(p) => m.path.starts_with(p),
                    View::Place(p) => live && m.place == *p,
                    View::Camera(p) => live && m.camera == *p,
                    View::Screenshots => live && m.is_screenshot(),
                    View::Archive => m.archived,
                    _ => live || !words.is_empty(),
                };
                keep && self.set.filter.is_none_or(|v| v == (m.kind == Kind::Video)) && self.matches(m, &words)
            })
            .collect();
        match self.set.sort {
            Sort::Newest => {}
            Sort::Oldest => v.reverse(),
            Sort::Name => v.sort_by_cached_key(|m| m.name().to_lowercase()),
            Sort::Size => v.sort_by_key(|m| -m.size),
        }
        v.into_iter().map(|m| m.id).collect()
    }

    fn relayout(&mut self, width: f32) {
        let mode = self.set.square as u32 | (self.set.sort as u32) << 1 | (self.set.filter.map(|f| f as u32 + 1).unwrap_or(0)) << 4;
        let key = (self.rev, self.view.clone(), self.search.clone(), width as u32, self.set.row_height as u32 * 256 + mode);
        if self.layout.key.as_ref() == Some(&key) {
            return;
        }
        let ids = self.select_ids();
        let dated = matches!(self.set.sort, Sort::Newest | Sort::Oldest);
        let (mut rows, mut years, mut y) = (vec![], vec![], 0.0f32);
        let (gap, target) = (4.0f32, self.set.row_height);
        let mut i = 0;
        while i < ids.len() {
            let day = |id: i64| if dated { media::dt(self.get(id).unwrap().taken).date() } else { Default::default() };
            let d = day(ids[i]);
            let end = |s: usize| (s..ids.len()).find(|k| day(ids[*k]) != day(ids[s])).unwrap_or(ids.len());
            let mut j = end(i);
            let mut merged = false;
            // Les journées peu fournies d'un même mois partagent leurs rangées.
            while dated && j - i < 6 || merged {
                if j >= ids.len() { break }
                let (n, k) = (day(ids[j]), end(j));
                if (n.year(), n.month()) != (d.year(), d.month()) || k - j >= 6 { break }
                (j, merged) = (k, true);
            }
            if dated {
                if years.last().is_none_or(|l: &(i32, f32)| l.0 != d.year()) {
                    years.push((d.year(), y));
                }
                rows.push(Row { y, h: 46.0, kind: RowKind::Header(if merged { format!("{} {}", media::month(d.month()), d.year()) } else { media::long_date(self.get(ids[i]).unwrap().taken) }) });
                y += 46.0;
            }
            let mut group = ids[i..j].iter().map(|id| (*id, if self.set.square { 1.0 } else { self.get(*id).unwrap().aspect() })).peekable();
            while group.peek().is_some() {
                let (mut line, mut sum) = (vec![], 0.0);
                while let Some((id, a)) = group.next_if(|_| sum * target + gap * line.len() as f32 <= width - target * 0.35 || line.is_empty()) {
                    line.push((id, a));
                    sum += a;
                }
                let free = width - gap * (line.len() - 1) as f32;
                // La dernière rangée d'un jour garde la hauteur nominale au lieu de s'étirer.
                let h = (free / sum).min(if group.peek().is_none() { target } else { target * 1.5 });
                let mut x = 0.0;
                let cells = line.into_iter().map(|(id, a)| {
                    let cell = Cell { id, x, w: a * h };
                    x += a * h + gap;
                    cell
                }).collect();
                rows.push(Row { y, h, kind: RowKind::Cells(cells) });
                y += h + gap;
            }
            y += if dated { 14.0 } else { 0.0 };
            i = j;
        }
        self.layout = Layout { key: Some(key), ids: Arc::new(ids), rows, years, height: y + 80.0 };
    }

    // ---------------------------------------------------------------- grille

    fn grid(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let ruler = 54.0;
        let width = (ui.available_width() - ruler).max(120.0);
        self.relayout(width);
        if self.layout.ids.is_empty() {
            return self.empty(ui, acts);
        }
        let area = ui.available_rect_before_wrap();
        let mut sc = egui::ScrollArea::vertical()
            .id_salt((&self.view, "grille"))
            .auto_shrink(false)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
        if let Some(y) = self.scroll_to.take() {
            sc = sc.vertical_scroll_offset(y);
        }
        let ids = self.layout.ids.clone();
        let picking = !self.sel.is_empty();
        let (rows, thumbs, sel) = (&self.layout.rows, &mut self.thumbs, &self.sel);
        let (media, index, albums, view, square) = (&self.media, &self.index, &self.albums, &self.view, self.set.square);
        let height = self.layout.height;
        let out = sc.show_viewport(ui, |ui, vp| {
            ui.set_height(height);
            let o = ui.min_rect().min;
            let first = rows.partition_point(|r| r.y + r.h < vp.top());
            for row in rows[first..].iter().take_while(|r| r.y < vp.bottom()) {
                match &row.kind {
                    RowKind::Header(t) => {
                        ui.painter().text(o + vec2(2.0, row.y + 34.0), Align2::LEFT_BOTTOM, t, theme::serif(21.0), c().text);
                    }
                    RowKind::Cells(cells) => {
                        for cell in cells {
                            let r = Rect::from_min_size(o + vec2(cell.x, row.y), vec2(cell.w, row.h));
                            let Some(m) = index.get(&cell.id).map(|i| &media[*i]) else { continue };
                            let on = sel.contains(&m.id);
                            let resp = ui.interact(r, ui.scope_id().with(m.id), Sense::click());
                            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, on, m.name()));
                            let p = ui.painter();
                            p.rect_filled(r, 2, c().raised);
                            let q = if on { r.shrink(9.0) } else { r };
                            if let Some(t) = thumbs.get(m) {
                                p.image(t, q, cover_uv(m.aspect(), if square { 1.0 } else { q.aspect_ratio() }), Color32::WHITE);
                            } else if thumbs.failed.contains(&m.id) {
                                p.text(q.center(), Align2::CENTER_CENTER, ic::IMAGE_BROKEN, theme::sans(26.0), c().muted);
                            }
                            if on {
                                p.rect_stroke(r, 2, Stroke::new(3.0, c().rust), StrokeKind::Inside);
                            }
                            let tag = |x, a: Align2, t: String| {
                                let g = p.layout_no_wrap(t, theme::sans(12.5), Color32::WHITE);
                                let b = a.anchor_size(x, g.size() + vec2(10.0, 5.0));
                                p.rect_filled(b, 4, Color32::from_black_alpha(150));
                                p.galley(b.min + vec2(5.0, 2.5), g, Color32::WHITE);
                            };
                            if m.kind == Kind::Video {
                                let t = if m.duration > 0.0 { format!("{}  {}", ic::PLAY, clock(m.duration)) } else { ic::PLAY.into() };
                                tag(q.right_top() + vec2(-6.0, 6.0), Align2::RIGHT_TOP, t);
                            }
                            if m.fav {
                                tag(q.left_bottom() + vec2(6.0, -6.0), Align2::LEFT_BOTTOM, ic::HEART.into());
                            }
                            let box_r = Rect::from_min_size(r.min + vec2(5.0, 5.0), vec2(28.0, 28.0));
                            let mut check = false;
                            if resp.hovered() || on || picking {
                                let h = ui.rect_contains_pointer(box_r);
                                check = h;
                                p.circle(box_r.center(), 10.0, if on { c().rust } else { Color32::from_black_alpha(if h { 170 } else { 90 }) }, Stroke::new(1.5, Color32::WHITE));
                                if on {
                                    p.text(box_r.center(), Align2::CENTER_CENTER, ic::CHECK, theme::sans(13.0), c().on_rust);
                                }
                            }
                            if resp.clicked() {
                                let md = ui.input(|i| i.modifiers);
                                acts.push(if md.shift && picking {
                                    Act::Range(ids.to_vec(), m.id)
                                } else if check || picking || md.command {
                                    Act::Toggle(m.id)
                                } else {
                                    Act::Open(ids.to_vec(), ids.iter().position(|i| *i == m.id).unwrap_or(0))
                                });
                            }
                            resp.context_menu(|ui| {
                                let t: Vec<i64> = if on { sel.iter().copied().collect() } else { vec![m.id] };
                                item_menu(ui, m, t, albums, view, acts);
                            });
                        }
                    }
                }
            }
        });
        // Réglette des années, à droite : un clic ou un glissé saute dans le temps.
        let rr = Rect::from_min_max(pos2(area.right() - ruler + 8.0, area.top() + 10.0), area.max - vec2(0.0, 30.0));
        let total = (self.layout.height - area.height()).max(1.0);
        let resp = ui.interact(rr, ui.scope_id().with("annees"), Sense::click_and_drag());
        if let Some(p) = resp.interact_pointer_pos().filter(|_| resp.is_pointer_button_down_on() || resp.dragged()) {
            self.scroll_to = Some(((p.y - rr.top()) / rr.height()).clamp(0.0, 1.0) * total);
            ui.ctx().request_repaint();
        }
        let p = ui.painter();
        p.vline(rr.left() + 6.0, rr.y_range(), Stroke::new(1.0, c().line));
        let mut last = f32::MIN;
        for (y, at) in &self.layout.years {
            let py = rr.top() + (at / total).min(1.0) * rr.height();
            if py - last > 18.0 {
                p.hline(rr.left() + 3.0..=rr.left() + 9.0, py, Stroke::new(1.0, c().muted));
                p.text(pos2(rr.left() + 13.0, py), Align2::LEFT_CENTER, y, theme::sans(12.0), c().muted);
                last = py;
            }
        }
        let py = rr.top() + (out.state.clamped_offset().y / total).clamp(0.0, 1.0) * rr.height();
        p.circle_filled(pos2(rr.left() + 6.0, py), 5.0, c().rust);
    }

    fn empty(&self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let scanning = self.scan.running.load(Relaxed);
        let (t, s) = if !self.search.is_empty() {
            ("Aucun résultat", "Essayez un lieu, une année, un mois, un appareil ou un nom de fichier.")
        } else {
            match self.view {
                _ if scanning => ("Développement en cours…", "Vos photos apparaissent au fil de l'indexation."),
                View::Trash => ("La corbeille est vide", "Les éléments supprimés attendent ici, sans limite de durée."),
                View::Favorites => ("Pas encore de favoris", "Le cœur, sur une photo ouverte, l'ajoute ici."),
                View::Memories => ("Rien pour cette semaine", "Les photos prises autour de cette date les années passées s'afficheront ici."),
                View::Album(_) => ("Album vide", "Sélectionnez des photos dans la galerie, puis « Ajouter à un album »."),
                View::Archive => ("Aucune archive", "Archiver retire une photo de la galerie sans la supprimer."),
                _ => ("Aucune photo ici", "Ajoutez un dossier, ou déposez des fichiers dans la fenêtre."),
            }
        };
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.3);
            ui.label(RichText::new(t).font(theme::serif(30.0)));
            ui.label(theme::muted(s));
            if self.view == View::Gallery && self.search.is_empty() && !scanning {
                ui.add_space(10.0);
                if theme::primary(ui, "Ajouter un dossier").clicked() {
                    acts.push(Act::AddFolder);
                }
            }
        });
    }

    // ------------------------------------------------------------ navigation

    fn sidebar(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        ui.add_space(6.0);
        ui.label(RichText::new("Rustalgia").font(theme::serif(32.0)).color(c().rust));
        ui.add_space(8.0);
        let bottom = 92.0;
        egui::ScrollArea::vertical().max_height(ui.available_height() - bottom).auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            let mut nav = |ui: &mut Ui, g: &str, t: &str, v: View, n: Option<usize>| {
                let on = self.view == v;
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, t));
                if on || resp.hovered() || resp.has_focus() {
                    ui.painter().rect_filled(r, 6, if on { c().raised } else { c().hover });
                }
                if on {
                    ui.painter().rect_filled(Rect::from_min_size(r.min + vec2(0.0, 8.0), vec2(3.0, 18.0)), 2, c().rust);
                }
                ui.painter().text(r.left_center() + vec2(22.0, 0.0), Align2::CENTER_CENTER, g, theme::sans(18.0), if on { c().rust } else { c().muted });
                let g = ui.painter().layout(t.into(), theme::sans(14.0), c().text, f32::INFINITY);
                let clip = Rect::from_min_max(r.min, r.max - vec2(if n.is_some() { 44.0 } else { 6.0 }, 0.0));
                ui.painter().with_clip_rect(clip).galley(pos2(r.left() + 40.0, r.center().y - g.size().y / 2.0), g, c().text);
                if let Some(n) = n {
                    ui.painter().text(r.right_center() - vec2(8.0, 0.0), Align2::RIGHT_CENTER, n, theme::sans(12.0), c().muted);
                }
                if resp.clicked() {
                    acts.push(Act::Go(v));
                }
                resp
            };
            nav(ui, ic::IMAGES, "Galerie", View::Gallery, None);
            nav(ui, ic::HEART, "Favoris", View::Favorites, None);
            nav(ui, ic::FILM_STRIP, "Vidéos", View::Videos, None);
            nav(ui, ic::CLOCK_COUNTER_CLOCKWISE, "Souvenirs", View::Memories, None);
            nav(ui, ic::COMPASS, "Explorer", View::Explore, None);
            nav(ui, ic::BOOKS, "Albums", View::Albums, Some(self.albums.len()));
            ui.add_space(12.0);
            ui.label(theme::muted("   Dossiers").size(12.5));
            for f in self.set.folders.clone() {
                let name = f.file_name().unwrap_or(f.as_os_str()).to_string_lossy().into_owned();
                let r = nav(ui, ic::FOLDER, &name, View::Folder(f.clone()), None).on_hover_text(f.to_string_lossy());
                r.context_menu(|ui| {
                    if ui.button("Ouvrir dans l'Explorateur").clicked() { acts_later(ui, Act::Reveal(f.clone())) }
                    if ui.button("Retirer de Rustalgia").on_hover_text("Les fichiers restent sur le disque").clicked() { acts_later(ui, Act::RemoveFolder(f.clone())) }
                });
                // Sous-dossiers directs du dossier affiché.
                if matches!(&self.view, View::Folder(p) if p.starts_with(&f)) {
                    let mut subs: BTreeMap<PathBuf, usize> = BTreeMap::new();
                    for m in self.media.iter().filter(|m| m.trashed.is_none()) {
                        if let Ok(r) = m.path.strip_prefix(&f)
                            && r.components().count() > 1
                            && let Some(a) = r.components().next()
                        {
                            *subs.entry(f.join(a)).or_default() += 1;
                        }
                    }
                    for (p, n) in subs {
                        let t = format!("   {}", p.file_name().unwrap_or_default().to_string_lossy());
                        nav(ui, ic::CARET_RIGHT, &t, View::Folder(p), Some(n));
                    }
                }
            }
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
            let col = if resp.hovered() { c().rust } else { c().muted };
            ui.painter().text(r.left_center() + vec2(22.0, 0.0), Align2::CENTER_CENTER, ic::PLUS, theme::sans(16.0), col);
            ui.painter().text(r.left_center() + vec2(40.0, 0.0), Align2::LEFT_CENTER, "Ajouter un dossier", theme::sans(14.0), col);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Ajouter un dossier"));
            if resp.clicked() {
                acts_later(ui, Act::AddFolder);
            }
            ui.add_space(12.0);
            nav(ui, ic::ARCHIVE, "Archive", View::Archive, None);
            nav(ui, ic::COPY_SIMPLE, "Doublons", View::Duplicates, None);
            let n = self.media.iter().filter(|m| m.trashed.is_some()).count();
            nav(ui, ic::TRASH, "Corbeille", View::Trash, (n > 0).then_some(n));
            nav(ui, ic::GEAR_SIX, "Paramètres", View::Settings, None);
        });
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.add_space(4.0);
            let st = self.upd.lock().unwrap().clone();
            match st {
                update::State::Ready(v, p) => {
                    if theme::primary(ui, &format!("Installer la version {v}")).on_hover_text("Rustalgia redémarre tout seul").clicked() {
                        self.install(ui.ctx(), &p);
                    }
                }
                update::State::Downloading(v, f) => {
                    ui.add(egui::ProgressBar::new(f).desired_height(5.0).fill(c().patina));
                    ui.label(theme::muted(format!("Téléchargement de la version {v}")).size(12.0));
                }
                _ => {}
            }
            if self.scan.running.load(Relaxed) {
                let (d, t) = (self.scan.done.load(Relaxed), self.scan.total.load(Relaxed));
                ui.add(egui::ProgressBar::new(d as f32 / t.max(1) as f32).desired_height(5.0).fill(c().rust));
                ui.label(theme::muted(if t == 0 { "Lecture des dossiers…".into() } else { format!("Indexation {d} / {t}") }).size(12.0));
                ui.ctx().request_repaint_after_secs(0.3);
            }
        });
    }
    fn install(&mut self, ctx: &egui::Context, p: &Path) {
        match update::install(p, true) {
            Ok(()) => {
                // Évite une seconde installation silencieuse à la fermeture.
                *self.upd.lock().unwrap() = update::State::Idle;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Err(e) => self.say(ctx, format!("Installation impossible : {e}")),
        }
    }

    fn header(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let title = match &self.view {
            View::Gallery => "Galerie".into(),
            View::Videos => "Vidéos".into(),
            View::Favorites => "Favoris".into(),
            View::Memories => "Souvenirs de la semaine".into(),
            View::Explore => "Explorer".into(),
            View::Albums => "Albums".into(),
            View::Album(a) => self.albums.iter().find(|x| x.id == *a).map(|x| x.name.clone()).unwrap_or_default(),
            View::Folder(p) => p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().into_owned(),
            View::Place(p) | View::Camera(p) => p.clone(),
            View::Screenshots => "Captures d'écran".into(),
            View::Archive => "Archive".into(),
            View::Trash => "Corbeille".into(),
            View::Duplicates => "Doublons".into(),
            View::Settings => "Paramètres".into(),
        };
        let gridish = !matches!(self.view, View::Explore | View::Albums | View::Duplicates | View::Settings);
        ui.horizontal(|ui| {
            ui.set_height(46.0);
            if matches!(self.view, View::Album(_) | View::Place(_) | View::Camera(_) | View::Screenshots)
                && icon(ui, ic::ARROW_LEFT, "Retour", false).clicked()
            {
                acts.push(Act::Go(if matches!(self.view, View::Album(_)) { View::Albums } else { View::Explore }));
            }
            let w = (ui.available_width() - if gridish { 480.0 } else { 280.0 }).max(80.0);
            ui.scope(|ui| {
                ui.set_max_width(w);
                ui.add(egui::Label::new(RichText::new(&title).font(theme::serif(34.0))).truncate());
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon(ui, ic::DOWNLOAD_SIMPLE, "Importer depuis un appareil ou un dossier", false).clicked() { acts.push(Act::Import) }
                if icon(ui, ic::FOLDER_OPEN, "Ouvrir un fichier (Ctrl+O)", false).clicked() { acts.push(Act::OpenFile) }
                if gridish {
                    ui.menu_button(RichText::new(ic::FUNNEL_SIMPLE).size(18.0), |ui| {
                        ui.label(theme::muted("Trier par"));
                        for (s, n) in [(Sort::Newest, "Plus récentes"), (Sort::Oldest, "Plus anciennes"), (Sort::Name, "Nom"), (Sort::Size, "Taille du fichier")] {
                            if ui.radio(self.set.sort == s, n).clicked() { self.set.sort = s }
                        }
                        ui.separator();
                        ui.label(theme::muted("Afficher"));
                        for (f, n) in [(None, "Tout"), (Some(false), "Photos seulement"), (Some(true), "Vidéos seulement")] {
                            if ui.radio(self.set.filter == f, n).clicked() { self.set.filter = f }
                        }
                        ui.separator();
                        ui.label(theme::muted("Disposition"));
                        if ui.radio(!self.set.square, "Rangées justifiées").clicked() { self.set.square = false }
                        if ui.radio(self.set.square, "Carrés").clicked() { self.set.square = true }
                        ui.label(theme::muted("Taille des vignettes"));
                        ui.add(egui::Slider::new(&mut self.set.row_height, 90.0..=380.0).show_value(false));
                    }).response.on_hover_text("Tri, filtre et affichage");
                    if icon(ui, ic::PRESENTATION, "Diaporama", false).clicked() && !self.layout.ids.is_empty() {
                        let ids: Vec<i64> = self.layout.ids.iter().copied().filter(|i| self.get(*i).is_some_and(|m| m.kind == Kind::Photo)).collect();
                        if !ids.is_empty() {
                            acts.push(Act::Open(ids, 0));
                            ui.data_mut(|d| { d.insert_temp(egui::Id::unique("diaporama"), true); });
                        }
                    }
                }
                match &self.view {
                    View::Album(a) => {
                        ui.menu_button(RichText::new(ic::DOTS_THREE).size(18.0), |ui| {
                            if ui.button("Renommer l'album").clicked() { acts.push(Act::Modal(Modal::Rename(*a, title.clone()))) }
                            if ui.button("Supprimer l'album").clicked() { acts.push(Act::Modal(Modal::DeleteAlbum(*a))) }
                        });
                    }
                    View::Trash if !self.layout.ids.is_empty() => {
                        if ui.button("Vider la corbeille").clicked() { acts.push(Act::Modal(Modal::Purge(self.layout.ids.to_vec()))) }
                    }
                    _ => {}
                }
                let r = ui.add(egui::TextEdit::singleline(&mut self.search)
                    .hint_text(format!("{}  Lieu, date, appareil, nom…", ic::MAGNIFYING_GLASS))
                    .desired_width(ui.available_width().min(270.0)).margin(egui::Margin::symmetric(12, 8)));
                if ui.input(|i| i.modifiers.command && i.key_pressed(Key::F)) { r.request_focus() }
                if r.changed() && !gridish { acts.push(Act::Go(View::Gallery)) }
            });
        });
    }

    fn selection_bar(&self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let ids: Vec<i64> = self.layout.ids.iter().copied().filter(|i| self.sel.contains(i)).collect();
        let ids = if ids.is_empty() { self.sel.iter().copied().collect() } else { ids };
        let all = |f: fn(&Media) -> bool| ids.iter().filter_map(|i| self.get(*i)).all(f);
        ui.horizontal(|ui| {
            ui.set_height(46.0);
            if icon(ui, ic::X, "Annuler la sélection (Échap)", false).clicked() { ui.data_mut(|d| { d.insert_temp(egui::Id::unique("vider"), true); }); }
            let size: i64 = ids.iter().filter_map(|i| self.get(*i)).map(|m| m.size).sum();
            ui.label(RichText::new(format!("{} sélectionnée{}", ids.len(), if ids.len() > 1 { "s" } else { "" })).font(theme::serif(24.0)));
            ui.label(theme::muted(bytes(size)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.view == View::Trash {
                    if ui.button("Supprimer définitivement de Rustalgia…").clicked() { acts.push(Act::Modal(Modal::Purge(ids.clone()))) }
                    if theme::primary(ui, "Restaurer").clicked() { acts.push(Act::Restore(ids.clone())) }
                    return;
                }
                if icon(ui, ic::TRASH, "Mettre à la corbeille (Suppr)", false).clicked() { acts.push(Act::Trash(ids.clone())) }
                let ar = all(|m| m.archived);
                if icon(ui, if ar { ic::TRAY_ARROW_UP } else { ic::ARCHIVE }, if ar { "Désarchiver" } else { "Archiver" }, ar).clicked() { acts.push(Act::Archive(ids.clone(), !ar)) }
                if icon(ui, ic::EXPORT, "Copier vers un dossier…", false).clicked() { acts.push(Act::Export(ids.clone())) }
                if (2..=16).contains(&ids.len()) && all(|m| m.kind == Kind::Photo) && icon(ui, ic::SQUARES_FOUR, "Créer un collage", false).clicked() { acts.push(Act::Collage(ids.clone())) }
                if let View::Album(a) = self.view && icon(ui, ic::FOLDER_SIMPLE_MINUS, "Retirer de l'album", false).clicked() { acts.push(Act::RemoveFrom(a, ids.clone())) }
                if icon(ui, ic::FOLDER_SIMPLE_PLUS, "Ajouter à un album", false).clicked() { acts.push(Act::Modal(Modal::AddTo(ids.clone()))) }
                let fv = all(|m| m.fav);
                if icon(ui, ic::HEART, if fv { "Retirer des favoris" } else { "Ajouter aux favoris" }, fv).clicked() { acts.push(Act::Fav(ids.clone(), !fv)) }
            });
        });
    }

    /// Carte illustrée (album, lieu, appareil).
    fn cards(&mut self, ui: &mut Ui, list: Vec<(String, String, Option<i64>, View)>, acts: &mut Vec<Act>) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(16.0, 18.0);
            for (t, s, cover, v) in list {
                let (r, resp) = ui.allocate_exact_size(vec2(190.0, 200.0), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &t));
                if !ui.is_rect_visible(r) { continue }
                let q = Rect::from_min_size(r.min, vec2(190.0, 142.0));
                let m = cover.and_then(|i| self.index.get(&i)).map(|i| &self.media[*i]);
                let p = ui.painter();
                p.rect_filled(q, 3, c().raised);
                match m.map(|m| (m, self.thumbs.get(m))) {
                    Some((m, Some(x))) => { p.image(x, q, cover_uv(m.aspect(), q.aspect_ratio()), Color32::WHITE); }
                    None => { p.text(q.center(), Align2::CENTER_CENTER, ic::IMAGES, theme::sans(30.0), c().muted); }
                    _ => {}
                }
                if resp.hovered() || resp.has_focus() { p.rect_stroke(q, 3, Stroke::new(2.0, c().rust), StrokeKind::Outside); }
                let p = p.with_clip_rect(r);
                p.text(pos2(r.left(), q.bottom() + 8.0), Align2::LEFT_TOP, &t, theme::serif(19.0), c().text);
                p.text(pos2(r.left(), q.bottom() + 33.0), Align2::LEFT_TOP, &s, theme::sans(12.5), c().muted);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { acts.push(Act::Go(v)) }
            }
        });
    }
    fn count(n: usize) -> String {
        format!("{n} élément{}", if n > 1 { "s" } else { "" })
    }
    fn albums_ui(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        if theme::primary(ui, "Créer un album").clicked() { acts.push(Act::Modal(Modal::NewAlbum(vec![], String::new()))) }
        ui.add_space(10.0);
        let l = self.albums.iter().map(|a| (a.name.clone(), Self::count(a.items.len()), a.items.first().copied(), View::Album(a.id))).collect();
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.cards(ui, l, acts));
    }
    fn explore_ui(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let group = |f: fn(&Media) -> &str| {
            let mut g: HashMap<&str, (usize, i64)> = HashMap::new();
            for m in self.media.iter().filter(|m| m.trashed.is_none() && !m.archived && !f(m).is_empty()) {
                g.entry(f(m)).or_insert((0, m.id)).0 += 1;
            }
            let mut v: Vec<_> = g.into_iter().map(|(k, (n, i))| (k.to_string(), n, i)).collect();
            v.sort_by_key(|x| (std::cmp::Reverse(x.1), x.0.clone()));
            v
        };
        let places: Vec<_> = group(|m| &m.place).into_iter().map(|(k, n, i)| (k.clone(), Self::count(n), Some(i), View::Place(k))).collect();
        let cams: Vec<_> = group(|m| &m.camera).into_iter().map(|(k, n, i)| (k.clone(), Self::count(n), Some(i), View::Camera(k))).collect();
        let shots: Vec<_> = self.media.iter().filter(|m| m.trashed.is_none() && !m.archived && m.is_screenshot()).map(|m| m.id).collect();
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let none = places.is_empty() && cams.is_empty() && shots.is_empty();
            for (t, l) in [("Lieux", places), ("Appareils", cams)] {
                if l.is_empty() { continue }
                ui.label(RichText::new(t).font(theme::serif(24.0)));
                self.cards(ui, l, acts);
                ui.add_space(20.0);
            }
            if !shots.is_empty() {
                ui.label(RichText::new("Types").font(theme::serif(24.0)));
                self.cards(ui, vec![("Captures d'écran".into(), Self::count(shots.len()), Some(shots[0]), View::Screenshots)], acts);
            }
            if none {
                ui.label(theme::muted("Les lieux et appareils apparaîtront ici dès que des photos contenant ces informations seront indexées."));
            }
        });
    }
    fn duplicates_ui(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        ui.label(theme::muted("Fichiers strictement identiques, comparés par leur contenu. Rien n'est supprimé sans votre accord."));
        ui.horizontal(|ui| {
            if self.dup_running {
                ui.add(egui::Spinner::new().color(c().rust));
                ui.label("Comparaison des fichiers…");
            } else if theme::primary(ui, "Chercher les doublons").clicked() {
                acts.push(Act::FindDuplicates);
            }
        });
        let Some(d) = self.dups.clone() else { return };
        let groups: Vec<Vec<i64>> = d.into_iter()
            .map(|g| g.into_iter().filter(|i| self.get(*i).is_some_and(|m| m.trashed.is_none())).collect::<Vec<_>>())
            .filter(|g| g.len() > 1).collect();
        if groups.is_empty() {
            ui.label("Aucun doublon.");
            return;
        }
        // On garde le premier de chaque groupe (le plus ancien identifiant).
        let extra: Vec<i64> = groups.iter().flat_map(|g| { let k = *g.iter().min().unwrap(); g.iter().copied().filter(move |i| *i != k) }).collect();
        let size: i64 = extra.iter().filter_map(|i| self.get(*i)).map(|m| m.size).sum();
        if ui.button(format!("Mettre {} copie{} à la corbeille ({})", extra.len(), if extra.len() > 1 { "s" } else { "" }, bytes(size))).clicked() { acts.push(Act::Trash(extra)) }
        egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, 118.0, groups.len(), |ui, range| {
            for g in &groups[range] {
                ui.horizontal(|ui| {
                    ui.set_height(110.0);
                    for id in g.iter().take(6) {
                        let Some(m) = self.index.get(id).map(|i| &self.media[*i]) else { continue };
                        let (r, resp) = ui.allocate_exact_size(vec2(150.0, 110.0), Sense::click());
                        ui.painter().rect_filled(r, 3, c().raised);
                        if let Some(t) = self.thumbs.get(m) { ui.painter().image(t, r, cover_uv(m.aspect(), r.aspect_ratio()), Color32::WHITE); }
                        if resp.on_hover_text(m.path.to_string_lossy()).clicked() { acts.push(Act::Open(g.clone(), g.iter().position(|i| i == id).unwrap_or(0))) }
                    }
                });
            }
        });
    }

    fn settings_ui(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.set_max_width(660.0);
            ui.spacing_mut().item_spacing.y = 10.0;
            let h = |ui: &mut Ui, t: &str| {
                ui.add_space(14.0);
                ui.label(RichText::new(t).font(theme::serif(24.0)));
            };
            h(ui, "Application par défaut");
            // Relu régulièrement : le choix se fait dans la fenêtre des paramètres Windows.
            if self.defaults.as_ref().is_none_or(|d| d.0.elapsed().as_secs() >= 2) {
                self.defaults = Some((std::time::Instant::now(), crate::defaults::status()));
            }
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(2));
            let st = &self.defaults.as_ref().unwrap().1;
            if ui.button("Ouvrir photos et vidéos avec Rustalgia").clicked() { acts.push(Act::Defaults) }
            ui.label(theme::muted("Windows affiche alors la page de Rustalgia : cliquez sur un format, puis choisissez Rustalgia."));
            for (name, all, left) in [("Photos", media::PHOTO_EXT.len(), &st.photos), ("Vidéos", media::VIDEO_EXT.len(), &st.videos)] {
                if left.is_empty() {
                    ui.label(format!("{name} : tous les formats s'ouvrent avec Rustalgia"));
                } else {
                    ui.label(format!("{name} : {} sur {all} formats", all - left.len())).on_hover_text(format!("Restent : {}", left.join(", ")));
                }
            }
            h(ui, "Qualité des photos");
            if theme::switch(ui, &mut self.set.ai_enabled, "Amélioration par IA",
                "Restaure et agrandit les photos ouvertes jusqu'à 4×. Tout se passe sur ce PC, sur la carte graphique si elle le permet.")
                && !self.set.ai_enabled
            {
                self.ai = None;
            }
            ui.add_enabled_ui(self.set.ai_enabled, |ui| {
                ui.horizontal(|ui| {
                    ui.label(theme::muted("Modèle"));
                    ui.radio_value(&mut self.set.ai_deep, true, "Poussé").on_hover_text("Recrée la matière : peau, cheveux, tissu, pierre. Carte graphique conseillée.");
                    ui.radio_value(&mut self.set.ai_deep, false, "Rapide").on_hover_text("Nettoie et affine les contours, plusieurs fois plus vite.");
                });
                ui.horizontal(|ui| {
                    ui.label(theme::muted("Intensité"));
                    ui.add(egui::Slider::new(&mut self.set.ai_strength, 0.2..=1.0).custom_formatter(|v, _| format!("{:.0} %", v * 100.0)));
                });
            });
            h(ui, "Vidéo");
            theme::switch(ui, &mut self.set.video_ai, "Amélioration par IA des vidéos", "Affine les contours et efface les défauts de compression pendant la lecture, jusqu'au 1440p. Se coupe seule si la lecture ralentit.");
            theme::switch(ui, &mut self.set.hq_video, "Rendu haute qualité", "Mise à l'échelle Lanczos et réduction des aplats. À couper sur un PC modeste.");
            theme::switch(ui, &mut self.set.hwdec, "Décodage par la carte graphique", "Plus fluide en 4K et moins gourmand.");
            theme::switch(ui, &mut self.set.resume, "Reprendre où je m'étais arrêté", "Pour les vidéos de plus d'une minute.");
            ui.horizontal(|ui| {
                ui.label(theme::muted("Langues audio préférées"));
                ui.add(egui::TextEdit::singleline(&mut self.set.audio_lang).hint_text("fr,en").desired_width(110.0));
                ui.label(theme::muted("Sous-titres"));
                ui.add(egui::TextEdit::singleline(&mut self.set.sub_lang).hint_text("fr,en").desired_width(110.0));
            });
            h(ui, "Affichage");
            if theme::switch(ui, &mut self.set.dark, "Thème sombre", "") { theme::apply(ui.ctx(), self.set.dark) }
            ui.horizontal(|ui| {
                ui.label(theme::muted("Durée d'une photo en diaporama"));
                ui.add(egui::Slider::new(&mut self.set.slideshow_secs, 1.0..=20.0).fixed_decimals(0).suffix(" s"));
            });
            h(ui, "Dossiers");
            for f in &self.set.folders {
                ui.horizontal(|ui| {
                    if icon(ui, ic::X, "Retirer", false).clicked() { acts.push(Act::RemoveFolder(f.clone())) }
                    ui.label(f.to_string_lossy());
                });
            }
            ui.horizontal(|ui| {
                if ui.button("Ajouter un dossier").clicked() { acts.push(Act::AddFolder) }
                if ui.button("Relire les dossiers").clicked() { acts.push(Act::Rescan) }
            });
            let (n, s) = self.media.iter().fold((0, 0), |a, m| (a.0 + 1, a.1 + m.size));
            ui.label(theme::muted(format!("{}, {} au total", Self::count(n), bytes(s))));
            h(ui, "Mises à jour");
            theme::switch(ui, &mut self.set.auto_update, "Mises à jour automatiques", "Vérifie GitHub au démarrage, télécharge en arrière-plan et installe à la fermeture.");
            let st = self.upd.lock().unwrap().clone();
            ui.horizontal(|ui| {
                match &st {
                    update::State::Ready(v, p) => {
                        if theme::primary(ui, &format!("Installer la version {v}")).clicked() { self.install(ui.ctx(), p) }
                    }
                    _ => if ui.button("Vérifier maintenant").clicked() { update::check(self.upd.clone(), ui.ctx().clone()) },
                }
                ui.label(theme::muted(match st {
                    update::State::Idle | update::State::Ready(..) => String::new(),
                    update::State::Checking => "Vérification…".into(),
                    update::State::UpToDate => "Rustalgia est à jour.".into(),
                    update::State::Downloading(v, f) => format!("Version {v} : {:.0} %", f * 100.0),
                    update::State::Failed(e) => format!("Échec : {e}"),
                }));
            });
            h(ui, "À propos");
            ui.label(format!("Rustalgia {}", update::VERSION));
            ui.label(theme::muted("Vidéo : mpv et FFmpeg (LGPL). IA : Real-ESRGAN (BSD) et ONNX Runtime (MIT). Icônes : Phosphor (MIT). Lieux : GeoNames (CC BY)."));
            ui.hyperlink_to("Page du projet", "https://github.com/mathisadv-cpu/rustalgia");
            ui.add_space(30.0);
        });
    }

    fn welcome(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        ui.vertical_centered(|ui| {
            ui.set_max_width(520.0);
            ui.add_space(ui.available_height() * 0.2);
            ui.label(RichText::new("Rustalgia").font(theme::serif(68.0)).color(c().rust));
            ui.label(RichText::new("Vos photos et vos vidéos, au même endroit.").size(17.0));
            ui.add_space(24.0);
            if self.set.folders.is_empty() { self.set.folders = vec![users("Pictures"), users("Videos")] }
            ui.label(theme::muted("Dossiers à afficher"));
            let mut del = None;
            for (i, f) in self.set.folders.iter().enumerate() {
                ui.horizontal(|ui| {
                    if icon(ui, ic::X, "Retirer", false).clicked() { del = Some(i) }
                    ui.label(f.to_string_lossy());
                });
            }
            if let Some(i) = del && self.set.folders.len() > 1 { self.set.folders.remove(i); }
            if ui.button("Ajouter un dossier").clicked() && let Some(f) = rfd::FileDialog::new().pick_folder() && !self.set.folders.contains(&f) { self.set.folders.push(f) }
            ui.add_space(12.0);
            theme::switch(ui, &mut self.set.ai_enabled, "Améliorer les photos par IA", "Calcul local, modifiable dans les paramètres.");
            ui.add_space(18.0);
            if theme::primary(ui, "Ouvrir la galerie").clicked() {
                self.set.setup_done = true;
                media::scan(self.set.folders.clone(), self.scan.clone(), ctx.clone());
            }
            ui.label(theme::muted("Vos fichiers restent où ils sont. Rien n'est envoyé en ligne.").size(12.5));
        });
    }

    // --------------------------------------------------------------- actions

    fn run(&mut self, a: Act, ctx: &egui::Context) {
        let dberr = |r: rusqlite::Result<()>| r.map_err(|e| e.to_string());
        let mut err = Ok(());
        let mut reload = false;
        match a {
            Act::Go(v) => {
                if v != self.view { self.scroll_to = Some(0.0); self.sel.clear(); }
                self.view = v;
            }
            Act::Open(ids, i) => {
                let mut at = 0;
                let mut v = vec![];
                for (n, id) in ids.iter().enumerate() {
                    if let Some(m) = self.get(*id) {
                        if n == i { at = v.len() }
                        v.push(Item { id: Some(m.id), src: m.path.to_string_lossy().into_owned(), kind: m.kind });
                    }
                }
                if !v.is_empty() {
                    let mut w = Viewer::new(v, at);
                    w.slideshow = ctx.data_mut(|d| d.remove_temp::<bool>(egui::Id::unique("diaporama"))).unwrap_or(false);
                    self.viewer = Some(w);
                    self.thumbs.trim();
                }
            }
            Act::Toggle(id) => {
                if !self.sel.remove(&id) { self.sel.insert(id); }
                self.anchor = Some(id);
            }
            Act::Range(ids, id) => {
                let p = |x| ids.iter().position(|i| *i == x);
                if let (Some(a), Some(b)) = (self.anchor.and_then(p), p(id)) { self.sel.extend(&ids[a.min(b)..=a.max(b)]) } else { self.sel.insert(id); }
            }
            Act::Fav(i, v) => { err = dberr(self.db.set_fav(&i, v)); reload = true }
            Act::Archive(i, v) => {
                err = dberr(self.db.set_archived(&i, v));
                reload = true;
                self.sel.clear();
                self.say(ctx, if v { "Archivé" } else { "De retour dans la galerie" });
            }
            Act::Trash(i) => {
                err = dberr(self.db.set_trashed(&i, Some(media::now())));
                reload = true;
                self.sel.clear();
                self.say(ctx, format!("{} dans la corbeille", Self::count(i.len())));
            }
            Act::Restore(i) => {
                err = dberr(self.db.set_trashed(&i, None));
                reload = true;
                self.sel.clear();
                self.say(ctx, format!("{} : restauration terminée", Self::count(i.len())));
            }
            Act::Modal(m) => self.modal = Some(m),
            Act::AddTo(a, i) => {
                err = dberr(self.db.add_to_album(a, &i));
                reload = true;
                self.sel.clear();
                self.say(ctx, "Ajouté à l'album");
            }
            Act::RemoveFrom(a, i) => { err = dberr(self.db.remove_from_album(a, &i)); reload = true; self.sel.clear() }
            Act::Export(ids) => if let Some(d) = rfd::FileDialog::new().set_title("Copier vers…").pick_folder() {
                let v = ids.iter().filter_map(|i| self.get(*i)).map(|m| m.path.clone()).collect();
                self.copy(v, d, false, ctx);
            },
            Act::Import => if let Some(s) = rfd::FileDialog::new().set_title("Importer depuis (carte, appareil, dossier)").pick_folder()
                && let Some(d) = rfd::FileDialog::new().set_title("Copier dans").set_directory(self.set.folders.first().cloned().unwrap_or(users("Pictures"))).pick_folder()
            {
                if d.starts_with(&s) {
                    return self.say(ctx, "Choisissez une destination hors du dossier importé.");
                }
                if !self.set.folders.iter().any(|f| d.starts_with(f)) { self.set.folders.push(d.clone()) }
                let v = walkdir::WalkDir::new(s).into_iter().flatten().map(|e| e.into_path()).filter(|p| p.is_file() && media::kind_of(p).is_some()).collect();
                self.copy(v, d, true, ctx);
            },
            Act::Collage(ids) => {
                let v: Vec<_> = ids.iter().filter_map(|i| self.get(*i)).map(|m| m.path.clone()).collect();
                let (tx, ctx2) = (self.jobs.0.clone(), ctx.clone());
                self.sel.clear();
                self.say(ctx, "Création du collage…");
                std::thread::spawn(move || {
                    let r = (|| {
                        let i = v.iter().map(|p| media::decode(p).map(|i| media::fit(&i, 2000, 2000))).collect::<Result<Vec<_>, _>>()?;
                        let out = media::free_path(v[0].parent().unwrap_or(Path::new(".")), "Collage", "jpg");
                        media::save(&crate::edit::collage(&i, 30), &out).map(|_| out)
                    })();
                    let _ = tx.send(match r { Ok(p) => Job::Added(p, None), Err(e) => Job::Toast(format!("Collage impossible : {e}")) });
                    ctx2.request_repaint();
                });
            }
            Act::Reveal(p) => {
                use std::os::windows::process::CommandExt;
                // explorer.exe exige que les guillemets entourent seulement le chemin.
                let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", p.to_string_lossy())).spawn();
            }
            Act::Defaults => if !crate::defaults::open_settings() { err = Err("Les paramètres Windows ne se sont pas ouverts".into()) },
            Act::Print(p) => unsafe {
                use windows::{Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL}, core::{HSTRING, w}};
                let r = ShellExecuteW(None, w!("print"), &HSTRING::from(p.as_path()), None, None, SW_SHOWNORMAL);
                if r.0 as isize <= 32 { err = Err("Windows ne propose pas l'impression pour ce format".into()) }
            },
            Act::Wallpaper(p) => {
                // Windows n'accepte pas tous les formats : on lui fournit toujours un JPEG.
                let r = media::decode(&p).and_then(|i| {
                    let out = crate::db::data_dir().join("fond-ecran.jpg");
                    media::save(&media::fit(&i, 7680, 4320), &out)?;
                    use windows::Win32::UI::WindowsAndMessaging::*;
                    let mut w: Vec<u16> = out.to_string_lossy().encode_utf16().chain([0]).collect();
                    unsafe { SystemParametersInfoW(SPI_SETDESKWALLPAPER, 0, Some(w.as_mut_ptr().cast()), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE) }.map_err(|e| e.to_string())
                });
                match r { Ok(()) => self.say(ctx, "Fond d'écran modifié"), Err(e) => err = Err(e) }
            }
            Act::CopyPath(p) => ctx.copy_text(p.to_string_lossy().into_owned()),
            Act::AddFolder => if let Some(f) = rfd::FileDialog::new().pick_folder() && !self.set.folders.contains(&f) {
                self.set.folders.push(f);
                return self.run(Act::Rescan, ctx);
            },
            Act::RemoveFolder(f) => {
                self.set.folders.retain(|x| *x != f);
                if matches!(&self.view, View::Folder(p) if p.starts_with(&f)) { self.view = View::Gallery }
                return self.run(Act::Rescan, ctx);
            }
            Act::OpenFile => {
                let all: Vec<&str> = media::PHOTO_EXT.iter().chain(media::VIDEO_EXT).copied().collect();
                if let Some(v) = rfd::FileDialog::new().add_filter("Photos et vidéos", &all).add_filter("Tous les fichiers", &["*"]).pick_files() {
                    self.open_paths(v.into_iter().map(|p| p.to_string_lossy().into_owned()).collect());
                }
            }
            Act::FindDuplicates => {
                self.dup_running = true;
                let v = self.media.iter().filter(|m| m.trashed.is_none()).map(|m| (m.id, m.path.clone(), m.size)).collect();
                let (tx, ctx) = (self.jobs.0.clone(), ctx.clone());
                std::thread::spawn(move || {
                    let _ = tx.send(Job::Dups(media::duplicates(v)));
                    ctx.request_repaint();
                });
            }
            Act::Rescan => media::scan(self.set.folders.clone(), self.scan.clone(), ctx.clone()),
        }
        if let Err(e) = err { self.say(ctx, format!("Action impossible : {e}")) }
        if reload { self.reload() }
    }

    /// Copie sans jamais écraser ; à l'import, saute ce qui existe déjà à l'identique (nom et taille).
    fn copy(&mut self, v: Vec<PathBuf>, d: PathBuf, import: bool, ctx: &egui::Context) {
        let (tx, ctx2) = (self.jobs.0.clone(), ctx.clone());
        self.say(ctx, format!("Copie de {}…", Self::count(v.len())));
        std::thread::spawn(move || {
            let (mut ok, mut bad, mut skip) = (0, 0, 0);
            for p in &v {
                let n = p.file_name().unwrap_or_default();
                let same = std::fs::metadata(d.join(n)).ok().zip(std::fs::metadata(p).ok()).is_some_and(|(a, b)| a.len() == b.len());
                if import && same { skip += 1; continue }
                let out = media::free_path(&d, &p.file_stem().unwrap_or_default().to_string_lossy(), &p.extension().unwrap_or_default().to_string_lossy());
                if std::fs::copy(p, out).is_ok() { ok += 1 } else { bad += 1 }
            }
            let mut t = format!("{ok} copiées");
            if skip > 0 { t += &format!(", {skip} déjà présentes") }
            if bad > 0 { t += &format!(", {bad} en échec") }
            let _ = tx.send(Job::Toast(t));
            if import { let _ = tx.send(Job::Rescan); }
            ctx2.request_repaint();
        });
    }

    fn modal_ui(&mut self, ctx: &egui::Context, acts: &mut Vec<Act>) {
        let Some(mut m) = self.modal.take() else { return };
        let mut keep = true;
        let head = match m { Modal::NewAlbum(..) => 0, Modal::Rename(..) => 1, _ => 2 };
        let r = egui::Modal::new(egui::Id::unique("dialogue")).frame(egui::Frame::new().fill(c().panel).inner_margin(24).corner_radius(10).stroke(Stroke::new(1.0, c().line))).show(ctx, |ui| {
            ui.set_width(380.0);
            let title = |ui: &mut Ui, t: &str| { ui.label(RichText::new(t).font(theme::serif(26.0))); ui.add_space(6.0); };
            let enter = ui.input(|i| i.key_pressed(Key::Enter));
            match &mut m {
                Modal::NewAlbum(_, n) | Modal::Rename(_, n) | Modal::Url(n) => {
                    let heads = ["Nouvel album", "Renommer l'album", "Lire un flux réseau"];
                    title(ui, heads[head]);
                    let r = ui.add(egui::TextEdit::singleline(n).desired_width(f32::INFINITY).margin(egui::Margin::symmetric(12, 9)));
                    if !r.has_focus() && !r.lost_focus() { r.request_focus() }
                }
                _ => {}
            }
            let mut buttons = |ui: &mut Ui, ok: &str, on: bool| {
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    let y = ui.add_enabled_ui(on, |ui| theme::primary(ui, ok)).inner.clicked() || (enter && on);
                    if ui.button("Annuler").clicked() || y { keep = false }
                    y
                }).inner
            };
            match &m {
                Modal::NewAlbum(ids, n) => {
                    if buttons(ui, "Créer l'album", !n.trim().is_empty()) {
                        match self.db.new_album(n.trim()) {
                            Ok(a) if ids.is_empty() => { self.reload(); acts.push(Act::Go(View::Album(a))) }
                            Ok(a) => acts.push(Act::AddTo(a, ids.clone())),
                            Err(e) => eprintln!("{e}"),
                        }
                    }
                }
                Modal::Rename(a, n) => if buttons(ui, "Renommer", !n.trim().is_empty()) { let _ = self.db.rename_album(*a, n.trim()); self.reload() },
                Modal::Url(u) => {
                    ui.label(theme::muted("Adresse d'un flux ou d'un fichier : http, https, rtsp, rtmp, udp…"));
                    if buttons(ui, "Lire", u.contains("://")) { self.open_paths(vec![u.trim().into()]) }
                }
                Modal::DeleteAlbum(a) => {
                    title(ui, "Supprimer cet album ?");
                    ui.label("Les photos qu'il contient restent dans la galerie.");
                    if buttons(ui, "Supprimer l'album", true) { let _ = self.db.delete_album(*a); self.reload(); acts.push(Act::Go(View::Albums)) }
                }
                Modal::AddTo(ids) => {
                    title(ui, "Ajouter à un album");
                    if ui.button(format!("{}  Nouvel album", ic::PLUS)).clicked() { keep = false; acts.push(Act::Modal(Modal::NewAlbum(ids.clone(), String::new()))) }
                    egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                        for a in &self.albums {
                            if ui.add(egui::Button::new(format!("{}   {}", a.name, a.items.len())).min_size(vec2(ui.available_width(), 34.0))).clicked() { keep = false; acts.push(Act::AddTo(a.id, ids.clone())) }
                        }
                    });
                }
                Modal::Purge(ids) => {
                    title(ui, "Supprimer ces fichiers ?");
                    ui.add(egui::Label::new(format!("{} : envoi dans la Corbeille de Windows, d'où vous pourrez encore les récupérer. Sur un lecteur réseau ou amovible sans corbeille, la suppression peut être définitive.", Self::count(ids.len()))).wrap());
                    if buttons(ui, "Envoyer à la Corbeille Windows", true) {
                        let mut bad = 0;
                        for id in ids {
                            let Some(p) = self.get(*id).map(|m| m.path.clone()) else { continue };
                            if !p.exists() || trash::delete(&p).is_ok() { let _ = self.db.forget(*id); } else { bad += 1 }
                        }
                        self.sel.clear();
                        self.reload();
                        let t = if bad > 0 { format!("{bad} fichiers n'ont pas pu être supprimés") } else { "Fichiers envoyés à la Corbeille Windows".into() };
                        self.say(ui.ctx(), t);
                    }
                }
            }
        });
        if keep && !r.should_close() && self.modal.is_none() { self.modal = Some(m) }
    }

    fn viewer_asks(&mut self, asks: Vec<Ask>, ctx: &egui::Context) {
        for a in asks {
            match a {
                Ask::Close => self.close_viewer(ctx),
                Ask::Fav(i) => { let v = self.get(i).is_some_and(|m| !m.fav); self.run(Act::Fav(vec![i], v), ctx) }
                Ask::Archive(i) => { let v = self.get(i).is_some_and(|m| !m.archived); self.run(Act::Archive(vec![i], v), ctx) }
                Ask::Trash(i) => {
                    self.run(Act::Trash(vec![i]), ctx);
                    if let Some(v) = &mut self.viewer && !v.remove_current(&self.ai) { self.close_viewer(ctx) }
                }
                Ask::AddTo(i) => self.modal = Some(Modal::AddTo(vec![i])),
                Ask::Reveal(p) => self.run(Act::Reveal(p), ctx),
                Ask::Print(p) => self.run(Act::Print(p), ctx),
                Ask::Wallpaper(p) => self.run(Act::Wallpaper(p), ctx),
                Ask::Copy(i) => {
                    let d = arboard::ImageData { width: i.width() as usize, height: i.height() as usize, bytes: std::borrow::Cow::Borrowed(i.as_raw()) };
                    let ok = arboard::Clipboard::new().and_then(|mut c| c.set_image(d)).is_ok();
                    self.say(ctx, if ok { "Image copiée" } else { "Copie impossible" });
                }
                Ask::Saved { from, path } => { let _ = self.jobs.0.send(Job::Added(path, from)); }
                Ask::Toast(t) => self.say(ctx, t),
                Ask::Position(p, t) => { let _ = self.db.set_position(&p, t); }
                Ask::OpenFile => self.run(Act::OpenFile, ctx),
                Ask::OpenUrl => self.modal = Some(Modal::Url(String::new())),
            }
        }
    }
    fn close_viewer(&mut self, ctx: &egui::Context) {
        if let Some(mut v) = self.viewer.take() {
            let mut a = vec![];
            v.save_pos(&mut a);
            v.leave_fs(ctx);
            for x in a { if let Ask::Position(p, t) = x { let _ = self.db.set_position(&p, t); } }
        }
        if let Some(a) = &self.ai { a.cancel(); }
        self.trim_at = ctx.input(|i| i.time) + 1.5;
        ctx.request_repaint_after_secs(1.6);
    }

    fn background(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        self.thumbs.begin(ctx);
        if now > self.trim_at {
            self.trim_at = f64::MAX;
            std::thread::spawn(release_memory);
        }
        if !self.cjk && self.rev != 0 && self.cjk_rev != self.rev {
            self.cjk_rev = self.rev;
            let wide = |s: &str| s.chars().any(|c| ('\u{2E80}'..='\u{D7FF}').contains(&c));
            if self.media.iter().any(|m| wide(&m.path.to_string_lossy())) || self.albums.iter().any(|a| wide(&a.name)) {
                self.cjk = true;
                theme::fonts(ctx, true);
            }
        }
        // Regroupe les rafraîchissements pendant l'indexation.
        if (self.scan.changed.load(Relaxed) || self.thumbs.meta.load(Relaxed)) && now > self.reload_at {
            self.scan.changed.store(false, Relaxed);
            self.thumbs.meta.store(false, Relaxed);
            self.reload_at = now + 1.0;
            self.reload();
            ctx.request_repaint_after_secs(1.1);
        }
        if !self.scan.running.load(Relaxed) && self.scan.again.swap(false, Relaxed) {
            media::scan(self.set.folders.clone(), self.scan.clone(), ctx.clone());
        }
        for j in self.jobs.1.try_iter().collect::<Vec<_>>() {
            match j {
                Job::Dups(d) => { self.dups = Some(d); self.dup_running = false }
                Job::Toast(t) => self.say(ctx, t),
                Job::Rescan => self.run(Act::Rescan, ctx),
                Job::Added(p, from) => {
                    // La copie garde la date, le lieu et l'appareil de l'original.
                    if let Some(mut m) = media::inspect(&p) {
                        if let Some(o) = from.and_then(|i| self.get(i)) {
                            (m.taken, m.camera, m.exposure) = (o.taken, o.camera.clone(), o.exposure.clone());
                            (m.lat, m.lon, m.place) = (o.lat, o.lon, o.place.clone());
                        }
                        if self.set.folders.iter().any(|f| p.starts_with(f)) { let _ = self.db.upsert(&m); }
                        self.reload();
                    }
                    self.say(ctx, format!("Enregistré : {}", p.file_name().unwrap_or_default().to_string_lossy()));
                }
            }
        }
        if self.set != self.saved && now > self.save_at {
            self.save_at = now + 0.7;
            let _ = self.db.save_settings(&self.set);
            self.saved = self.set.clone();
        } else if self.set != self.saved {
            ctx.request_repaint_after_secs(0.8);
        }
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| (!f.path().as_os_str().is_empty()).then(|| f.path().to_path_buf())).collect());
        if !dropped.is_empty() {
            let (subs, rest): (Vec<_>, Vec<_>) = dropped.into_iter().partition(|p| media::SUB_EXT.contains(&media::ext(p).as_str()));
            for s in subs {
                if self.viewer.as_ref().is_some_and(|v| v.add_subtitle(&s)) { self.say(ctx, "Sous-titres ajoutés") }
            }
            if !rest.is_empty() { self.open_paths(rest.into_iter().map(|p| p.to_string_lossy().into_owned()).collect()) }
        }
    }
}

/// Demande à Windows de reprendre les pages libérées mais gardées en réserve par le tas.
fn release_memory() {
    use windows::Win32::System::Memory::*;
    let i: [u32; 2] = [1, 0]; // HEAP_OPTIMIZE_RESOURCES_INFORMATION { Version, Flags }
    unsafe {
        let _ = HeapSetInformation(None, HEAP_INFORMATION_CLASS(3), Some((&raw const i).cast()), size_of_val(&i));
    }
}

fn acts_later(ui: &Ui, a: Act) {
    // La fermeture de navigation détient déjà la file d'actions : on passe par une file globale.
    LATER.lock().unwrap().push(a);
    ui.ctx().request_repaint();
}
static LATER: std::sync::Mutex<Vec<Act>> = std::sync::Mutex::new(vec![]);

fn item_menu(ui: &mut Ui, m: &Media, ids: Vec<i64>, albums: &[Album], view: &View, acts: &mut Vec<Act>) {
    if *view == View::Trash {
        if ui.button("Restaurer").clicked() { acts.push(Act::Restore(ids.clone())) }
        if ui.button("Supprimer…").clicked() { acts.push(Act::Modal(Modal::Purge(ids))) }
        return;
    }
    if ui.button(if m.fav { "Retirer des favoris" } else { "Ajouter aux favoris" }).clicked() { acts.push(Act::Fav(ids.clone(), !m.fav)) }
    ui.menu_button("Ajouter à un album", |ui| {
        if ui.button("Nouvel album…").clicked() { acts.push(Act::Modal(Modal::NewAlbum(ids.clone(), String::new()))) }
        for a in albums.iter().take(15) {
            if ui.button(&a.name).clicked() { acts.push(Act::AddTo(a.id, ids.clone())) }
        }
    });
    if ui.button(if m.archived { "Désarchiver" } else { "Archiver" }).clicked() { acts.push(Act::Archive(ids.clone(), !m.archived)) }
    ui.separator();
    if ui.button("Copier vers…").clicked() { acts.push(Act::Export(ids.clone())) }
    if ui.button("Copier le chemin").clicked() { acts.push(Act::CopyPath(m.path.clone())) }
    if ui.button("Afficher dans l'Explorateur").clicked() { acts.push(Act::Reveal(m.path.clone())) }
    if m.kind == Kind::Photo {
        if ui.button("Imprimer…").clicked() { acts.push(Act::Print(m.path.clone())) }
        if ui.button("Définir en fond d'écran").clicked() { acts.push(Act::Wallpaper(m.path.clone())) }
    }
    ui.separator();
    if ui.button("Mettre à la corbeille").clicked() { acts.push(Act::Trash(ids)) }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if let Some(gl) = frame.gl() {
            crate::mpv::bury(gl);
        }
        self.background(&ctx);
        let mut acts: Vec<Act> = std::mem::take(&mut *LATER.lock().unwrap());

        if let Some(v) = &mut self.viewer {
            let it = v.item().clone();
            let info = it.id.and_then(|i| self.index.get(&i)).map(|i| &self.media[*i]);
            let resume = if it.kind == Kind::Video { self.db.position(Path::new(&it.src)) } else { 0.0 };
            let mut env = Env { set: &mut self.set, ai: &mut self.ai, info, resume, thumbs: &mut self.thumbs, media: &self.media, index: &self.index };
            let asks = v.ui(ui, frame, &mut env);
            if let Some(n) = info.and_then(|m| v.take_note(m)) {
                let _ = self.db.set_note(n.0, &n.1);
                if let Some(i) = self.index.get(&n.0) { self.media[*i].note = n.1 }
            }
            self.viewer_asks(asks, &ctx);
        } else if !self.set.setup_done {
            egui::CentralPanel::default().show(ui, |ui| self.welcome(ui, &ctx));
        } else {
            egui::Panel::left("navigation").exact_size(226.0).resizable(false).show_separator_line(false)
                .frame(egui::Frame::new().fill(c().panel).inner_margin(12)).show(ui, |ui| self.sidebar(ui, &mut acts));
            egui::CentralPanel::default().frame(egui::Frame::new().fill(c().bg).inner_margin(egui::Margin { left: 24, right: 14, top: 14, bottom: 0 })).show(ui, |ui| {
                if self.sel.is_empty() { self.header(ui, &mut acts) } else { self.selection_bar(ui, &mut acts) }
                ui.add_space(6.0);
                match self.view {
                    View::Albums => self.albums_ui(ui, &mut acts),
                    View::Explore => self.explore_ui(ui, &mut acts),
                    View::Duplicates => self.duplicates_ui(ui, &mut acts),
                    View::Settings => self.settings_ui(ui, &mut acts),
                    _ => self.grid(ui, &mut acts),
                }
            });
            if self.modal.is_none() && !ctx.egui_wants_keyboard_input() {
                if ctx.input(|i| i.key_pressed(Key::Escape)) { self.sel.clear() }
                if ctx.input(|i| i.modifiers.command && i.key_pressed(Key::A)) { self.sel = self.layout.ids.iter().copied().collect() }
                if ctx.input(|i| i.modifiers.command && i.key_pressed(Key::O)) { acts.push(Act::OpenFile) }
                if ctx.input(|i| i.key_pressed(Key::Delete)) && !self.sel.is_empty() && self.view != View::Trash { acts.push(Act::Trash(self.sel.iter().copied().collect())) }
            }
            if ctx.data_mut(|d| d.remove_temp::<bool>(egui::Id::unique("vider"))).is_some() { self.sel.clear() }
        }
        self.modal_ui(&ctx, &mut acts);
        for a in acts { self.run(a, &ctx) }

        if let Some((t, until)) = &self.toast {
            if ctx.input(|i| i.time) < *until {
                egui::Area::new(egui::Id::unique("message")).anchor(Align2::CENTER_BOTTOM, vec2(0.0, -110.0)).order(egui::Order::Foreground).interactable(false).show(&ctx, |ui| {
                    egui::Frame::new().fill(theme::NIGHT.raised).stroke(Stroke::new(1.0, theme::NIGHT.line)).corner_radius(8).inner_margin(egui::Margin::symmetric(16, 10)).show(ui, |ui| {
                        ui.label(RichText::new(t).color(theme::NIGHT.text));
                    });
                });
                ctx.request_repaint_after_secs(0.5);
            } else {
                self.toast = None;
            }
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.close_viewer(&egui::Context::default());
        let _ = self.db.save_settings(&self.set);
        if self.set.auto_update && let update::State::Ready(_, p) = &*self.upd.lock().unwrap() {
            let _ = update::install(p, false);
        }
    }
}
