//! The chips of the replies a message quotes or answers: a click brings the reply into sight, its
//! thread opened first. A chip goes with its text as an address of its own, which a copy writes as
//! the message wrote the link.

use gpui_kit::App;
use motile_core::render::rows::ChipQuote;

const SCHEME: &str = "motile-quote:";

/// The address a quote's or an answer's chip opens.
pub fn address(quote: &ChipQuote) -> String {
    format!("{SCHEME}{}", serde_json::to_string(quote).unwrap_or_default())
}

/// The quote or the answer of a chip's address.
pub fn parse(address: &str) -> Option<ChipQuote> {
    serde_json::from_str(address.strip_prefix(SCHEME)?).ok()
}

/// Brings the reply the chip points at into sight.
pub fn open(quote: &ChipQuote, cx: &mut App) {
    super::thread_links::leave(cx);
    let Some(store) = super::thread_links::store(cx) else { return };
    store.update(cx, |store, cx| {
        store.open_quote(quote, cx);
        cx.notify();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use motile_protocol::quotes::Kind;

    #[test]
    fn a_quotes_address_gives_the_quote_back() {
        let quote = ChipQuote {
            kind: Kind::Reply,
            server_id: "s1".into(),
            thread_id: "t1".into(),
            item_id: "i1".into(),
            written: "[Fixed (the clamp)](motile://reply/s1/t1/i1)".into(),
        };
        assert_eq!(parse(&address(&quote)), Some(quote));
        assert_eq!(parse("motile://reply/s1/t1/i1"), None);
    }
}
