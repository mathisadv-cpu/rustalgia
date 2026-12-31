fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    let mut r = winresource::WindowsResource::new();
    r.set_icon("assets/icon.ico").set("ProductName", "Rustalgia").set("FileDescription", "Rustalgia");
    r.compile().expect("ressources Windows");
}
