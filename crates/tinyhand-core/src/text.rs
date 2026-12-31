#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SimpleWord {
    pub text: String,
    pub join: bool,
}

/// Joins recognized words cleanly, respecting `Word.join` and paragraph newlines
/// emitted by `tinypar`.
pub fn format_words(words: &[SimpleWord]) -> String {
    let mut out = String::new();
    for w in words {
        if w.text.is_empty() {
            continue;
        }
        let starts_with_nl = w.text.starts_with('\n');
        let ends_with_nl = out.ends_with('\n');
        if !out.is_empty() && !w.join && !starts_with_nl && !ends_with_nl {
            out.push(' ');
        }
        out.push_str(&w.text);
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_words_and_punctuation() {
        let words = vec![
            SimpleWord { text: "Hello".into(), join: false },
            SimpleWord { text: ",".into(), join: true },
            SimpleWord { text: "world!".into(), join: false },
        ];
        assert_eq!(format_words(&words), "Hello, world!");
    }

    #[test]
    fn preserves_paragraphs() {
        let words = vec![
            SimpleWord { text: "First.".into(), join: false },
            SimpleWord { text: "\n\nSecond.".into(), join: false },
        ];
        assert_eq!(format_words(&words), "First.\n\nSecond.");
    }
}
