fn main() {
    #[cfg(target_os = "windows")]
    {
        println!("cargo:rerun-if-changed=icons/icon.ico");
        if std::path::Path::new("icons/icon.ico").is_file() {
            let mut res = tauri_winres::WindowsResource::new();
            res.set_icon("icons/icon.ico");
            if let Err(err) = res.compile() {
                println!("cargo:warning=Failed to embed Windows icon resource: {err}");
            }
        }
    }
}
