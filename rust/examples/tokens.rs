// Writes the tokens of a text in every language, for tools/check-prism.js to compare with Prism's.
use std::fmt::Write as _;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let [_, grammars, text, output] = &args[..] else {
        eprintln!("tokens <grammars.dat> <text> <out>");
        std::process::exit(2);
    };

    let highlighter = libprisma::Highlighter::new(&std::fs::read(grammars).unwrap()).unwrap();
    let text = std::fs::read_to_string(text).unwrap().replace('\r', "");
    let mut out = String::new();

    for (index, language) in highlighter.languages().enumerate() {
        if language.group != index {
            continue;
        }

        let _ = writeln!(out, "# {}", language.name);
        for token in highlighter.tokenize(&text, language.name) {
            if let Some(syntax) = token.syntax {
                let _ = writeln!(
                    out,
                    "{} {} {}:{}",
                    syntax.name, syntax.alias, token.start, token.len
                );
            }
        }
    }

    std::fs::write(output, out).unwrap();
}
