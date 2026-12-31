//! Identité visuelle : rouille, vert-de-gris et papier.
use egui::{Color32, CornerRadius, FontFamily, FontId, Stroke, Vec2, vec2};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

static DARK: AtomicBool = AtomicBool::new(true);

pub struct Pal {
    pub bg: Color32,
    pub panel: Color32,
    pub raised: Color32,
    pub hover: Color32,
    pub line: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub rust: Color32,
    pub on_rust: Color32,
    pub patina: Color32,
}
const fn h(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}
pub static NIGHT: Pal = Pal {
    bg: h(0x141211), panel: h(0x1B1816), raised: h(0x27221F), hover: h(0x322B27), line: h(0x3B332E), text: h(0xF2EAE1),
    muted: h(0xA79A8F), rust: h(0xE07A45), on_rust: h(0x1D0F07), patina: h(0x7DBBA8),
};
static DAY: Pal = Pal {
    bg: h(0xF7F3EC), panel: h(0xEFE8DD), raised: h(0xFFFCF6), hover: h(0xE5DBCD), line: h(0xD6CABA), text: h(0x2B221D),
    muted: h(0x75675C), rust: h(0xB04E1E), on_rust: h(0xFFF8F0), patina: h(0x2F7564),
};
pub fn c() -> &'static Pal {
    if DARK.load(Relaxed) { &NIGHT } else { &DAY }
}

pub fn serif(s: f32) -> FontId {
    FontId::new(s, FontFamily::Name("serif".into()))
}
pub fn sans(s: f32) -> FontId {
    FontId::proportional(s)
}

/// `cjk` charge les polices asiatiques de Windows (≈ 40 Mo de RAM), seulement si un nom en a besoin.
pub fn fonts(ctx: &egui::Context, cjk: bool) {
    use egui::{FontData, FontDefinitions};
    let mut f = FontDefinitions::empty();
    f.font_data.insert("sans".into(), FontData::from_static(include_bytes!("../assets/fonts/InstrumentSans.ttf")).into());
    f.font_data.insert("serif".into(), FontData::from_static(include_bytes!("../assets/fonts/InstrumentSerif-Regular.ttf")).into());
    let mut fall = vec![];
    // Secours pour les noms de fichiers non latins.
    let names: &[&str] = if cjk { &["segoeui.ttf", "msyh.ttc", "malgun.ttf"] } else { &["segoeui.ttf"] };
    for n in names {
        if let Ok(b) = std::fs::read(std::path::Path::new("C:/Windows/Fonts").join(n)) {
            f.font_data.insert(n.to_string(), FontData::from_owned(b).into());
            fall.push(n.to_string());
        }
    }
    let list = |first: &str| std::iter::once(first.to_string()).chain(fall.clone()).collect::<Vec<_>>();
    f.families.insert(FontFamily::Proportional, list("sans"));
    f.families.insert(FontFamily::Monospace, list("sans"));
    f.families.insert(FontFamily::Name("serif".into()), list("serif"));
    egui_phosphor::add_to_fonts(&mut f, egui_phosphor::Variant::Regular);
    ctx.set_fonts(f);
}

pub fn apply(ctx: &egui::Context, dark: bool) {
    DARK.store(dark, Relaxed);
    ctx.set_theme(if dark { egui::Theme::Dark } else { egui::Theme::Light });
    let p = c();
    ctx.all_styles_mut(|s| {
        use egui::TextStyle::*;
        s.text_styles = [(Small, 12.0), (Body, 14.0), (Button, 14.0), (Monospace, 13.0)]
            .into_iter()
            .map(|(k, v)| (k, sans(v)))
            .chain([(Heading, serif(30.0))])
            .collect();
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(12.0, 7.0);
        s.spacing.interact_size.y = 32.0;
        s.spacing.slider_width = 170.0;
        s.interaction.selectable_labels = false;
        let v = &mut s.visuals;
        *v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        v.panel_fill = p.bg;
        v.window_fill = p.panel;
        v.window_stroke = Stroke::new(1.0, p.line);
        v.window_corner_radius = CornerRadius::same(10);
        v.menu_corner_radius = CornerRadius::same(8);
        v.extreme_bg_color = p.raised;
        v.faint_bg_color = p.panel;
        v.hyperlink_color = p.rust;
        v.selection.bg_fill = p.rust.gamma_multiply(0.45);
        v.selection.stroke = Stroke::new(1.0, p.text);
        v.slider_trailing_fill = true;
        for (w, bg, fg) in [
            (&mut v.widgets.noninteractive, p.panel, p.text),
            (&mut v.widgets.inactive, p.raised, p.text),
            (&mut v.widgets.hovered, p.hover, p.text),
            (&mut v.widgets.active, p.hover, p.rust),
            (&mut v.widgets.open, p.hover, p.text),
        ] {
            w.bg_fill = bg;
            w.weak_bg_fill = bg;
            w.fg_stroke = Stroke::new(1.2, fg);
            w.bg_stroke = Stroke::NONE;
            w.corner_radius = CornerRadius::same(6);
            w.expansion = 0.0;
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.line);
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, p.line);
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, p.line);
    });
}

/// Bouton-icône carré, avec libellé au survol et pour les lecteurs d'écran.
pub fn icon(ui: &mut egui::Ui, glyph: &str, tip: &str, on: bool) -> egui::Response {
    icon_sized(ui, glyph, tip, on, 36.0)
}
pub fn icon_sized(ui: &mut egui::Ui, glyph: &str, tip: &str, on: bool, size: f32) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    let p = c();
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(r, 6, p.hover);
    }
    let col = if on { p.rust } else { ui.visuals().text_color() };
    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, glyph, sans(size * 0.55), col);
    resp.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand)
}
pub fn primary(ui: &mut egui::Ui, t: &str) -> egui::Response {
    ui.add(egui::Button::new(egui::RichText::new(t).color(c().on_rust)).fill(c().rust))
}
pub fn muted(t: impl Into<String>) -> egui::RichText {
    egui::RichText::new(t).color(c().muted)
}
/// Interrupteur avec titre et explication.
pub fn switch(ui: &mut egui::Ui, on: &mut bool, title: &str, sub: &str) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let (r, resp) = ui.allocate_exact_size(vec2(42.0, 24.0), egui::Sense::click());
        if resp.clicked() {
            *on = !*on;
            changed = true;
        }
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, true, *on, title));
        let t = ui.ctx().animate_bool(resp.id, *on);
        let p = c();
        ui.painter().rect_filled(r, 12, if *on { p.rust } else { p.line });
        let x = egui::lerp(r.left() + 12.0..=r.right() - 12.0, t);
        ui.painter().circle_filled(egui::pos2(x, r.center().y), 8.5, if *on { p.on_rust } else { p.text });
        if resp.has_focus() {
            ui.painter().rect_stroke(r.expand(2.0), 13, Stroke::new(1.5, p.patina), egui::StrokeKind::Outside);
        }
        ui.add_space(6.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(title);
            if !sub.is_empty() {
                ui.add(egui::Label::new(muted(sub).size(12.5)).wrap());
            }
        });
    });
    changed
}
