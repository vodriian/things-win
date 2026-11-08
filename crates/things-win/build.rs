// Embeds the app icon. GPUI already embeds the Windows manifest, so this
// adds only the icon and version info.

include!("src/icon_pixels.rs");

fn main() {
    println!("cargo:rerun-if-changed=src/icon_pixels.rs");
    #[cfg(windows)]
    {
        let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
        let ico = out.join("app.ico");
        std::fs::write(&ico, icon_ico(&[16, 24, 32, 48, 64, 256])).expect("write icon");
        let mut res = winresource::WindowsResource::new();
        res.set_icon(ico.to_str().unwrap());
        res.set("FileDescription", "Things for Windows");
        res.set("ProductName", "Things for Windows");
        res.compile().expect("compile Windows resources");
    }
}
