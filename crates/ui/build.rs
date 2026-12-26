fn main() {
    #[cfg(target_os = "windows")]
    {
        println!("cargo:rerun-if-changed=assets/app.ico");
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/app.ico");
        res.set("ProductName", "FRustless-KDE");
        res.set("CompanyName", "FRustless-KDE Contributors");
        res.set("OriginalFilename", "FRustless-KDE.exe");
        res.set("LegalCopyright", "GPL-3.0-only, FRustless-KDE Contributors");
        res.set(
            "FileDescription",
            "FRustless-KDE — Windows Live Wallpaper Engine",
        );
        if let Err(err) = res.compile() {
            println!("cargo:warning=winresource skipped: {err}");
        }
    }
}
