//! Optional dictation cleanup (`dictation_cleanup` in `settings.json`, off by
//! default). Pure: the app applies it to the final transcript before it is
//! inserted and kept in Recent.
//!
//! Two changes:
//!
//! * spoken punctuation: `comma` becomes `,` and attaches to the word before
//!   it; `new line` and `new paragraph` become line breaks,
//! * filler words (`um`, `uh`, `uhm`, `erm`) are removed.
//!
//! Matching is on whole words after trimming punctuation from each word, so
//! `commas` or `umbrella` are left alone. The bare word `period` is not
//! converted, because it is often a noun; `full stop` is the spoken form.
//! Capitalisation after a sentence end is not changed.

/// Spoken phrases that become punctuation attached to the word before them.
const PUNCTUATION: &[(&[&str], &str)] = &[
    (&["question", "mark"], "?"),
    (&["exclamation", "mark"], "!"),
    (&["full", "stop"], "."),
    (&["comma"], ","),
    (&["colon"], ":"),
    (&["semicolon"], ";"),
];

/// Spoken phrases that become a line break.
const LINE_BREAKS: &[(&[&str], &str)] =
    &[(&["new", "paragraph"], "\n\n"), (&["new", "line"], "\n")];

/// Filler words dropped from the transcript.
const FILLERS: &[&str] = &["um", "uh", "uhm", "erm"];

/// Apply spoken punctuation, line breaks and filler removal to `text`.
/// Words are joined by single spaces; existing text is otherwise unchanged.
pub fn clean(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut out = String::with_capacity(text.len());
    // Whether the next plain word gets a space before it.
    let mut space_next = false;
    let mut i = 0;
    while i < words.len() {
        if FILLERS.contains(&normalize(words[i]).as_str()) {
            i += 1;
            continue;
        }
        if let Some((len, mark)) = match_phrase(&words[i..], LINE_BREAKS) {
            // A break with nothing before it would only add a blank line.
            if !out.is_empty() {
                trim_trailing_spaces(&mut out);
                out.push_str(mark);
                space_next = false;
            }
            i += len;
            continue;
        }
        if let Some((len, mark)) = match_phrase(&words[i..], PUNCTUATION) {
            if !out.is_empty() {
                trim_trailing_spaces(&mut out);
                out.push_str(mark);
                space_next = true;
            }
            i += len;
            continue;
        }
        if space_next && !out.is_empty() {
            out.push(' ');
        }
        out.push_str(words[i]);
        space_next = true;
        i += 1;
    }
    out
}

/// Lowercase `word` with the punctuation around it removed.
fn normalize(word: &str) -> String {
    word.trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase()
}

/// The first table entry whose words start `words`, as `(words consumed, output)`.
fn match_phrase(
    words: &[&str],
    table: &[(&[&str], &'static str)],
) -> Option<(usize, &'static str)> {
    table.iter().find_map(|(phrase, mark)| {
        let matches = words.len() >= phrase.len()
            && phrase
                .iter()
                .zip(words)
                .all(|(want, word)| normalize(word) == *want);
        matches.then_some((phrase.len(), *mark))
    })
}

fn trim_trailing_spaces(out: &mut String) {
    while out.ends_with(' ') {
        out.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spoken_punctuation_attaches_to_the_word_before() {
        assert_eq!(clean("hello comma world"), "hello, world");
        assert_eq!(clean("send it full stop thanks"), "send it. thanks");
        assert_eq!(clean("are you there question mark"), "are you there?");
        assert_eq!(clean("wow exclamation mark"), "wow!");
        assert_eq!(clean("a colon b semicolon c"), "a: b; c");
    }

    #[test]
    fn new_line_and_paragraph_break_the_text() {
        assert_eq!(clean("first new line second"), "first\nsecond");
        assert_eq!(clean("first new paragraph third"), "first\n\nthird");
        // Nothing before the break: no leading newline.
        assert_eq!(clean("new line hello"), "hello");
    }

    #[test]
    fn filler_words_are_removed_on_word_boundaries() {
        assert_eq!(
            clean("um I think uh it works, erm yes"),
            "I think it works, yes"
        );
        assert_eq!(clean("the umbrella uh opens"), "the umbrella opens");
        assert_eq!(clean("Um, that is fine"), "that is fine");
    }

    #[test]
    fn partial_words_and_bare_period_are_kept() {
        assert_eq!(clean("commas and colons"), "commas and colons");
        assert_eq!(clean("a period of time"), "a period of time");
    }

    #[test]
    fn punctuation_on_the_spoken_word_is_dropped() {
        assert_eq!(clean("hello Comma. world"), "hello, world");
    }

    #[test]
    fn only_fillers_or_blank_input_gives_empty_text() {
        assert_eq!(clean(""), "");
        assert_eq!(clean("   "), "");
        assert_eq!(clean("um uh"), "");
    }

    #[test]
    fn plain_text_is_only_whitespace_normalised() {
        assert_eq!(clean("  The  quick\tbrown fox. "), "The quick brown fox.");
    }
}
