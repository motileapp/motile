//! What a command printed, as a terminal would show it: its colours and styles read from the
//! escape sequences, which go, and a line that was printed over as it was last.

use motile_protocol::terminal::{BOLD, DIM, INVERSE, ITALIC, RGB, STRIKETHROUGH, UNDERLINE};

/// Text and its styles: `[start, length, foreground, background, style]` each, in UTF-16 units.
/// A colour is one more than the terminal's (`terminal::Run`), 0 for the text's own, and the style is
/// the terminal's bits.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Printed {
    pub text: String,
    pub styles: Vec<u32>,
}

#[derive(Clone, Copy, PartialEq, Default)]
struct Style {
    foreground: u32,
    background: u32,
    bits: u8,
}

pub fn read(output: &str) -> Printed {
    if !output.contains(['\u{1b}', '\r', '\u{8}']) {
        return Printed { text: output.to_string(), styles: Vec::new() };
    }
    let mut style = Style::default();
    let mut lines: Vec<Vec<(char, Style)>> = vec![Vec::new()];
    let mut column = 0;
    let mut rest = output.chars().peekable();
    while let Some(character) = rest.next() {
        match character {
            '\u{1b}' => match rest.next() {
                Some('[') => {
                    let mut parameters = String::new();
                    let last = loop {
                        match rest.next() {
                            Some(last @ '\u{40}'..='\u{7e}') => break last,
                            Some(parameter) => parameters.push(parameter),
                            None => break ' ',
                        }
                    };
                    match last {
                        'm' => restyle(&mut style, &parameters),
                        // Clears the line from here, as a progress bar does before it prints again.
                        'K' => {
                            let line = lines.last_mut().expect("a line");
                            match parameters.as_str() {
                                "" | "0" => line.truncate(column),
                                "2" => line.clear(),
                                _ => {}
                            }
                        }
                        _ => {}
                    }
                }
                // A title or a link, which ends with a bell or `ESC \`.
                Some(']' | 'P' | '_' | '^' | 'X') => {
                    while let Some(character) = rest.next() {
                        if character == '\u{7}' || character == '\u{1b}' {
                            rest.next_if(|_| character == '\u{1b}');
                            break;
                        }
                    }
                }
                Some('(' | ')' | '#' | '%' | ' ') => {
                    rest.next();
                }
                _ => {}
            },
            '\r' if rest.peek() == Some(&'\n') => {}
            '\r' => column = 0,
            '\u{8}' => column = column.saturating_sub(1),
            '\n' => {
                lines.push(Vec::new());
                column = 0;
            }
            '\0'..='\u{1f}' if character != '\t' => {}
            _ => {
                let line = lines.last_mut().expect("a line");
                while line.len() < column {
                    line.push((' ', Style::default()));
                }
                match line.get_mut(column) {
                    Some(cell) => *cell = (character, style),
                    None => line.push((character, style)),
                }
                column += 1;
            }
        }
    }
    write(&lines)
}

fn write(lines: &[Vec<(char, Style)>]) -> Printed {
    let mut printed = Printed::default();
    let mut at = 0;
    for (index, line) in lines.iter().enumerate() {
        if index > 0 {
            printed.text.push('\n');
            at += 1;
        }
        for &(character, style) in line {
            printed.text.push(character);
            let length = character.len_utf16() as u32;
            let Style { foreground, background, bits } = style;
            let same = [foreground, background, u32::from(bits)];
            match printed.styles.as_mut_slice() {
                [.., start, count, a, b, c] if *start + *count == at && [*a, *b, *c] == same => *count += length,
                _ if style != Style::default() => {
                    printed.styles.extend([at, length]);
                    printed.styles.extend(same);
                }
                _ => {}
            }
            at += length;
        }
    }
    printed
}

/// Applies the parameters of an `ESC [ … m`.
fn restyle(style: &mut Style, parameters: &str) {
    let mut codes = parameters.split([';', ':']).map(|code| code.parse::<u32>().unwrap_or(0));
    while let Some(code) = codes.next() {
        match code {
            0 => *style = Style::default(),
            1 => style.bits |= BOLD,
            2 => style.bits |= DIM,
            3 => style.bits |= ITALIC,
            4 => style.bits |= UNDERLINE,
            7 => style.bits |= INVERSE,
            9 => style.bits |= STRIKETHROUGH,
            22 => style.bits &= !(BOLD | DIM),
            23 => style.bits &= !ITALIC,
            24 => style.bits &= !UNDERLINE,
            27 => style.bits &= !INVERSE,
            29 => style.bits &= !STRIKETHROUGH,
            30..=37 => style.foreground = code - 30 + 1,
            38 => style.foreground = extended(&mut codes).unwrap_or(style.foreground),
            39 => style.foreground = 0,
            40..=47 => style.background = code - 40 + 1,
            48 => style.background = extended(&mut codes).unwrap_or(style.background),
            49 => style.background = 0,
            90..=97 => style.foreground = code - 90 + 8 + 1,
            100..=107 => style.background = code - 100 + 8 + 1,
            _ => {}
        }
    }
}

/// One of the 256 colours, or one of its own.
fn extended(codes: &mut impl Iterator<Item = u32>) -> Option<u32> {
    match codes.next()? {
        5 => Some(codes.next()?.min(255) + 1),
        2 => {
            let mut part = || codes.next().map(|part| part.min(255));
            let (red, green, blue) = (part()?, part()?, part()?);
            Some(RGB + (red << 16 | green << 8 | blue) + 1)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn printed(text: &str, styles: &[u32]) -> Printed {
        Printed { text: text.to_string(), styles: styles.to_vec() }
    }

    #[test]
    fn colours_and_styles_come_off_the_text() {
        let coloured = "\u{1b}[1;32mok\u{1b}[0m é\u{1b}[38;5;208mx\u{1b}[39m\u{1b}[48;2;1;2;3my\u{1b}[m";
        let own = RGB + 0x010203 + 1;
        assert_eq!(read(coloured), printed("ok éxy", &[0, 2, 3, 0, u32::from(BOLD), 4, 1, 209, 0, 0, 5, 1, 0, own, 0]));
        assert_eq!(read("plain\ntext"), printed("plain\ntext", &[]));
    }

    #[test]
    fn a_line_printed_over_shows_as_it_was_last() {
        assert_eq!(read("10%\r50%\r100%\ndone\r\nend"), printed("100%\ndone\nend", &[]));
        assert_eq!(read("downloading\r\u{1b}[Kdone"), printed("done", &[]));
        assert_eq!(read("ab\u{8}c"), printed("ac", &[]));
    }

    #[test]
    fn other_sequences_are_left_out() {
        let linked = "\u{1b}]8;;https://a.b\u{1b}\\link\u{1b}]8;;\u{7}\u{1b}[2J\u{1b}(B!";
        assert_eq!(read(linked), printed("link!", &[]));
        assert_eq!(read("cut \u{1b}[3"), printed("cut ", &[]));
    }
}
