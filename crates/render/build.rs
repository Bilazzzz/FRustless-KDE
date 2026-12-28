fn main() {
    println!("cargo::rustc-check-cfg=cfg(va_texture)");
    #[cfg(target_os = "linux")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux")
        && std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86_64")
    {
        // Optional: never add a hard FFmpeg SONAME dependency to portable workers.
        println!("cargo::rerun-if-env-changed=FRAME_NO_VA_TEXTURE");
        println!("cargo::rerun-if-changed=src/linux/va_texture.c");
        if std::env::var_os("FRAME_NO_VA_TEXTURE").is_some() {
            return;
        }
        let mut build = cc::Build::new();
        for name in ["libavformat", "libavcodec", "libavutil"] {
            let Ok(lib) = pkg_config::Config::new().cargo_metadata(false).probe(name) else {
                return;
            };
            build.includes(lib.include_paths);
        }
        println!("cargo::rerun-if-changed=src/linux/half_nv12.h");
        build.file("src/linux/va_texture.c").compile("va_texture");
        println!("cargo::rustc-cfg=va_texture");
    }
}
