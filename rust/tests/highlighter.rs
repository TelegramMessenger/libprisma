use libprisma::{Highlighter, Token};

fn highlighter() -> Highlighter {
    let grammars = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/grammars.dat")).unwrap();
    Highlighter::new(&grammars).unwrap()
}

// Every level covers the text it is in without gaps, and `end` closes each subtree.
fn assert_tiles(tokens: &[Token], from: usize, to: usize, start: usize, len: usize) {
    let mut index = from;
    let mut pos = start;
    while index < to {
        let token = &tokens[index];
        assert_eq!(token.start, pos, "token {index}");
        assert!(token.end > index && token.end <= to, "token {index}");
        if token.end > index + 1 {
            assert!(token.syntax.is_some(), "token {index} has children");
            assert_tiles(tokens, index + 1, token.end, token.start, token.len);
        }
        pos += token.len;
        index = token.end;
    }
    assert_eq!(pos, start + len);
}

#[test]
fn tokens_cover_the_text() {
    let highlighter = highlighter();
    let text = "const s = `a${b + 1}c`; // note\n<div class=\"x\">é</div>";
    for language in ["js", "html", "markdown", "html-js", "nosuchlanguage"] {
        let tokens = highlighter.tokenize(text, language);
        assert_tiles(&tokens, 0, tokens.len(), 0, text.len());
    }
}

#[test]
fn tokens_name_their_syntax() {
    let highlighter = highlighter();
    let tokens = highlighter.tokenize("return 1;", "js");
    let keyword = tokens
        .iter()
        .find(|token| token.syntax.is_some_and(|syntax| syntax.name == "keyword"))
        .unwrap();
    assert_eq!((keyword.start, keyword.len), (0, 6));
}

#[test]
fn names_beyond_ascii() {
    let highlighter = highlighter();
    let text = "приветМир();";
    let tokens = highlighter.tokenize(text, "js");
    assert_eq!(tokens[0].syntax.unwrap().name, "function");
    assert_eq!(&text[..tokens[0].len], "приветМир");
}

#[test]
fn unknown_language_is_one_text_token() {
    let highlighter = highlighter();
    let tokens = highlighter.tokenize("return 1;", "nosuchlanguage");
    assert_eq!(
        tokens,
        [Token {
            start: 0,
            len: 9,
            syntax: None,
            end: 1
        }]
    );
}

#[test]
fn languages_come_before_their_aliases() {
    let highlighter = highlighter();
    let languages: Vec<_> = highlighter.languages().collect();
    assert!(languages.len() > 100);
    for (index, language) in languages.iter().enumerate() {
        assert!(language.group <= index);
        assert_eq!(languages[language.group].group, language.group);
        assert_eq!(
            languages[language.group].display_name,
            language.display_name
        );
    }
    let js = languages
        .iter()
        .position(|language| language.name == "javascript")
        .unwrap();
    assert!(
        languages
            .iter()
            .any(|language| language.name == "js" && language.group == js)
    );
}

#[test]
fn language_names() {
    let highlighter = highlighter();
    assert_eq!(highlighter.language_name("javascript"), "JavaScript");
    assert_eq!(
        highlighter.language_name("nosuchlanguage"),
        "nosuchlanguage"
    );
}

#[test]
fn malformed_grammars_are_an_error() {
    assert!(Highlighter::new(&[]).is_err());
    assert!(Highlighter::new(&[1, 0, 5, b'/', b'a']).is_err());
}

#[test]
fn shared_between_threads() {
    let highlighter = highlighter();
    let expected = highlighter.tokenize("fn main() { let x = 1; }", "rust");
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                for _ in 0..50 {
                    assert_eq!(
                        highlighter.tokenize("fn main() { let x = 1; }", "rust"),
                        expected
                    );
                }
            });
        }
    });
}

#[test]
fn quadratic_patterns_stop_at_the_budget() {
    let highlighter = highlighter();
    let text = "a".repeat(16384);
    let tokens = highlighter.tokenize(&text, "javascript");
    assert_eq!(
        tokens,
        [Token {
            start: 0,
            len: text.len(),
            syntax: None,
            end: 1
        }]
    );
}
