//! A bot's pages as the clients list them, and the card a `save_page` call shows in its chat.

use chrono::{DateTime, FixedOffset, TimeZone};
use motile_protocol::wire::{Page, ToolCall, ToolStatus};
use serde::Serialize;
use serde_json::Value;

/// The tool a bot saves a page with, as its calls are named.
pub const SAVE_PAGE_TOOL: &str = "mcp__motile__save_page";

/// The item a page's program is hosted under, so that its row is `page:<slug>/0`.
pub const PAGE_ITEM: &str = "page:";

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct PageView {
    #[serde(flatten)]
    pub page: Page,
    /// "Updated 14:04 by Nightly CI sweep", "Updated yesterday", "Updated Nov 7".
    pub updated_text: String,
}

pub fn view<Tz: TimeZone>(page: &Page, now: f64, zone: &Tz, hour12: bool) -> PageView {
    PageView { page: page.clone(), updated_text: updated_text(page, now, zone, hour12) }
}

/// When the page was updated and by which routine, its time on a 12-hour clock when `hour12`.
pub fn updated_text<Tz: TimeZone>(page: &Page, now: f64, zone: &Tz, hour12: bool) -> String {
    let when = when(page.updated_at, now, zone, hour12);
    match &page.updated_by {
        Some(routine) => format!("Updated {when} by {routine}"),
        None => format!("Updated {when}"),
    }
}

/// "14:04" (or "2:04 PM") today, "yesterday", "Monday" this week, "Nov 7" this year, "Nov 7, 2025"
/// before.
fn when<Tz: TimeZone>(at: f64, now: f64, zone: &Tz, hour12: bool) -> String {
    let (Some(then), Some(today)) = (local(at, zone), local(now, zone)) else { return String::new() };
    let days = (today.date_naive() - then.date_naive()).num_days();
    match days {
        ..=0 => then.format(crate::render::clock::time_format(hour12)).to_string(),
        1 => "yesterday".to_string(),
        2..7 => then.format("%A").to_string(),
        _ if then.format("%Y").to_string() == today.format("%Y").to_string() => then.format("%b %-d").to_string(),
        _ => then.format("%b %-d, %Y").to_string(),
    }
}

fn local<Tz: TimeZone>(at: f64, zone: &Tz) -> Option<DateTime<FixedOffset>> {
    Some(DateTime::from_timestamp(at as i64, 0)?.with_timezone(zone).fixed_offset())
}

/// The page a finished `save_page` call saved, from what it answered, or from what it was given
/// when the answer can't be read.
pub fn saved(call: &ToolCall) -> Option<Page> {
    if call.name != SAVE_PAGE_TOOL || call.status != ToolStatus::Succeeded {
        return None;
    }
    if let Some(page) = call.output.as_deref().and_then(|output| serde_json::from_str::<Page>(output).ok()) {
        return Some(page);
    }
    let input: Value = serde_json::from_str(&call.input).unwrap_or_default();
    let text = |key: &str| input[key].as_str().map(str::to_string);
    Some(Page {
        id: String::new(),
        slug: text("slug")?,
        title: text("title")?,
        description: text("description").unwrap_or_default(),
        updated_at: 0.0,
        updated_by: None,
        version: 0,
    })
}

/// What a page's card says under its title: its description, or when it was updated.
pub fn card_text<Tz: TimeZone>(page: &Page, now: f64, zone: &Tz, hour12: bool) -> String {
    match (page.description.trim(), page.updated_at > 0.0) {
        ("", true) => updated_text(page, now, zone, hour12),
        (description, _) => description.to_string(),
    }
}

pub fn row_id(slug: &str) -> String {
    format!("{PAGE_ITEM}{slug}/0")
}

pub fn is_page_row(row_id: &str) -> bool {
    row_id.starts_with(PAGE_ITEM)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    fn page(updated_at: f64, updated_by: Option<&str>) -> Page {
        Page {
            id: "p".into(),
            slug: "ci-health".into(),
            title: "CI health".into(),
            description: String::new(),
            updated_at,
            updated_by: updated_by.map(str::to_string),
            version: 3,
        }
    }

    #[test]
    fn a_page_s_time_follows_the_device_s_clock() {
        let istanbul = FixedOffset::east_opt(3 * 3600).unwrap();
        let now = 1_796_990_400.0; // Friday, December 11, 2026, 15:00 in Istanbul
        let updated = page(now - 60.0 * 60.0, Some("Nightly CI sweep"));
        assert_eq!(updated_text(&updated, now, &istanbul, false), "Updated 14:00 by Nightly CI sweep");
        assert_eq!(updated_text(&updated, now, &istanbul, true), "Updated 2:00 PM by Nightly CI sweep");
        assert_eq!(view(&updated, now, &istanbul, true).updated_text, "Updated 2:00 PM by Nightly CI sweep");
    }

    #[test]
    fn a_page_says_when_and_by_which_routine_it_was_updated() {
        let istanbul = FixedOffset::east_opt(3 * 3600).unwrap();
        let now = 1_796_990_400.0; // Friday, December 11, 2026, 15:00 in Istanbul
        let texts: Vec<String> = [
            (now - 30.0, Some("Nightly CI sweep")),
            (now - 6.0 * 3600.0 - 56.0 * 60.0, None),
            (now - 24.0 * 3600.0, Some("Nightly CI sweep")),
            (now - 3.0 * 86_400.0, None),
            (now - 30.0 * 86_400.0, None),
            (now - 400.0 * 86_400.0, None),
        ]
        .into_iter()
        .map(|(at, by)| updated_text(&page(at, by), now, &istanbul, false))
        .collect();
        assert_eq!(
            texts,
            [
                "Updated 14:59 by Nightly CI sweep",
                "Updated 8:04",
                "Updated yesterday by Nightly CI sweep",
                "Updated Tuesday",
                "Updated Nov 11",
                "Updated Nov 6, 2025",
            ]
        );
    }

    #[test]
    fn a_save_page_call_gives_the_page_it_saved() {
        let saved_page = page(1_796_990_000.0, None);
        let mut call = ToolCall {
            id: "t".into(),
            name: SAVE_PAGE_TOOL.into(),
            input: r#"{"slug": "ci-health", "title": "CI health", "program": "root = …"#.into(),
            output: Some(serde_json::to_string(&saved_page).unwrap()),
            status: ToolStatus::Succeeded,
            agent: None,
            decided_by: Default::default(),
            cut: true,
            exit_code: None,
        };
        assert_eq!(saved(&call), Some(saved_page));
        call.output = Some("not json".into());
        call.input = r#"{"slug": "deploys", "title": "Deploys", "description": "Every deploy this week"}"#.into();
        let from_input = saved(&call).unwrap();
        assert_eq!((from_input.slug.as_str(), from_input.description.as_str()), ("deploys", "Every deploy this week"));
        call.status = ToolStatus::Failed;
        assert_eq!(saved(&call), None);
    }
}
