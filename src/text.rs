use std::fmt::Write;

/// Make untrusted text inert before rendering it in a terminal.
pub fn sanitize(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    for character in input.chars() {
        match character {
            '\n' | '\t' => output.push(character),
            '\r' => output.push_str("\\r"),
            '\u{1b}' => output.push_str("\\x1b"),
            '\u{07}' => output.push_str("\\x07"),
            character if character.is_control() || is_bidi_control(character) => {
                let _ = write!(output, "\\u{{{:04X}}}", u32::from(character));
            }
            character => output.push(character),
        }
    }
    output
}

fn is_bidi_control(character: char) -> bool {
    matches!(
        character,
        '\u{061c}'
            | '\u{200e}'
            | '\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2066}'..='\u{2069}'
    )
}

/// `noun` with an `s` unless `count` is exactly one. Regular nouns only.
pub fn plural(count: usize, noun: &str) -> String {
    if count == 1 {
        noun.to_owned()
    } else {
        format!("{noun}s")
    }
}

/// `count` followed by `noun` in the right number: `1 type`, `2 types`, `0 types`.
pub fn counted(count: usize, noun: &str) -> String {
    format!("{count} {}", plural(count, noun))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nouns_take_an_s_unless_there_is_exactly_one() {
        assert_eq!(plural(0, "type"), "types");
        assert_eq!(plural(1, "type"), "type");
        assert_eq!(plural(2, "type"), "types");
        assert_eq!(counted(0, "XR"), "0 XRs");
        assert_eq!(counted(1, "XR"), "1 XR");
        assert_eq!(counted(2, "resource kind"), "2 resource kinds");
    }

    #[test]
    fn encodes_terminal_and_bidi_controls_but_keeps_layout() {
        let input = "ok\n\t\x1b]52;c;owned\x07\r\u{202e}txt";
        let sanitized = sanitize(input);
        assert_eq!(sanitized, "ok\n\t\\x1b]52;c;owned\\x07\\r\\u{202E}txt");
        assert!(!sanitized.contains('\x1b'));
        assert!(!sanitized.contains('\x07'));
        assert!(!sanitized.contains('\r'));
        assert!(!sanitized.contains('\u{202e}'));
    }
}
