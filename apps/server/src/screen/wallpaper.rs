//! The wallpaper of the screen computer use gives the agents, so that an empty one doesn't look
//! like a picture that never came. Drawn from `assets/wallpaper.svg` in the theme's dark colours,
//! in flat bands without blurs, which cost the video next to nothing.

use anyhow::Context;
use resvg::{tiny_skia, usvg};

const SVG: &str = include_str!("../../assets/wallpaper.svg");
const TOKENS: &str = include_str!("../../../../packages/theme/tokens.json");
const COLORS: [&str; 6] = ["background-secondary", "foreground", "primary", "merged", "process", "pink"];

/// The wallpaper as BGRA rows, `width` by `height`, cut to fill it from the middle.
pub fn render(width: u32, height: u32) -> anyhow::Result<Vec<u8>> {
    let tokens: serde_json::Value = serde_json::from_str(TOKENS)?;
    let dark = &tokens["colors"]["dark"];
    let mut svg = SVG.to_string();
    for name in COLORS {
        let color = dark[name].as_str().with_context(|| format!("The theme has no {name} colour."))?;
        svg = svg.replace(&format!("{{{name}}}"), color);
    }
    let tree = usvg::Tree::from_str(&svg, &usvg::Options::default())?;
    let mut pixmap = tiny_skia::Pixmap::new(width, height).context("The wallpaper has no size.")?;
    let drawn = tree.size();
    let scale = (width as f32 / drawn.width()).max(height as f32 / drawn.height());
    let (left, top) = ((width as f32 - drawn.width() * scale) / 2., (height as f32 - drawn.height() * scale) / 2.);
    resvg::render(&tree, tiny_skia::Transform::from_row(scale, 0., 0., scale, left, top), &mut pixmap.as_mut());
    let mut data = pixmap.take();
    for pixel in data.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Ok(data)
}

/// Sets the wallpaper as the background of the X server at `display`, which keeps it after this
/// connection closes.
#[cfg(target_os = "linux")]
pub fn paint(display: &str) -> anyhow::Result<()> {
    use x11rb::connection::{Connection, RequestConnection};
    use x11rb::protocol::xproto::{
        ChangeWindowAttributesAux, ConnectionExt as _, CreateGCAux, ImageFormat, ImageOrder,
    };

    let (conn, screen) = x11rb::connect(Some(display))?;
    let setup = conn.setup();
    let root = &setup.roots[screen];
    let bits =
        setup.pixmap_formats.iter().find(|format| format.depth == root.root_depth).map(|format| format.bits_per_pixel);
    anyhow::ensure!(
        root.root_depth == 24 && bits == Some(32) && setup.image_byte_order == ImageOrder::LSB_FIRST,
        "The screen's pixels aren't laid out as the wallpaper's."
    );
    let (width, height) = (root.width_in_pixels, root.height_in_pixels);
    let data = render(u32::from(width), u32::from(height))?;
    let pixmap = conn.generate_id()?;
    conn.create_pixmap(root.root_depth, pixmap, root.root, width, height)?;
    let gc = conn.generate_id()?;
    conn.create_gc(gc, pixmap, &CreateGCAux::new())?;
    let row = usize::from(width) * 4;
    let rows = ((conn.maximum_request_bytes() - 1024) / row).max(1);
    for (index, strip) in data.chunks(rows * row).enumerate() {
        let (top, count) = ((index * rows) as i16, (strip.len() / row) as u16);
        conn.put_image(ImageFormat::Z_PIXMAP, pixmap, gc, width, count, 0, top, 0, root.root_depth, strip)?;
    }
    conn.change_window_attributes(root.root, &ChangeWindowAttributesAux::new().background_pixmap(pixmap))?;
    conn.clear_area(false, root.root, 0, 0, 0, 0)?;
    conn.free_gc(gc)?;
    conn.free_pixmap(pixmap)?;
    conn.get_input_focus()?.reply()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wallpaper_fills_any_size_in_the_themes_colours() {
        for (width, height) in [(1920, 1080), (1280, 1024), (800, 1280)] {
            let data = render(width, height).unwrap();
            assert_eq!(data.len(), (width * height * 4) as usize);
            assert!(data.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255), "it is opaque");
        }
        let corner = &render(64, 36).unwrap()[63 * 4..64 * 4];
        assert!(corner[0] > corner[2] && corner[0] > 40, "its top right corner is blue: {corner:?}");
    }
}
