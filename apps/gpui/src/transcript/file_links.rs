//! The chips of the files of the thread's folder a reply points at: a click opens the file in the
//! panel, at its lines. A chip goes with its text as an address of its own, which a copy writes as
//! the reply wrote the path.

use gpui_kit::App;
use motile_core::render::rows::ChipFile;

const SCHEME: &str = "motile-file:";

/// The address a file's chip opens.
pub fn address(file: &ChipFile) -> String {
    format!("{SCHEME}{}", serde_json::to_string(file).unwrap_or_default())
}

/// The file of a chip's address.
pub fn parse(address: &str) -> Option<ChipFile> {
    serde_json::from_str(address.strip_prefix(SCHEME)?).ok()
}

/// Opens the file in the panel, with its lines in view and selected. In a group chat it is in the
/// home folder of the member `bot_id`, which wrote it.
pub fn open(file: &ChipFile, bot_id: Option<&str>, cx: &mut App) {
    super::thread_links::leave(cx);
    let Some(store) = super::thread_links::store(cx) else { return };
    let lines = file.line.map(|line| (line, file.end_line.unwrap_or(line)));
    let (path, bot_id) = (file.path.clone(), bot_id.map(str::to_string));
    store.update(cx, |store, cx| {
        let bot_id = bot_id.filter(|_| store.selected_group().is_some());
        store.show_file(path, lines, bot_id);
        cx.notify();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_files_address_gives_the_file_back() {
        let file = ChipFile {
            path: "src/a b#c.rs".into(),
            line: Some(4),
            end_line: Some(9),
            written: "/srv/api/src/a b#c.rs#L4-L9".into(),
        };
        assert_eq!(parse(&address(&file)), Some(file));
        assert_eq!(parse("https://motile.app"), None);
    }
}
