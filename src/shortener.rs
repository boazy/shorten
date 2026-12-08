use crate::abbrev::{Abbreviation, Abbreviator};
use etcetera::{choose_base_strategy, BaseStrategy};
use eyre::Context;
use std::borrow::Cow;

pub struct Shortener {
    desired_max_length: usize,
    abbreviator: Abbreviator,
}

impl Shortener {
    pub fn new(desired_max_length: usize) -> eyre::Result<Shortener> {
        let base_dirs =
            choose_base_strategy().context("Failed to determine config directory")?;

        let abbrev_path = base_dirs.config_dir().join("shorten").join("abbrev.lst");
        let abbreviator = if abbrev_path.exists() {
            Abbreviator::try_from_file(&abbrev_path).context("Failed to load abbreviations")?
        } else {
            Abbreviator::default()
        };

        Self::with_abbreviator(desired_max_length, abbreviator)
    }

    pub fn with_abbreviator(
        desired_max_length: usize,
        abbreviator: Abbreviator,
    ) -> eyre::Result<Shortener> {
        Ok(Shortener {
            desired_max_length,
            abbreviator,
        })
    }

    pub fn shorten<'a>(&self, text: &'a str) -> Cow<'a, str> {
        if text.len() <= self.desired_max_length {
            return Cow::Borrowed(text);
        }

        let trimmed = text.trim();
        if trimmed.len() <= self.desired_max_length {
            return Cow::Borrowed(trimmed);
        }

        let words: Vec<EnclosedWord> = trimmed.split_whitespace().map(process_enclosed_word).collect();
        let mut abbreviated = String::with_capacity(trimmed.len());
        let mut i = 0;
        // Leftmost-longest: at each position try the longest phrase first.
        'words: while i < words.len() {
            let longest = MAX_PHRASE_WORDS.min(words.len() - i);
            for len in (1..=longest).rev() {
                if self.attempt_phrase(&mut abbreviated, trimmed, &words[i..i + len]) {
                    i += len;
                    continue 'words;
                }
            }
            abbreviated.add_with_space(words[i].raw);
            i += 1;
        }

        Cow::Owned(abbreviated)
    }

    /// Abbreviates `phrase` as written (enclosing included), then without the
    /// first word's openers and the last word's closers, which are preserved.
    fn attempt_phrase(&self, abbreviated: &mut String, text: &str, phrase: &[EnclosedWord]) -> bool {
        let (first, last) = (&phrase[0], &phrase[phrase.len() - 1]);
        // Enclosing inside a phrase ends one group and starts another: no match.
        let crosses_enclosing = phrase[..phrase.len() - 1].iter().any(|w| !w.closers.is_empty())
            || phrase[1..].iter().any(|w| !w.openers.is_empty());
        if crosses_enclosing {
            return false;
        }

        // Words are slices of `text`, so the phrase is the span between them;
        // the abbreviator normalizes the whitespace inside it.
        let start = offset_in(text, first.raw);
        let end = offset_in(text, last.raw) + last.raw.len();
        if let Some(abbrev) = self.abbreviator.abbreviate(&text[start..end]) {
            abbreviated.add_abbrev(abbrev);
            return true;
        }

        if !first.is_enclosed() && !last.is_enclosed() {
            return false;
        }
        let inner = &text[start + first.openers.len()..end - last.closers.len()];
        if inner.is_empty() {
            return false;
        }
        let Some(abbrev) = self.abbreviator.abbreviate(inner) else {
            return false;
        };
        if !abbrev.text.is_empty() {
            abbreviated.add_with_space(first.openers);
            abbreviated.add_abbrev(abbrev);
            abbreviated.push_str(last.closers);
        }
        true
    }
}

/// Longest word sequence matched against a single abbreviation.
const MAX_PHRASE_WORDS: usize = 4;

/// Byte offset of `part`, which must be a subslice of `text`.
fn offset_in(text: &str, part: &str) -> usize {
    part.as_ptr() as usize - text.as_ptr() as usize
}

trait AddWithSpace {
    fn add_with_space(&mut self, s: &str);
    fn add_abbrev(&mut self, abbrev: Abbreviation);
}

impl AddWithSpace for String {
    fn add_with_space(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }

        let is_opener = self
            .chars()
            .last()
            .is_some_and(|c| c.is_opener());

        if !is_opener && !self.is_empty() {
            self.push(' ');
        }
        self.push_str(s);
    }

    fn add_abbrev(&mut self, abbrev: Abbreviation) {
        if abbrev.text.is_empty() {
            return;
        }
        if abbrev.attach_to_previous {
            self.push_str(abbrev.text);
        } else {
            self.add_with_space(abbrev.text);
        }
    }
}

trait Enclosing {
    fn is_opener(&self) -> bool;
    fn is_closer(&self) -> bool;
}

impl Enclosing for char {
    fn is_opener(&self) -> bool {
        matches!(
            self,
            '(' | '[' | '{' | '<' | '"' | '*'
        )
    }
    fn is_closer(&self) -> bool {
        matches!(
            self,
            ')' | ']' | '}' | '>' | '"' | '*'
        )
    }
}

struct EnclosedWord<'a> {
    raw: &'a str,
    openers: &'a str,
    closers: &'a str,
}

impl EnclosedWord<'_> {
    fn is_enclosed(&self) -> bool {
        !self.openers.is_empty() || !self.closers.is_empty()
    }
}

fn process_enclosed_word(input: &str) -> EnclosedWord<'_> {
    // Enclosing characters are ASCII, so char counts equal byte lengths.
    let opener_len = input.chars().take_while(|c| c.is_opener()).count();
    // Count closers only after the openers, so a word made only of enclosing
    // characters (e.g. `*`) does not overlap them.
    let closer_len = input[opener_len..].chars().rev().take_while(|c| c.is_closer()).count();
    EnclosedWord {
        raw: input,
        openers: &input[..opener_len],
        closers: &input[input.len() - closer_len..],
    }
}

#[cfg(test)]
mod tests {
    use std::iter::zip;
    use crate::abbrev::Abbreviator;
    use crate::shortener::Shortener;

    fn shortener(rules: &str) -> Shortener {
        let abbreviator = Abbreviator::from_lines(rules.lines()).unwrap();
        Shortener::with_abbreviator(10, abbreviator).unwrap()
    }

    #[test]
    fn test_shorten() {
        let shortener = shortener(r#"
            Architecture              = arch
            Learning                  = learn
            Audience                  = audn
            Session                   = sesn
            Excellence                = excl
            Section                   = <+課
            Department                = <+部
            Weekly                    = 毎週
            Monthly                   = 毎月

            One = 1

            Meeeting =
            Rescheduled =
            [Monthly] = [M]
            [Weekly] = [W]
        "#);

        let input = vec![
            "Architecture Section Learning Session",
            "*Rescheduled* [W] MPD Architecture Excellence Group Weekly Connect",
            "[Monthly] CLSD All Hands Meeting *Rescheduled*",
            "RIAM Tech Camp (Session one)",
        ];

        let expected= vec![
            "Arch課 Learn Sesn",
            "[W] MPD Arch Excl Group 毎週 Connect",
            "[M] CLSD All Hands Meeting",
            "RIAM Tech Camp (Sesn 1)",
        ];

        for (input, expected) in zip(input, expected) {
            let shortened = shortener.shorten(input);
            assert_eq!(shortened, expected);
        }
    }

    #[test]
    fn test_phrases_up_to_four_words() {
        let shortener = shortener(r#"
            Program                   = Prg
            Working Session           = WorkSesn
            US and Tokyo              = 米日
            Big Room                  = BR
            Big Room Planning Event   = BRPE
            One Two Three Four Five   = 5
            Access Token              = AT
        "#);

        let cases = [
            ("Indigo Program | Working Session (US and Tokyo)", "Indigo Prg | WorkSesn (米日)"),
            ("Sync US  and   Tokyo", "Sync 米日"),
            ("Quarterly Big Room Planning Event", "Quarterly BRPE"),
            ("Quarterly Big Room Retro", "Quarterly BR Retro"),
            ("One Two Three Four Five", "One Two Three Four Five"),
            ("Refresh (Access Token)", "Refresh (AT)"),
            ("Refresh (US and) Tokyo", "Refresh (US and) Tokyo"),
        ];

        for (input, expected) in cases {
            assert_eq!(shortener.shorten(input), expected, "input: {input}");
        }
    }

    #[test]
    fn test_regex_does_not_swallow_phrase_context() {
        let shortener = shortener(r#"
            /Meeting$/i               = Mtg
            /^big room planning$/i    = BRP
        "#);

        let cases = [
            ("Quarterly Platform Design Meeting", "Quarterly Platform Design Mtg"),
            ("Quarterly Big Room Planning Sync", "Quarterly BRP Sync"),
        ];

        for (input, expected) in cases {
            assert_eq!(shortener.shorten(input), expected, "input: {input}");
        }
    }
}
