//! The bots a message names: the `@` menu writes them, and the composer and the transcript show
//! them as chips with the bot's face, which open its card. Naming a bot points the agent at it.

use motile_protocol::bot_mentions::Mention;
use motile_protocol::wire::BotFace;

use crate::bots::drawing;
use crate::model_search;
use crate::render::markdown::utf16_len;
use crate::render::rows::{ChipMember, SkillChip};

/// The most bots the `@` menu lists.
const BOTS_LISTED: usize = 6;

/// One of the account's bots, which names its mentions' chips.
#[derive(Clone, PartialEq, Debug)]
pub struct KnownBot {
    pub server_id: String,
    pub id: String,
    pub name: String,
    pub description: String,
    pub face: BotFace,
    pub resting: bool,
}

/// The bot's chip at `range`, by the name the text writes until it is named.
pub fn chip(text: &str, mention: &Mention<'_>) -> SkillChip {
    let face = BotFace::default();
    SkillChip {
        start: utf16_len(&text[..mention.range.start]),
        len: utf16_len(&text[mention.range.clone()]),
        name: mention.bot_id.to_string(),
        label: mention.name.to_string(),
        command: false,
        thread: None,
        file: None,
        quote: None,
        member: Some(ChipMember {
            bot_id: mention.bot_id.to_string(),
            name: mention.name.to_string(),
            drawing: Box::new(drawing(face.shape)),
            color: face.color.token().to_string(),
            written: Some(text[mention.range.clone()].to_string()),
        }),
        model: None,
        server: None,
        attachment: None,
    }
}

/// Gives the bots' chips their names and faces now. Returns whether one changed.
pub fn name(chips: &mut [SkillChip], bots: &[KnownBot]) -> bool {
    let mut changed = false;
    for chip in chips {
        let Some(member) = chip.member.as_mut().filter(|member| member.written.is_some()) else { continue };
        let Some(known) = bots.iter().find(|known| known.id == member.bot_id) else { continue };
        let (shape, color) = (drawing(known.face.shape), known.face.color.token());
        if chip.label != known.name || *member.drawing != shape || member.color != color {
            chip.label = known.name.clone();
            member.name = known.name.clone();
            *member.drawing = shape;
            member.color = color.to_string();
            changed = true;
        }
    }
    changed
}

/// The bot as the `@` menu offers it: its face, and the link picking it writes.
pub fn offered(bot: &KnownBot) -> ChipMember {
    ChipMember {
        bot_id: bot.id.clone(),
        name: bot.name.clone(),
        drawing: Box::new(drawing(bot.face.shape)),
        color: bot.face.color.token().to_string(),
        written: Some(motile_protocol::bot_mentions::written(&bot.server_id, &bot.id, &bot.name)),
    }
}

/// The bots whose names fit `query`, what follows the `@`, as many as the menu lists. Nothing
/// typed fits every one.
pub fn fitting<'a>(query: &str, bots: &'a [KnownBot]) -> Vec<&'a KnownBot> {
    let words = model_search::words(query);
    let fits = |bot: &&KnownBot| words.is_empty() || model_search::matches(&words, &[&bot.name]);
    bots.iter().filter(fits).take(BOTS_LISTED).collect()
}

#[cfg(test)]
mod tests {
    use motile_protocol::wire::{BotColor, BotShape};

    use super::*;

    fn bot(id: &str, name: &str) -> KnownBot {
        let face = BotFace { shape: BotShape::Ghost, color: BotColor::default() };
        KnownBot {
            server_id: "s1".into(),
            id: id.into(),
            name: name.into(),
            description: String::new(),
            face,
            resting: false,
        }
    }

    #[test]
    fn a_bot_s_link_is_a_chip_with_its_face_once_it_is_known() {
        let text = "What is [Old name](motile://bot/s1/b1) doing?";
        let mentions = motile_protocol::bot_mentions::mentions(text);
        let mut chips = vec![chip(text, &mentions[0])];
        assert_eq!((chips[0].start, chips[0].len), (8, 30));
        assert_eq!(chips[0].member.as_ref().unwrap().written.as_deref(), Some("[Old name](motile://bot/s1/b1)"));
        assert!(name(&mut chips, &[bot("b1", "Scout")]));
        let member = chips[0].member.as_ref().unwrap();
        assert_eq!((chips[0].label.as_str(), member.drawing.as_ref()), ("Scout", &drawing(BotShape::Ghost)));
        assert!(!name(&mut chips, &[bot("b1", "Scout")]), "nothing changes the second time");
    }

    #[test]
    fn nothing_typed_lists_every_bot_and_a_word_the_bots_it_fits() {
        let bots = [bot("b1", "Scout"), bot("b2", "Ledger")];
        let names = |query: &str| fitting(query, &bots).iter().map(|bot| bot.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(""), ["Scout", "Ledger"]);
        assert_eq!(names("led"), ["Ledger"]);
    }
}
