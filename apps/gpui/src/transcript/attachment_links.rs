//! The address a message's mark of an attached file opens: the file's place among the message's.

const SCHEME: &str = "motile-attachment:";

pub struct AttachmentLink<'a> {
    pub index: usize,
    /// The mark as the message writes it.
    pub written: &'a str,
}

pub fn address(chip: &motile_core::render::rows::ChipAttachment) -> String {
    format!("{SCHEME}{}/{}", chip.index, chip.written)
}

pub fn parse(url: &str) -> Option<AttachmentLink<'_>> {
    let (index, written) = url.strip_prefix(SCHEME)?.split_once('/')?;
    Some(AttachmentLink { index: index.parse().ok()?, written })
}
