//! What an agent's shell command did with pull requests through GitHub's `gh`: opened one, or
//! merged, closed or reopened one. Quoted text, escapes, comments and heredocs are what a command
//! carries, not what it runs, so `echo "gh pr create"` opens nothing.

/// What a shell command did with pull requests.
#[derive(Debug, Default, PartialEq)]
pub struct PullRequestCommands {
    /// It ran `gh pr create`.
    pub creates: bool,
    /// The branch `gh pr create --head` named.
    pub head: Option<String>,
    /// The links of the pull requests it opened, which it printed on lines of their own.
    pub opened: Vec<OpenedPullRequest>,
    /// It merged, closed or reopened one.
    pub ended: bool,
}

#[derive(Debug, PartialEq)]
pub struct OpenedPullRequest {
    pub url: String,
    pub number: u64,
}

impl PullRequestCommands {
    pub fn any(&self) -> bool {
        self.creates || self.ended
    }
}

/// Where a piece of the script starts and ends, in characters.
type Span = (usize, usize);

const SEPARATORS: &str = ";&|(){}`\n";
/// What a command can start with before the program it runs.
const PREFIXES: &[&str] =
    &["env", "time", "nohup", "sudo", "command", "exec", "do", "then", "else", "if", "while", "!"];

/// Reads the command and what it printed.
pub fn read(command: &str, output: &str) -> PullRequestCommands {
    if !command.contains("gh") {
        return PullRequestCommands::default();
    }
    let script: Vec<char> = command.chars().collect();
    let code = code_of(&script);
    let mut found = PullRequestCommands::default();
    let (mut creates, mut lists) = (0, false);
    let mut others = String::new();
    for segment in segments(&code) {
        let words = words(&code, segment);
        let (program, arguments) = program_of(&code, &words);
        let at = |index: usize| arguments.get(index).map(|word| text(&code, *word));
        let gh = program.is_some_and(|word| text(&code, word).rsplit('/').next() == Some("gh"));
        match (gh, at(0).as_deref(), at(1).as_deref()) {
            (true, Some("pr"), Some("create")) => {
                creates += 1;
                found.head = found.head.take().or_else(|| head_of(&script, &code, &arguments));
                continue;
            }
            (true, Some("pr"), Some("merge" | "close" | "reopen")) => found.ended = true,
            (true, Some("pr"), Some("list" | "status"))
            | (true, Some("search"), Some("prs"))
            | (true, Some("api"), _) => {
                lists = true;
            }
            _ => {}
        }
        others.extend(&script[segment.0..segment.1]);
        others.push('\n');
    }
    found.creates = creates > 0;
    if !found.creates || lists {
        return found;
    }
    let mut opened: Vec<OpenedPullRequest> = Vec::new();
    for link in output.lines().filter_map(pull_request_link) {
        // One another command names, as `gh pr view 12` does, was there before.
        if !names_number(&others, link.number) && !opened.contains(&link) {
            opened.push(link);
        }
    }
    // More links than pull requests opened: something else printed some.
    if opened.len() <= creates {
        found.opened = opened;
    }
    found
}

/// The script with what it carries rather than runs written over with `_`, character for character.
fn code_of(script: &[char]) -> Vec<char> {
    let mut code = script.to_vec();
    let blank = |code: &mut Vec<char>, start: usize, end: usize| {
        for character in &mut code[start..end.min(script.len())] {
            if *character != '\n' {
                *character = '_';
            }
        }
    };
    let next = |from: usize, wanted: char| {
        script[from.min(script.len())..].iter().position(|c| *c == wanted).map(|at| from + at)
    };
    let mut heredocs: Vec<String> = Vec::new();
    let (mut index, mut word_start) = (0, true);
    while index < script.len() {
        let character = script[index];
        if character == '\n' && !heredocs.is_empty() {
            let mut line = index + 1;
            for tag in heredocs.drain(..) {
                while line < script.len() {
                    let end = next(line, '\n').unwrap_or(script.len());
                    let ends = script[line..end].iter().collect::<String>().trim() == tag;
                    blank(&mut code, line, end);
                    line = end + 1;
                    if ends {
                        break;
                    }
                }
            }
            index = line;
            word_start = true;
            continue;
        }
        let end = match character {
            '\\' => index + 2,
            '\'' => next(index + 1, '\'').map_or(script.len(), |close| close + 1),
            '"' => {
                let mut at = index + 1;
                while at < script.len() && script[at] != '"' {
                    at += if script[at] == '\\' { 2 } else { 1 };
                }
                at + 1
            }
            '#' if word_start => next(index, '\n').unwrap_or(script.len()),
            '<' if script.get(index + 1) == Some(&'<') && script.get(index + 2) != Some(&'<') => {
                let (tag, end) = heredoc_tag(script, index + 2);
                heredocs.extend(tag);
                index = end;
                word_start = false;
                continue;
            }
            _ => {
                word_start = character.is_whitespace() || SEPARATORS.contains(character);
                index += 1;
                continue;
            }
        };
        blank(&mut code, index, end);
        index = end.min(script.len());
        word_start = false;
    }
    code
}

/// The tag of the heredoc whose `<<` ends before `from`, and where its opener ends.
fn heredoc_tag(script: &[char], from: usize) -> (Option<String>, usize) {
    let mut at = from;
    if script.get(at) == Some(&'-') {
        at += 1;
    }
    while script.get(at).is_some_and(|c| *c == ' ' || *c == '\t') {
        at += 1;
    }
    let quote = script.get(at).copied().filter(|c| *c == '\'' || *c == '"');
    if quote.is_some() {
        at += 1;
    }
    let start = at;
    while script.get(at).is_some_and(|c| c.is_alphanumeric() || *c == '_') {
        at += 1;
    }
    let tag: String = script[start..at].iter().collect();
    if quote.is_some() && script.get(at) == quote.as_ref() {
        at += 1;
    }
    ((!tag.is_empty()).then_some(tag), at)
}

fn segments(code: &[char]) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut start = 0;
    for (index, character) in code.iter().enumerate() {
        if SEPARATORS.contains(*character) {
            found.push((start, index));
            start = index + 1;
        }
    }
    found.push((start, code.len()));
    found
}

fn words(code: &[char], (start, end): (usize, usize)) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut word = None;
    for (index, character) in code.iter().enumerate().take(end).skip(start) {
        match (character.is_whitespace(), word) {
            (true, Some(from)) => {
                found.push((from, index));
                word = None;
            }
            (false, None) => word = Some(index),
            _ => {}
        }
    }
    found.extend(word.map(|from| (from, end)));
    found
}

/// The program a segment runs, past assignments and wrappers, and its arguments.
fn program_of(code: &[char], words: &[Span]) -> (Option<Span>, Vec<Span>) {
    let mut index = 0;
    while let Some(word) = words.get(index) {
        let word = text(code, *word);
        let assigns = word.split_once('=').is_some_and(|(name, _)| !name.is_empty() && !name.starts_with('-'));
        if word == "timeout" {
            index += 2;
        } else if assigns || PREFIXES.contains(&word.as_str()) {
            index += 1;
        } else {
            break;
        }
    }
    (words.get(index).copied(), words.iter().skip(index + 1).copied().collect())
}

/// The branch a `gh pr create` names with `--head` or `-H`, unquoted.
fn head_of(script: &[char], code: &[char], arguments: &[(usize, usize)]) -> Option<String> {
    let unquoted = |(start, end): (usize, usize)| -> String {
        script[start..end].iter().filter(|c| **c != '\'' && **c != '"').collect()
    };
    arguments.iter().enumerate().find_map(|(index, word)| {
        let flag = text(code, *word);
        if flag == "--head" || flag == "-H" {
            return arguments.get(index + 1).map(|value| unquoted(*value));
        }
        flag.strip_prefix("--head=").map(|_| unquoted((word.0 + "--head=".len(), word.1)))
    })
}

fn text(code: &[char], (start, end): (usize, usize)) -> String {
    code[start..end].iter().collect()
}

/// A line that is only the link of a pull request: `https://<host>/<owner>/<repo>/pull/<number>`.
fn pull_request_link(line: &str) -> Option<OpenedPullRequest> {
    let url = line.trim();
    let path = url.strip_prefix("https://")?;
    let parts: Vec<&str> = path.split('/').collect();
    let [host, owner, repo, "pull", number] = parts.as_slice() else { return None };
    if [host, owner, repo].iter().any(|part| part.is_empty()) || url.contains(char::is_whitespace) {
        return None;
    }
    Some(OpenedPullRequest { url: url.to_string(), number: number.parse().ok()? })
}

/// Whether the text names the number as a word of its own, as `#12`, `/12` or `view 12` do.
fn names_number(text: &str, number: u64) -> bool {
    let number = number.to_string();
    let before = |c: char| c.is_whitespace() || "#/=(\"'".contains(c);
    let after = |c: char| c.is_whitespace() || ");&|/\"'".contains(c);
    text.match_indices(&number).any(|(at, _)| {
        text[..at].chars().next_back().is_none_or(before) && text[at + number.len()..].chars().next().is_none_or(after)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbers(found: &PullRequestCommands) -> Vec<u64> {
        found.opened.iter().map(|link| link.number).collect()
    }

    #[test]
    fn a_pull_request_opened_with_gh_is_read_from_its_link() {
        let found = read(
            "cd /work/app && GH_PROMPT_DISABLED=1 timeout 60 gh pr create --base gb10 --title 'Native worker' --body-file /tmp/pr.md",
            "Creating pull request for spark-native into gb10\n\nhttps://github.com/acme/app/pull/8\n",
        );

        assert!(found.creates && !found.ended);
        assert_eq!(numbers(&found), [8]);
        assert_eq!(found.opened[0].url, "https://github.com/acme/app/pull/8");
    }

    #[test]
    fn a_pull_request_opened_without_its_link_is_opened_all_the_same() {
        let found = read(
            "gh pr create --base gb10 --head \"spark-native\" --title 'x' --body-file /tmp/pr.md 2>&1 | tail -1",
            "! Check the status with gh event listen",
        );

        assert!(found.creates);
        assert_eq!(found.head.as_deref(), Some("spark-native"));
        assert!(found.opened.is_empty());
        assert_eq!(read("gh pr create --head=feature/a --fill", "").head.as_deref(), Some("feature/a"));
    }

    #[test]
    fn what_a_command_only_carries_opens_nothing() {
        let carried = [
            "echo \"gh pr create\"",
            "echo 'gh pr create --fill'",
            "printf 'see https://github.com/acme/app/pull/3\\n' # gh pr create",
            "cat <<'EOF' > notes.md\ngh pr create --fill\nEOF",
            "git commit -m \"$(cat <<EOF\nrun gh pr merge 3\nEOF\n)\"",
        ];

        for command in carried {
            assert!(!read(command, "https://github.com/acme/app/pull/3").any(), "{command}");
        }
    }

    #[test]
    fn links_another_command_printed_are_not_taken_for_opened() {
        // One listed beside it, or one more than were opened.
        let listed = read(
            "gh pr create --fill; gh pr list",
            "https://github.com/acme/app/pull/4\nhttps://github.com/acme/app/pull/2",
        );
        let more =
            read("gh pr create --fill", "https://github.com/acme/app/pull/4\nhttps://github.com/acme/app/pull/2");
        // One another command names, which was there before.
        let named =
            read("gh pr create --fill || gh pr view 12 --json url -q .url", "https://github.com/acme/app/pull/12");
        // One in a sentence rather than on a line of its own.
        let said = read("gh pr create --fill", "Opened https://github.com/acme/app/pull/4 for you");

        for found in [listed, more, named, said] {
            assert!(found.creates && found.opened.is_empty(), "{found:?}");
        }
    }

    #[test]
    fn merging_closing_or_reopening_with_gh_ends_a_pull_request() {
        let ending = [
            "gh pr merge 8 --squash --subject 'Native worker (#8)' --body \"\" 2>&1 | tail -2; git checkout -q --detach origin/gb10",
            "cd app; /usr/local/bin/gh pr close 3 --comment 'Superseded'",
            "if true; then gh pr reopen 3; fi",
        ];

        for command in ending {
            let found = read(command, "");
            assert!(found.ended && !found.creates, "{command}");
        }
        assert!(!read("gh pr checks 8 --watch", "").any());
        assert!(!read("git push -u origin spark-native", "").any());
    }
}
