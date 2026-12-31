#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod ai;
mod app;
mod db;
mod defaults;
mod edit;
mod media;
mod mpv;
mod theme;
mod thumbs;
mod update;
mod viewer;

fn main() -> eframe::Result {
    // Signale à l'installateur que l'application est ouverte.
    let _mutex = unsafe { windows::Win32::System::Threading::CreateMutexW(None, false, windows::core::w!("RustalgiaRunning")) };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let icon = image::load_from_memory(include_bytes!("../assets/icon.png")).map(|i| {
        let i = i.into_rgba8();
        egui::IconData { width: i.width(), height: i.height(), rgba: i.into_raw() }
    });
    let mut vp = egui::ViewportBuilder::default()
        .with_title("Rustalgia")
        .with_app_id("Rustalgia")
        .with_inner_size([1360.0, 860.0])
        .with_min_inner_size([760.0, 520.0])
        .with_drag_and_drop(true);
    if let Ok(i) = icon {
        vp = vp.with_icon(i);
    }
    // Essais automatisés : « x,y,largeur,hauteur » imposés, sans prendre le focus.
    let place: Vec<f32> = std::env::var("RUSTALGIA_WINDOW").unwrap_or_default().split(',').filter_map(|v| v.parse().ok()).collect();
    if let [x, y, w, h] = place[..] {
        vp = vp.with_position([x, y]).with_inner_size([w, h]).with_active(false);
    }
    let centered = vp.position.is_none();
    let opts = eframe::NativeOptions { viewport: vp, centered, ..Default::default() };
    eframe::run_native("Rustalgia", opts, Box::new(|cc| Ok(Box::new(app::App::new(cc, args)?))))
}
