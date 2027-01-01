//! Shape a music badge with Qt Gui on track changes only. Keep GUI libraries
//! out of normal scene processes, including while the track texture is cached.
use std::io::Write;
use std::process::{Command, Stdio};

/// Sizes and placement of the three rows.
pub(crate) struct InfoBlock<'a> {
    pub title: &'a str,
    pub artist: &'a str,
    pub badge: &'a str,
    pub centered: bool,
}

/// Draws the badge, title and artist into the premultiplied RGBA buffer `out` of
/// `width` x `height` pixels. The badge is indented by `badge_indent` for the status dot and the
/// returned value is where the dot goes: `(centre x, centre y, radius)`.
pub(crate) fn rasterize_info_block(
    block: &InfoBlock<'_>,
    width: u32,
    height: u32,
    out: &mut [u8],
) -> Result<(f32, f32, f32), String> {
    let mut exe = std::env::current_exe().map_err(|e| e.to_string())?;
    exe.set_file_name("frustless-kde-text");
    #[cfg(test)]
    {
        static BUILD: std::sync::Once = std::sync::Once::new();
        BUILD.call_once(|| {
            assert!(
                Command::new(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../linux/qt/build-text.sh"
                ))
                .arg(exe.parent().unwrap())
                .status()
                .unwrap()
                .success()
            );
        });
    }
    let request = serde_json::json!({"title":block.title,"artist":block.artist,"badge":block.badge,
        "centered":block.centered,"width":width,"height":height});
    let mut child = Command::new(exe)
        .env("QT_QPA_PLATFORM", "offscreen")
        .env_remove("QT_QPA_PLATFORMTHEME")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let written = child
        .stdin
        .take()
        .unwrap()
        .write_all(request.to_string().as_bytes());
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    written.map_err(|e| e.to_string())?;
    if !output.status.success() || output.stdout.len() != 12 + out.len() {
        return Err("invalid Qt track image".into());
    }
    let component = |i| f32::from_ne_bytes(output.stdout[i..i + 4].try_into().unwrap());
    out.copy_from_slice(&output.stdout[12..]);
    Ok((component(0), component(4), component(8)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lit pixels of the rows below the badge.
    fn ink(title: &str, artist: &str) -> usize {
        let (w, h) = (600u32, 160u32);
        let mut out = vec![0u8; (w * h * 4) as usize];
        let block = InfoBlock {
            title,
            artist,
            badge: "NOW PLAYING",
            centered: true,
        };
        let dot = rasterize_info_block(&block, w, h, &mut out).unwrap();
        assert!(dot.0 > 0.0 && dot.0 < 300.0);
        out.as_chunks::<4>()
            .0
            .iter()
            .skip((w * 34) as usize)
            .filter(|p| p[3] > 0)
            .count()
    }

    #[test]
    fn any_script_and_very_long_titles_are_drawn() {
        for title in ["বাংলা গান", "اغنية عربية", "夜に駆ける", "Привет 🎵"]
        {
            assert!(ink(title, "") > 100, "{title}");
        }
        assert!(ink(&"long ".repeat(200), &"x".repeat(512)) > 100);
        assert_eq!(ink("", ""), 0);
    }
}
