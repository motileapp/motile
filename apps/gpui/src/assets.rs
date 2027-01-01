//! The app's own images, before the Lucide icons GPUI Kit bundles.

use std::borrow::Cow;

use gpui_kit::*;

const OWN: &[(&str, &[u8])] = &[
    ("icons/claude.svg", include_bytes!("../assets/icons/claude.svg")),
    ("icons/openai.svg", include_bytes!("../assets/icons/openai.svg")),
    // Lobe Icons' (MIT, `LICENSE-lobe-icons` beside it).
    ("icons/grok.svg", include_bytes!("../assets/icons/grok.svg")),
    ("icons/openrouter.svg", include_bytes!("../assets/icons/openrouter.svg")),
    ("icons/antigravity.svg", include_bytes!("../assets/icons/antigravity.svg")),
    ("icons/opencode.svg", include_bytes!("../assets/icons/opencode.svg")),
    ("icons/opencode-fill.svg", include_bytes!("../assets/icons/opencode-fill.svg")),
    ("icons/github-mark.svg", include_bytes!("../assets/icons/github-mark.svg")),
    ("icons/motile-mark.svg", include_bytes!("../assets/icons/motile-mark.svg")),
    ("icons/motile-symbol.svg", include_bytes!("../assets/icons/motile-symbol.svg")),
    ("icons/google-blue.svg", include_bytes!("../assets/icons/google-blue.svg")),
    ("icons/google-green.svg", include_bytes!("../assets/icons/google-green.svg")),
    ("icons/google-yellow.svg", include_bytes!("../assets/icons/google-yellow.svg")),
    ("icons/google-red.svg", include_bytes!("../assets/icons/google-red.svg")),
    ("icons/smile-plus.svg", include_bytes!("../assets/icons/smile-plus.svg")),
    ("icons/linear.svg", include_bytes!("../assets/icons/linear.svg")),
    ("icons/ricrac.svg", include_bytes!("../assets/icons/ricrac.svg")),
    // Simple Icons' marks (CC0).
    ("icons/elevenlabs.svg", include_bytes!("../assets/icons/elevenlabs.svg")),
    ("icons/macos.svg", include_bytes!("../assets/icons/macos.svg")),
    ("icons/linux.svg", include_bytes!("../assets/icons/linux.svg")),
    ("icons/ubuntu.svg", include_bytes!("../assets/icons/ubuntu.svg")),
    ("icons/debian.svg", include_bytes!("../assets/icons/debian.svg")),
    ("icons/fedora.svg", include_bytes!("../assets/icons/fedora.svg")),
    ("icons/centos.svg", include_bytes!("../assets/icons/centos.svg")),
    ("icons/rhel.svg", include_bytes!("../assets/icons/rhel.svg")),
    ("icons/rocky.svg", include_bytes!("../assets/icons/rocky.svg")),
    ("icons/alma.svg", include_bytes!("../assets/icons/alma.svg")),
    ("icons/arch.svg", include_bytes!("../assets/icons/arch.svg")),
    ("icons/opensuse.svg", include_bytes!("../assets/icons/opensuse.svg")),
    ("icons/alpine.svg", include_bytes!("../assets/icons/alpine.svg")),
    ("icons/nixos.svg", include_bytes!("../assets/icons/nixos.svg")),
    ("icons/windows.svg", include_bytes!("../assets/icons/windows.svg")),
    ("icons/mac-mini.svg", include_bytes!("../assets/icons/mac-mini.svg")),
    ("icons/mac-studio.svg", include_bytes!("../assets/icons/mac-studio.svg")),
    ("icons/dgx-spark.svg", include_bytes!("../assets/icons/dgx-spark.svg")),
    ("icons/effort-low.svg", include_bytes!("../assets/icons/effort-low.svg")),
    ("icons/effort-medium.svg", include_bytes!("../assets/icons/effort-medium.svg")),
    ("icons/effort-high.svg", include_bytes!("../assets/icons/effort-high.svg")),
    ("icons/chevron-down-trimmed.svg", include_bytes!("../assets/icons/chevron-down-trimmed.svg")),
    ("icons/chevron-right-trimmed.svg", include_bytes!("../assets/icons/chevron-right-trimmed.svg")),
    ("icons/undo-2-trimmed.svg", include_bytes!("../assets/icons/undo-2-trimmed.svg")),
    // Lucide's settings, with the dot at its corner cut out of it.
    ("icons/settings-dotted.svg", include_bytes!("../assets/icons/settings-dotted.svg")),
    // A bot's round face, and a group chat's two: the Mac app's `botFace` and `botGroup`.
    ("icons/bot-face.svg", include_bytes!("../assets/icons/bot-face.svg")),
    ("icons/bot-group.svg", include_bytes!("../assets/icons/bot-group.svg")),
];

/// DM Sans, the app's typeface, in the weights the views use.
pub const FONTS: &[&[u8]] = &[
    include_bytes!("../assets/fonts/DMSans-Regular.ttf"),
    include_bytes!("../assets/fonts/DMSans-Medium.ttf"),
    include_bytes!("../assets/fonts/DMSans-SemiBold.ttf"),
    include_bytes!("../assets/fonts/DMSans-Bold.ttf"),
    include_bytes!("../assets/fonts/DMSans-Italic.ttf"),
    include_bytes!("../assets/fonts/DMSans-MediumItalic.ttf"),
    include_bytes!("../assets/fonts/DMSans-SemiBoldItalic.ttf"),
];

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, bytes)) = OWN.iter().find(|(name, _)| *name == path) {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        gpui_kit::assets::AllAssets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut names = gpui_kit::assets::AllAssets.list(path)?;
        names.extend(OWN.iter().filter(|(name, _)| name.starts_with(path)).map(|(name, _)| SharedString::from(*name)));
        Ok(names)
    }
}
