//! Personal dictionary (`dictionary` in `settings.json`): words the model
//! keeps hearing wrong, mapped to how they should be written. Pure: the app
//! applies it to the final dictated text, after the optional cleanup and
//! before the text is inserted and kept in Recent.
//!
//! ```json
//! "dictionary": { "jisu no": "Jisuno", "cube control": "kubectl" }
//! ```
//!
//! Each key is what the model writes, matched case-insensitively on whole
//! words (`jisu no` matches `Jisu no` and `jisu-no`, never `jisunot`). The
//! value replaces the match exactly as written. When two keys overlap, the
//! one with more words wins, so `new york times` beats `new york`.

use std::collections::BTreeMap;

/// A word of `text`: its byte span and its lowercase form.
struct Word {
    start: usize,
    end: usize,
    lower: String,
}

/// Words are runs of letters, digits and apostrophes; anything else
/// separates them.
fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '\'' || c == '\u{2019}'
}

fn words(text: &str) -> Vec<Word> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices() {
        match (is_word_char(c), start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                out.push(Word {
                    start: s,
                    end: i,
                    lower: text[s..i].to_lowercase(),
                });
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        out.push(Word {
            start: s,
            end: text.len(),
            lower: text[s..].to_lowercase(),
        });
    }
    out
}

/// Between two words of one phrase only spaces and hyphens may stand, so a
/// phrase never matches across a comma or a sentence end.
fn joins_phrase(gap: &str) -> bool {
    !gap.is_empty() && gap.chars().all(|c| c.is_whitespace() || c == '-')
}

/// Replace every dictionary phrase in `text` with its written form.
pub fn apply(text: &str, dictionary: &BTreeMap<String, String>) -> String {
    let mut entries: Vec<(Vec<String>, &str)> = dictionary
        .iter()
        .map(|(heard, written)| {
            let heard: Vec<String> = words(heard).into_iter().map(|w| w.lower).collect();
            (heard, written.as_str())
        })
        .filter(|(heard, _)| !heard.is_empty())
        .collect();
    if entries.is_empty() {
        return text.to_string();
    }
    // Longest phrase first, so an overlapping shorter key never wins.
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.0.len()));

    let found = words(text);
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    let mut i = 0;
    while i < found.len() {
        let hit = entries.iter().find(|(heard, _)| {
            let n = heard.len();
            i + n <= found.len()
                && heard
                    .iter()
                    .zip(&found[i..i + n])
                    .all(|(want, got)| *want == got.lower)
                && found[i..i + n]
                    .windows(2)
                    .all(|pair| joins_phrase(&text[pair[0].end..pair[1].start]))
        });
        match hit {
            Some((heard, written)) => {
                let last = &found[i + heard.len() - 1];
                out.push_str(&text[copied..found[i].start]);
                out.push_str(written);
                copied = last.end;
                i += heard.len();
            }
            None => i += 1,
        }
    }
    out.push_str(&text[copied..]);
    out
}

/// The first problem with `dictionary`, if any: a key with no words in it,
/// or an empty written form. Used by `Settings::parse`.
pub fn problem(dictionary: &BTreeMap<String, String>) -> Option<(String, &'static str)> {
    dictionary.iter().find_map(|(heard, written)| {
        if words(heard).is_empty() {
            Some((heard.clone(), "has no words to match"))
        } else if written.trim().is_empty() {
            Some((heard.clone(), "needs a word to write"))
        } else {
            None
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dict(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn replaces_whole_words_case_insensitively() {
        let d = dict(&[("jisu no", "Jisuno"), ("cube control", "kubectl")]);
        assert_eq!(
            apply("Open jisu no and run Cube Control get pods.", &d),
            "Open Jisuno and run kubectl get pods."
        );
        assert_eq!(apply("jisu-no works", &d), "Jisuno works");
    }

    #[test]
    fn leaves_partial_words_and_split_phrases_alone() {
        let d = dict(&[("ana", "Anna"), ("jisu no", "Jisuno")]);
        assert_eq!(apply("banana analysis", &d), "banana analysis");
        assert_eq!(
            apply("I said jisu. No, really", &d),
            "I said jisu. No, really"
        );
        assert_eq!(apply("ana's book", &d), "ana's book");
    }

    #[test]
    fn longer_phrases_win() {
        let d = dict(&[("new york", "NY"), ("new york times", "NYT")]);
        assert_eq!(apply("the new york times in new york", &d), "the NYT in NY");
    }

    #[test]
    fn keeps_punctuation_and_line_breaks_around_matches() {
        let d = dict(&[("sachin", "Sachin")]);
        assert_eq!(apply("hi sachin,\nthanks", &d), "hi Sachin,\nthanks");
        assert_eq!(apply("(sachin)", &d), "(Sachin)");
    }

    #[test]
    fn empty_dictionary_and_text_are_unchanged() {
        assert_eq!(apply("as is", &BTreeMap::new()), "as is");
        assert_eq!(apply("", &dict(&[("a", "b")])), "");
        assert_eq!(apply("x y", &dict(&[("  ", "b")])), "x y");
    }

    #[test]
    fn problems_name_the_key() {
        assert_eq!(problem(&dict(&[("jisu no", "Jisuno")])), None);
        assert_eq!(
            problem(&dict(&[("--", "x")])),
            Some(("--".to_string(), "has no words to match"))
        );
        assert_eq!(
            problem(&dict(&[("jisu", " ")])),
            Some(("jisu".to_string(), "needs a word to write"))
        );
    }
}
