//! The scripts a shell command carries, such as a heredoc or what `python -c` runs, and what
//! language each is in, so that each is coloured as its own.

use std::ops::Range;

use super::highlight;
use super::rows::language_of;

/// How deep a script inside a script is looked for.
const MAX_DEPTH: usize = 4;

/// A script as its language reads it, and where in the command each of its bytes is written.
#[derive(Clone, PartialEq, Debug)]
pub struct Script {
    pub language: String,
    pub text: String,
    pub at: Vec<usize>,
}

/// The scripts in the command, an outer one before those in it. None for a command that ends in
/// the middle of a quote or a substitution.
pub fn scripts(command: &str) -> Vec<Script> {
    let at: Vec<usize> = (0..command.len()).collect();
    within(command, &at, 0)
}

fn within(source: &str, at: &[usize], depth: usize) -> Vec<Script> {
    let mut reader = Reader { source, bytes: source.as_bytes(), at: 0, commands: Vec::new() };
    if reader.commands(false).is_none() {
        return Vec::new();
    }
    let mut found = Vec::new();
    for command in &reader.commands {
        for (language, word) in carried(command, source) {
            if word.text.trim().is_empty() {
                continue;
            }
            let script = Script { language, at: word.at.iter().map(|&index| at[index]).collect(), text: word.text };
            let nested = script.language == SHELL && depth + 1 < MAX_DEPTH;
            let inner = if nested { within(&script.text, &script.at, depth + 1) } else { Vec::new() };
            found.push(script);
            found.extend(inner);
        }
    }
    found
}

const SHELL: &str = "bash";

/// A word as the shell reads it, without its quotes and escapes.
#[derive(Clone, Default, Debug)]
struct Word {
    text: String,
    at: Vec<usize>,
}

impl Word {
    fn push(&mut self, text: &str, at: usize) {
        self.text.push_str(text);
        self.at.extend(at..at + text.len());
    }

    fn after(&self, start: usize) -> Word {
        Word { text: self.text[start..].to_string(), at: self.at[start..].to_vec() }
    }
}

#[derive(Debug)]
struct Redirect {
    operator: String,
    descriptor: Option<u32>,
    target: Word,
}

#[derive(Debug)]
struct HereDoc {
    descriptor: Option<u32>,
    delimiter: String,
    body: Range<usize>,
}

#[derive(Default, Debug)]
struct Command {
    words: Vec<Word>,
    redirects: Vec<Redirect>,
    heredocs: Vec<HereDoc>,
}

/// A heredoc whose body comes after the line that names it.
struct Pending {
    command: usize,
    descriptor: Option<u32>,
    delimiter: String,
    strips_tabs: bool,
}

struct Reader<'a> {
    source: &'a str,
    bytes: &'a [u8],
    at: usize,
    commands: Vec<Command>,
}

impl Reader<'_> {
    fn peek(&self, ahead: usize) -> u8 {
        self.bytes.get(self.at + ahead).copied().unwrap_or_default()
    }

    fn starts_with(&self, text: &str) -> bool {
        self.bytes[self.at..].starts_with(text.as_bytes())
    }

    /// Reads commands to the end, or to the `)` that closes them. `None` when that isn't there or a
    /// quote stays open.
    fn commands(&mut self, closes: bool) -> Option<()> {
        let mut command = Command::default();
        let mut pending: Vec<Pending> = Vec::new();
        // Commands in a command's words are read before it, so its place is kept from the start.
        let mut place = self.reserve();
        loop {
            match self.peek(0) {
                0 if self.at >= self.bytes.len() => {
                    self.commands[place] = command;
                    return (!closes).then_some(());
                }
                b' ' | b'\t' | b'\r' => self.at += 1,
                b'\\' if self.peek(1) == b'\n' => self.at += 2,
                b'\\' if self.starts_with("\\\r\n") => self.at += 3,
                b'#' => self.skip_line(),
                b'\n' => {
                    self.at += 1;
                    self.commands[place] = std::mem::take(&mut command);
                    for heredoc in pending.drain(..) {
                        self.read_heredoc(heredoc);
                    }
                    place = self.reserve();
                }
                b')' => {
                    self.at += 1;
                    self.commands[place] = std::mem::take(&mut command);
                    if closes {
                        return Some(());
                    }
                    place = self.reserve();
                }
                b'(' if self.peek(1) == b'(' && command.words.is_empty() => {
                    self.balanced(b'(', b')')?;
                }
                b'(' => {
                    self.at += 1;
                    self.commands(true)?;
                }
                b'&' if self.peek(1) == b'>' => self.redirect(&mut command, None)?,
                b';' | b'|' | b'&' => {
                    self.at += 1;
                    self.commands[place] = std::mem::take(&mut command);
                    place = self.reserve();
                }
                b'<' | b'>' if self.peek(1) == b'(' => {
                    self.at += 2;
                    self.commands(true)?;
                }
                b'<' if self.starts_with("<<") && !self.starts_with("<<<") => {
                    pending.push(self.heredoc(place, None)?);
                }
                b'<' | b'>' => self.redirect(&mut command, None)?,
                b'0'..=b'9' if matches!(self.peek(1), b'<' | b'>') => {
                    let descriptor = Some(u32::from(self.peek(0) - b'0'));
                    self.at += 1;
                    if self.starts_with("<<") && !self.starts_with("<<<") {
                        pending.push(self.heredoc(place, descriptor)?);
                    } else {
                        self.redirect(&mut command, descriptor)?;
                    }
                }
                _ => {
                    let word = self.word()?;
                    command.words.push(word);
                }
            }
        }
    }

    fn reserve(&mut self) -> usize {
        self.commands.push(Command::default());
        self.commands.len() - 1
    }

    fn skip_line(&mut self) {
        while self.at < self.bytes.len() && self.peek(0) != b'\n' {
            self.at += 1;
        }
    }

    fn skip_blanks(&mut self) {
        while matches!(self.peek(0), b' ' | b'\t') {
            self.at += 1;
        }
    }

    fn redirect(&mut self, command: &mut Command, descriptor: Option<u32>) -> Option<()> {
        let operators = ["&>>", "&>", "<<<", ">>", ">|", ">&", "<&", "<>", ">", "<"];
        let operator = operators.into_iter().find(|operator| self.starts_with(operator))?;
        self.at += operator.len();
        self.skip_blanks();
        let target = self.word()?;
        command.redirects.push(Redirect { operator: operator.to_string(), descriptor, target });
        Some(())
    }

    fn heredoc(&mut self, command: usize, descriptor: Option<u32>) -> Option<Pending> {
        self.at += 2;
        let strips_tabs = self.peek(0) == b'-';
        self.at += usize::from(strips_tabs);
        self.skip_blanks();
        let delimiter = self.word()?.text;
        (!delimiter.is_empty()).then_some(Pending { command, descriptor, delimiter, strips_tabs })
    }

    fn read_heredoc(&mut self, heredoc: Pending) {
        let start = self.at;
        let mut end = self.bytes.len();
        while self.at < self.bytes.len() {
            let from = self.at;
            let to = self.source[from..].find('\n').map_or(self.bytes.len(), |index| from + index);
            self.at = (to + 1).min(self.bytes.len());
            let line = self.source[from..to].trim_end_matches('\r');
            let line = if heredoc.strips_tabs { line.trim_start_matches('\t') } else { line };
            if line == heredoc.delimiter {
                end = from;
                break;
            }
        }
        let Pending { command, descriptor, delimiter, .. } = heredoc;
        self.commands[command].heredocs.push(HereDoc { descriptor, delimiter, body: start..end });
    }

    /// Moves past what the bracket here opens.
    fn balanced(&mut self, opens: u8, closes: u8) -> Option<()> {
        let mut depth = 0usize;
        while self.at < self.bytes.len() {
            let byte = self.peek(0);
            self.at += 1;
            if byte == b'\\' {
                self.at += 1;
            } else if byte == opens {
                depth += 1;
            } else if byte == closes {
                depth -= 1;
                if depth == 0 {
                    return Some(());
                }
            }
        }
        None
    }

    fn word(&mut self) -> Option<Word> {
        let mut word = Word::default();
        while self.at < self.bytes.len() {
            match self.peek(0) {
                b' ' | b'\t' | b'\r' | b'\n' | b';' | b'|' | b'&' | b'(' | b')' | b'<' | b'>' => break,
                b'\\' if self.peek(1) == b'\n' => self.at += 2,
                b'\\' => {
                    self.at += 1;
                    self.take(&mut word);
                }
                b'\'' => {
                    let start = self.at + 1;
                    let end = start + self.source[start..].find('\'')?;
                    word.push(&self.source[start..end], start);
                    self.at = end + 1;
                }
                b'"' => self.double_quoted(&mut word)?,
                b'$' if self.peek(1) == b'\'' => self.at += 1,
                b'$' | b'`' => self.expansion(&mut word)?,
                _ => self.take(&mut word),
            }
        }
        Some(word)
    }

    /// Takes the character here as it is.
    fn take(&mut self, word: &mut Word) {
        let Some(character) = self.source[self.at..].chars().next() else { return };
        word.push(&self.source[self.at..self.at + character.len_utf8()], self.at);
        self.at += character.len_utf8();
    }

    fn double_quoted(&mut self, word: &mut Word) -> Option<()> {
        self.at += 1;
        while self.at < self.bytes.len() {
            match self.peek(0) {
                b'"' => {
                    self.at += 1;
                    return Some(());
                }
                b'\\' if self.peek(1) == b'\n' => self.at += 2,
                b'\\' if matches!(self.peek(1), b'$' | b'`' | b'"' | b'\\') => {
                    self.at += 1;
                    self.take(word);
                }
                b'$' | b'`' => self.expansion(word)?,
                _ => self.take(word),
            }
        }
        None
    }

    /// Takes a `$name`, a `${…}` or a substitution as it is written, and reads the commands of one.
    fn expansion(&mut self, word: &mut Word) -> Option<()> {
        let start = self.at;
        if self.starts_with("$((") {
            self.at += 1;
            self.balanced(b'(', b')')?;
        } else if self.starts_with("$(") {
            self.at += 2;
            self.commands(true)?;
        } else if self.starts_with("${") {
            self.at += 1;
            self.balanced(b'{', b'}')?;
        } else if self.peek(0) == b'`' {
            self.at += 2 + self.source[start + 1..].find('`')?;
        } else {
            self.at += 1;
        }
        word.push(&self.source[start..self.at], start);
        Some(())
    }
}

/// How a program is given a script on its command line.
struct Interpreter {
    language: &'static str,
    /// The options the next argument of which is a script.
    inline: &'static [&'static str],
    /// The letters that can stand before an inline option's in one argument, as in `-uc`.
    bundles: &'static str,
    /// The options that take the next argument.
    values: &'static [&'static str],
    stdin: Stdin,
}

#[derive(Clone, Copy, PartialEq)]
enum Stdin {
    /// A script, unless a file is named.
    Script,
    /// A script, whatever else is named: a database.
    Always,
    /// What a script reads.
    Data,
}

fn interpreter(program: &str) -> Option<Interpreter> {
    let sql = |inline, values| Interpreter { language: "sql", inline, bundles: "", values, stdin: Stdin::Always };
    let versioned = program.strip_prefix("python").or_else(|| program.strip_prefix("pypy"));
    if versioned.is_some_and(|version| version.chars().all(|part| part.is_ascii_digit() || part == '.')) {
        return Some(Interpreter {
            language: "python",
            inline: &["-c"],
            bundles: "bBdEiIOPqRsStuvx",
            values: &["-W", "-X"],
            stdin: Stdin::Script,
        });
    }
    Some(match program {
        "node" => Interpreter {
            language: "javascript",
            inline: &["-e", "--eval", "-p", "--print"],
            bundles: "p",
            values: &["-r", "--require", "--import", "--loader", "-C", "--conditions", "--input-type", "--env-file"],
            stdin: Stdin::Script,
        },
        "bun" => Interpreter {
            language: "typescript",
            inline: &["-e", "--eval", "-p", "--print"],
            bundles: "",
            values: &["-r", "--preload", "--cwd", "--env-file", "-c", "--config", "-d", "--define", "-l", "--loader"],
            stdin: Stdin::Data,
        },
        "deno" => {
            Interpreter { language: "typescript", inline: &["eval"], bundles: "", values: &[], stdin: Stdin::Data }
        }
        "ruby" => Interpreter {
            language: "ruby",
            inline: &["-e"],
            bundles: "acdlnpsSUvwy",
            values: &["-r", "-I", "-C", "-E"],
            stdin: Stdin::Script,
        },
        "perl" => Interpreter {
            language: "perl",
            inline: &["-e", "-E"],
            bundles: "0123456789acdfglnpsStTuUwWX",
            values: &["-I"],
            stdin: Stdin::Script,
        },
        "php" => {
            Interpreter { language: "php", inline: &["-r"], bundles: "", values: &["-d", "-c"], stdin: Stdin::Script }
        }
        "osascript" => Interpreter {
            language: "applescript",
            inline: &["-e"],
            bundles: "",
            values: &["-l", "-s"],
            stdin: Stdin::Script,
        },
        "pwsh" | "powershell" => Interpreter {
            language: "powershell",
            inline: &["-command", "-c"],
            bundles: "",
            values: &["-executionpolicy", "-ep", "-ex", "-workingdirectory", "-wd", "-version"],
            stdin: Stdin::Data,
        },
        "psql" => Interpreter {
            bundles: "aAbeEHlnqsStwWxXz01",
            ..sql(&["-c", "--command"], &["-d", "-h", "-p", "-U", "-v", "-f", "--dbname", "--host", "--username"])
        },
        "mysql" | "mariadb" => Interpreter {
            bundles: "ABNrstvEH",
            ..sql(&["-e", "--execute"], &["-D", "-h", "-P", "-u", "--host", "--user", "--database"])
        },
        "sqlite3" => sql(&["-cmd"], &["-separator", "-newline", "-nullvalue", "-init"]),
        "duckdb" => sql(&["-c", "-cmd", "-s"], &["-f", "-init", "-separator", "-newline", "-nullvalue"]),
        _ => return None,
    })
}

const SHELLS: [&str; 6] = ["bash", "sh", "zsh", "dash", "ksh", "fish"];
/// The programs that run the command after them.
const WRAPPERS: [&str; 16] = [
    "sudo",
    "env",
    "time",
    "nohup",
    "timeout",
    "gtimeout",
    "nice",
    "command",
    "exec",
    "arch",
    "xargs",
    "stdbuf",
    "caffeinate",
    "uv",
    "poetry",
    "npx",
];
const KEYWORDS: [&str; 10] = ["if", "then", "else", "elif", "do", "while", "until", "!", "{", "coproc"];

fn program_name(word: &Word) -> String {
    let name = word.text.rsplit(['/', '\\']).next().unwrap_or_default().to_lowercase();
    name.strip_suffix(".exe").unwrap_or(&name).to_string()
}

fn is_assignment(word: &str) -> bool {
    let Some((name, _)) = word.split_once('=') else { return false };
    let letters = |letter: char| letter.is_ascii_alphanumeric() || letter == '_';
    !name.is_empty() && !name.starts_with(|first: char| first.is_ascii_digit()) && name.chars().all(letters)
}

/// The program the command runs in the end, and its arguments.
fn program(command: &Command) -> Option<(String, &[Word])> {
    let words = &command.words;
    let start = words.iter().position(|word| !KEYWORDS.contains(&word.text.as_str()) && !is_assignment(&word.text))?;
    let name = program_name(&words[start]);
    if !WRAPPERS.contains(&name.as_str()) {
        return Some((name, &words[start + 1..]));
    }
    let known = |name: &str| SHELLS.contains(&name) || interpreter(name).is_some() || matches!(name, "cat" | "tee");
    let wrapped = (start + 1..words.len()).find(|&index| known(&program_name(&words[index])))?;
    Some((program_name(&words[wrapped]), &words[wrapped + 1..]))
}

/// The scripts the command itself carries, each with its language.
fn carried(command: &Command, source: &str) -> Vec<(String, Word)> {
    let Some((name, args)) = program(command) else { return Vec::new() };
    let (language, inline, reads) = if SHELLS.contains(&name.as_str()) {
        let (script, reads) = shell_script(args);
        (Some(SHELL), script.into_iter().collect(), reads)
    } else if let Some(interpreter) = interpreter(&name) {
        let (scripts, reads) = interpreted(&name, &interpreter, args);
        (Some(interpreter.language), scripts, reads)
    } else {
        (None, Vec::new(), false)
    };
    let mut found: Vec<(String, Word)> = language
        .into_iter()
        .flat_map(|language| inline.iter().map(move |word| (language.to_string(), word.clone())))
        .collect();
    let stdin = language.filter(|_| reads).map(String::from);
    let to_stdin = |descriptor: Option<u32>| descriptor.is_none_or(|descriptor| descriptor == 0);
    for redirect in command.redirects.iter().filter(|redirect| redirect.operator == "<<<") {
        found.extend(
            stdin.clone().filter(|_| to_stdin(redirect.descriptor)).map(|stdin| (stdin, redirect.target.clone())),
        );
    }
    for heredoc in &command.heredocs {
        let read = stdin.clone().or_else(|| written(&name, command, args)).filter(|_| to_stdin(heredoc.descriptor));
        let Some(language) = read.or_else(|| named(&heredoc.delimiter)) else { continue };
        let mut body = Word::default();
        body.push(&source[heredoc.body.clone()], heredoc.body.start);
        found.push((language, body));
    }
    found
}

/// The script of a shell's `-c`, and whether the shell reads one from its input.
fn shell_script(args: &[Word]) -> (Option<Word>, bool) {
    let mut index = 0;
    while let Some(arg) = args.get(index) {
        let option = arg.text.as_str();
        if option == "-" || option == "-s" {
            return (None, true);
        }
        if !option.starts_with(['-', '+']) {
            return (None, false);
        }
        if option.starts_with('-') && !option.starts_with("--") && option.contains('c') {
            // The names of what `-o` in the same argument sets come first, as in `-euo pipefail -c`.
            return (args.get(index + 1).cloned(), false);
        }
        index += if option.ends_with('o') && !option.starts_with("--") { 2 } else { 1 };
    }
    (None, true)
}

/// The scripts in an interpreter's arguments, and whether it reads one from its input.
fn interpreted(name: &str, interpreter: &Interpreter, args: &[Word]) -> (Vec<Word>, bool) {
    let mut scripts = Vec::new();
    let mut named = 0;
    let mut index = 0;
    while let Some(arg) = args.get(index) {
        index += 1;
        let written = if interpreter.language == "powershell" { arg.text.to_lowercase() } else { arg.text.clone() };
        if interpreter.inline.contains(&written.as_str()) || bundled(interpreter, &written) {
            scripts.extend(args.get(index).cloned());
            index += 1;
            if interpreter.stdin != Stdin::Always && !matches!(interpreter.language, "ruby" | "perl" | "applescript") {
                return (scripts, false);
            }
            continue;
        }
        if let Some((option, _)) = written.split_once('=').filter(|(option, _)| option.starts_with("--")) {
            if interpreter.inline.contains(&option) {
                scripts.push(arg.after(option.len() + 1));
            }
            continue;
        }
        if interpreter.values.contains(&written.as_str()) {
            index += 1;
            continue;
        }
        if written.starts_with('-') && written != "-" {
            // `python -m` and `pwsh -File` run something else.
            if matches!((interpreter.language, written.as_str()), ("python", "-m") | ("powershell", "-file" | "-f")) {
                return (scripts, false);
            }
            continue;
        }
        if interpreter.stdin == Stdin::Always {
            // The first argument of these is a database, and what follows runs in it.
            named += 1;
            if named > 1 && matches!(name, "sqlite3" | "duckdb") {
                scripts.push(arg.clone());
            }
            continue;
        }
        return (scripts, written == "-" && interpreter.stdin == Stdin::Script);
    }
    let reads = match interpreter.stdin {
        Stdin::Always => true,
        Stdin::Script => scripts.is_empty(),
        Stdin::Data => false,
    };
    (scripts, reads)
}

/// Whether the argument ends in an inline option after others, as `-uc` and `-lane` do.
fn bundled(interpreter: &Interpreter, arg: &str) -> bool {
    let Some(letters) = arg.strip_prefix('-').filter(|letters| letters.len() > 1 && !letters.starts_with('-')) else {
        return false;
    };
    let Some((last, before)) = letters.char_indices().next_back().map(|(at, last)| (last, &letters[..at])) else {
        return false;
    };
    let inline = interpreter.inline.iter().any(|option| option.strip_prefix('-') == Some(last.to_string().as_str()));
    inline && !before.is_empty() && before.chars().all(|letter| interpreter.bundles.contains(letter))
}

/// The language of the file the command writes its input to.
fn written(name: &str, command: &Command, args: &[Word]) -> Option<String> {
    let path = match name {
        "cat" => command
            .redirects
            .iter()
            .rfind(|redirect| {
                let writes = matches!(redirect.operator.as_str(), ">" | ">>" | ">|" | "&>" | "&>>");
                writes && redirect.descriptor.is_none_or(|descriptor| descriptor == 1)
            })
            .map(|redirect| redirect.target.text.as_str()),
        "tee" => args.iter().map(|arg| arg.text.as_str()).find(|arg| !arg.starts_with('-')),
        _ => None,
    };
    path.map(language_of).filter(|language| highlight::is_known(language))
}

/// The language a heredoc's delimiter names: `<<'PY'`.
fn named(delimiter: &str) -> Option<String> {
    let language = match delimiter.to_lowercase().as_str() {
        "py" | "python" => "python",
        "js" | "javascript" => "javascript",
        "ts" | "typescript" => "typescript",
        "rb" | "ruby" => "ruby",
        "rs" | "rust" => "rust",
        "sh" | "bash" | "shell" => SHELL,
        "yml" | "yaml" => "yaml",
        "md" | "markdown" => "markdown",
        "diff" | "patch" => "diff",
        named @ ("sql" | "json" | "toml" | "html" | "css" | "xml" | "swift") => return Some(named.to_string()),
        _ => return None,
    };
    Some(language.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(command: &str) -> Vec<(String, String)> {
        let found = scripts(command);
        for script in &found {
            let same = script.text.bytes().zip(&script.at).all(|(byte, &at)| command.as_bytes()[at] == byte);
            assert!(same, "each byte is where it says in {command}");
        }
        found.into_iter().map(|script| (script.language, script.text)).collect()
    }

    fn one(language: &str, text: &str) -> Vec<(String, String)> {
        vec![(language.to_string(), text.to_string())]
    }

    #[test]
    fn a_heredoc_is_in_the_language_of_what_reads_it_or_the_file_it_is_written_to() {
        for (command, language) in [
            ("cd /a/b; cat > src/highlights.rs <<'E'\nbody\nE\ncargo check", "rs"),
            ("cat <<EOF >> a.toml\nbody\nEOF", "toml"),
            ("sudo tee -a /etc/x.yaml <<EOF > /dev/null\nbody\nEOF", "yaml"),
            ("python3 - <<'PY'\nbody\nPY", "python"),
            ("cd a && python3 -I - x.json <<'EOF' | head\nbody\nEOF", "python"),
            ("node <<EOF\nbody\nEOF", "javascript"),
            ("psql -U me db <<EOF\nbody\nEOF", "sql"),
            ("kubectl apply -f - <<-YAML\nbody\n\tYAML", "yaml"),
            ("bash -s <<EOF\nbody\nEOF", "bash"),
        ] {
            assert_eq!(found(command), one(language, "body\n"), "{command}");
        }
        assert_eq!(found("python3 build.py <<EOF\ndata\nEOF"), [], "a script's input is no script");
        assert_eq!(found("cat <<EOF\njust text\nEOF"), []);
    }

    #[test]
    fn the_scripts_of_interpreters_are_found_through_wrappers_and_substitutions() {
        for (command, language, script) in [
            ("python3 -c 'print(1)'", "python", "print(1)"),
            ("python3 -uc 'print(1)' arg", "python", "print(1)"),
            ("env A=1 sudo -u bob python3 -c 'print(1)'", "python", "print(1)"),
            ("timeout 30 node --eval \"f(\\\"a\\\")\"", "javascript", "f(\"a\")"),
            ("perl -pe 's/a/b/' file", "perl", "s/a/b/"),
            ("sqlite3 -readonly app.db 'select 1'", "sql", "select 1"),
            ("psql -h host -Atc 'select 1' db", "sql", "select 1"),
            ("X=$(python3 -c 'print(1)')", "python", "print(1)"),
            ("echo \"now $(ruby -e 'puts 1')\"", "ruby", "puts 1"),
            ("if true; then deno eval 'f()'; fi", "typescript", "f()"),
            ("diff <(python3 -c 'print(1)') b", "python", "print(1)"),
            ("bash -euo pipefail -c 'echo hi'", "bash", "echo hi"),
            ("pwsh -NoProfile -Command 'Get-Date'", "powershell", "Get-Date"),
        ] {
            assert_eq!(found(command), one(language, script), "{command}");
        }
    }

    #[test]
    fn a_script_in_a_shell_in_a_command_is_found_where_it_is_written() {
        let nested = found(r#"bash -lc "python3 -c 'print(\"é\")'""#);
        let expected = [("bash", "python3 -c 'print(\"é\")'"), ("python", "print(\"é\")")];
        assert_eq!(nested, expected.map(|(language, text)| (language.to_string(), text.to_string())));
    }

    #[test]
    fn plain_commands_and_ones_that_dont_read_have_no_scripts() {
        for command in [
            "rg -n \"foo\" src && git status",
            "python3 build.py -c x",
            "python3 -m http.server",
            "bun run dev -p 3000",
            "echo $((1 << 2)); (( x = 1 << 3 ))",
            "echo 'it",
            "echo $(python3 -c 'print(1)'",
            "git commit -m \"$(cat <<'EOF'\nIt's done (almost\nEOF\n)\"",
            "",
        ] {
            assert_eq!(found(command), [], "{command}");
        }
        let after = "git commit -m \"$(cat <<'EOF'\nIt's (\nEOF\n)\" && node -e 'f()'";
        assert_eq!(found(after), one("javascript", "f()"));
    }
}
