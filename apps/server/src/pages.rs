//! A bot's pages: OpenUI programs it builds and keeps current, each `pages/<slug>.oui` in its home
//! folder, checked as `check_ui` checks a program before it is saved, and where they are kept.

use std::path::{Path, PathBuf};

use anyhow::bail;
use motile_openui::fences::{fences, is_patch};
use motile_protocol::wire::{CopiedPage, Page};
use rusqlite::{Connection, params};
use serde_json::Value;

use crate::store::Store;
use crate::ui;

const SLUG_CHARS: usize = 60;
const TITLE_CHARS: usize = 80;
const DESCRIPTION_CHARS: usize = 200;
const PROGRAM_CHARS: usize = 200_000;

/// A page as the server keeps it.
#[derive(Clone, Debug, PartialEq)]
pub struct PageRecord {
    pub bot_id: String,
    pub page: Page,
}

/// What the bot saves.
#[derive(Clone, Debug, PartialEq)]
pub struct PageDraft {
    pub slug: String,
    pub title: String,
    pub description: String,
    pub program: String,
}

pub fn folder(home: &Path) -> PathBuf {
    home.join("pages")
}

pub fn file(home: &Path, slug: &str) -> PathBuf {
    folder(home).join(format!("{slug}.oui"))
}

/// Lowercase letters, digits and single dashes between them.
pub fn check_slug(slug: &str) -> anyhow::Result<()> {
    let words = slug.split('-');
    let plain = words
        .clone()
        .all(|word| !word.is_empty() && word.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit()));
    if !plain || slug.len() > SLUG_CHARS {
        bail!("\"{slug}\" can't name a page: use lowercase letters, digits and dashes, such as \"ci-health\".");
    }
    Ok(())
}

/// The program the draft saves, merged over the page's `current` one when it is a patch, once
/// it is checked as the clients will draw it. Its errors, as `check_ui` answers them, otherwise.
pub fn program_of(draft: &PageDraft, current: Option<&str>) -> anyhow::Result<String> {
    check_slug(&draft.slug)?;
    if draft.title.trim().is_empty() || draft.title.chars().count() > TITLE_CHARS {
        bail!("A page needs a title of at most {TITLE_CHARS} characters.");
    }
    if draft.description.chars().count() > DESCRIPTION_CHARS {
        bail!("A page's description is one line of at most {DESCRIPTION_CHARS} characters.");
    }
    let program = unfenced(&draft.program);
    if program.trim().is_empty() || program.chars().count() > PROGRAM_CHARS {
        bail!("A page's program is empty or longer than {PROGRAM_CHARS} characters.");
    }
    if current.is_none() && is_patch(&program) {
        bail!("A new page needs a whole program, with a root statement.");
    }
    let checked = ui::check(&program, current);
    if !checked.valid {
        let errors = serde_json::to_string(&checked).unwrap_or_default();
        bail!("The page wasn't saved: Motile's clients can't draw its program. Fix these and save it again.\n{errors}");
    }
    Ok(match current {
        Some(current) if checked.patch => motile_openui::fences::over(Some(current), &program).0,
        _ => program,
    })
}

/// The program inside the text's first `openui-lang` fence, or the text when it has none.
fn unfenced(text: &str) -> String {
    match fences(text).into_iter().next() {
        Some(program) if text.trim_start().starts_with("```") => program,
        _ => text.to_string(),
    }
}

pub fn read_program(home: &Path, slug: &str) -> anyhow::Result<String> {
    Ok(std::fs::read_to_string(file(home, slug))?)
}

pub fn write_program(home: &Path, slug: &str, program: &str) -> anyhow::Result<()> {
    std::fs::create_dir_all(folder(home))?;
    std::fs::write(file(home, slug), program)?;
    Ok(())
}

pub fn remove_program(home: &Path, slug: &str) {
    if let Err(error) = std::fs::remove_file(file(home, slug))
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(slug, "couldn't remove a page's program: {error:#}");
    }
}

/// The latest changed first.
pub fn sorted(mut pages: Vec<Page>) -> Vec<Page> {
    pages.sort_by(|a, b| b.updated_at.total_cmp(&a.updated_at).then_with(|| a.slug.cmp(&b.slug)));
    pages
}

const PAGE_COLUMNS: &str = "id, slug, title, description, updated_at, updated_by, version";

fn page_at(row: &rusqlite::Row, first: usize) -> rusqlite::Result<Page> {
    Ok(Page {
        id: row.get(first)?,
        slug: row.get(first + 1)?,
        title: row.get(first + 2)?,
        description: row.get(first + 3)?,
        updated_at: row.get(first + 4)?,
        updated_by: row.get(first + 5)?,
        version: row.get::<_, i64>(first + 6)?.max(0) as u64,
    })
}

/// The bot's pages with the state each was left in, as a copy keeps them.
pub(crate) fn copied_pages(connection: &Connection, bot_id: &str) -> rusqlite::Result<Vec<CopiedPage>> {
    let mut statement =
        connection.prepare(&format!("SELECT state, {PAGE_COLUMNS} FROM pages WHERE bot_id = ?1 ORDER BY slug"))?;
    let pages = statement.query_map([bot_id], |row| {
        let state = row.get::<_, Option<String>>(0)?.and_then(|state| serde_json::from_str(&state).ok());
        Ok(CopiedPage { page: page_at(row, 1)?, state: state.unwrap_or_default() })
    })?;
    pages.collect()
}

impl Store {
    pub fn load_pages(&self) -> rusqlite::Result<Vec<PageRecord>> {
        let connection = self.connection();
        let mut statement = connection.prepare(&format!("SELECT bot_id, {PAGE_COLUMNS} FROM pages"))?;
        let pages = statement.query_map([], |row| Ok(PageRecord { bot_id: row.get(0)?, page: page_at(row, 1)? }))?;
        pages.collect()
    }

    /// Keeps the page, and the state it was left in unless that is new.
    pub fn save_page(&self, record: &PageRecord) -> rusqlite::Result<()> {
        Self::write_page(&self.connection(), record)
    }

    pub(crate) fn write_page(connection: &Connection, record: &PageRecord) -> rusqlite::Result<()> {
        let page = &record.page;
        connection.execute(
            "INSERT INTO pages (id, bot_id, slug, title, description, updated_at, updated_by, version)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT (id) DO UPDATE SET title = ?4, description = ?5, updated_at = ?6, updated_by = ?7,
                                            version = ?8",
            params![
                page.id,
                record.bot_id,
                page.slug,
                page.title,
                page.description,
                page.updated_at,
                page.updated_by,
                page.version as i64
            ],
        )?;
        Ok(())
    }

    pub fn delete_page(&self, page_id: &str) -> rusqlite::Result<()> {
        self.connection().execute("DELETE FROM pages WHERE id = ?1", [page_id])?;
        Ok(())
    }

    pub fn delete_pages_of(&self, bot_id: &str) -> rusqlite::Result<()> {
        self.connection().execute("DELETE FROM pages WHERE bot_id = ?1", [bot_id])?;
        Ok(())
    }

    pub fn page_state(&self, page_id: &str) -> rusqlite::Result<Value> {
        let connection = self.reader();
        let state: Option<String> = connection
            .query_row("SELECT state FROM pages WHERE id = ?1", [page_id], |row| row.get(0))
            .or_else(|error| match error {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                error => Err(error),
            })?;
        Ok(state.and_then(|state| serde_json::from_str(&state).ok()).unwrap_or_default())
    }

    pub fn set_page_state(&self, page_id: &str, state: &Value) -> rusqlite::Result<()> {
        Self::write_page_state(&self.connection(), page_id, state)
    }

    pub(crate) fn write_page_state(connection: &Connection, page_id: &str, state: &Value) -> rusqlite::Result<()> {
        connection.execute("UPDATE pages SET state = ?2 WHERE id = ?1", params![page_id, state.to_string()])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(program: &str) -> PageDraft {
        PageDraft {
            slug: "ci-health".into(),
            title: "CI health".into(),
            description: String::new(),
            program: program.into(),
        }
    }

    #[test]
    fn a_slug_is_lowercase_words_joined_by_dashes() {
        assert!(check_slug("ci-health").is_ok() && check_slug("q3").is_ok());
        for slug in ["", "CI", "ci--health", "-ci", "ci/health", "ci health", "../x"] {
            assert!(check_slug(slug).is_err(), "{slug}");
        }
    }

    #[test]
    fn a_program_is_saved_once_it_is_whole_and_a_patch_merges_over_the_page() {
        let whole = "root = Col([t])\nt = Text(\"green\")";
        assert_eq!(program_of(&draft(whole), None).unwrap(), whole);
        let fenced = format!("```openui-lang\n{whole}\n```");
        assert_eq!(program_of(&draft(&fenced), None).unwrap().trim(), whole);

        let patch = "t = Text(\"red\")";
        assert!(program_of(&draft(patch), None).is_err(), "a new page needs root");
        assert_eq!(program_of(&draft(patch), Some(whole)).unwrap(), "root = Col([t])\nt = Text(\"red\")");

        let broken = program_of(&draft("root = Col([Nope(1)])"), None).unwrap_err().to_string();
        assert!(broken.contains("Fix these") && broken.contains("Nope"), "{broken}");
    }
}
