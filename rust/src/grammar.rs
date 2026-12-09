use alloc::collections::BTreeMap;
use alloc::collections::btree_map::Entry;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use regress::{Flags, Regex};

#[cfg(feature = "std")]
type Compiled = std::sync::OnceLock<Option<Regex>>;
// Two threads may both compile a pattern the first time; one result is kept.
#[cfg(not(feature = "std"))]
type Compiled = once_cell::race::OnceBox<Option<Regex>>;

pub struct Pattern {
    pub source: String,
    pub flags: Flags,
    pub lookbehind: bool,
    pub greedy: bool,
    pub alias: String,
    pub inside: Option<usize>,
    regex: Compiled,
}

impl Pattern {
    // Compiled on first use, as most of the 300 languages are never asked for. A pattern
    // regress rejects never matches.
    pub fn regex(&self) -> Option<&Regex> {
        let compile = || Regex::with_flags(&self.source, self.flags).ok();
        #[cfg(not(feature = "std"))]
        let compile = || alloc::boxed::Box::new(compile());
        self.regex.get_or_init(compile).as_ref()
    }
}

pub struct GrammarToken {
    pub name: String,
    pub patterns: Vec<usize>,
}

pub struct Grammar {
    pub tokens: Vec<GrammarToken>,
}

pub struct Language {
    pub display_name: String,
    pub grammar: usize,
}

// A language with a display name, the kind a user picks from. Aliases that are only file
// extensions have none and are left out.
pub struct Listed {
    // Index into `order`.
    pub name: usize,
    // Index into `listed` of the language this one is an alias of, or of itself.
    pub group: usize,
}

pub struct Grammars {
    pub patterns: Vec<Pattern>,
    pub grammars: Vec<Grammar>,
    pub languages: BTreeMap<String, Language>,
    // As the file lists them: the generator writes each language's own name before its aliases,
    // which is the only place that tells the two apart.
    pub order: Vec<String>,
    pub listed: Vec<Listed>,
}

struct Reader<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let slice = self.bytes.get(self.offset..self.offset.checked_add(n)?)?;
        self.offset += n;
        Some(slice)
    }

    fn u8(&mut self) -> Result<u8, String> {
        self.take(1).map(|b| b[0]).ok_or_else(|| "truncated".into())
    }

    fn u16(&mut self) -> Result<u16, String> {
        self.take(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .ok_or_else(|| "truncated".into())
    }

    fn string(&mut self) -> Result<String, String> {
        let mut length = self.u8()? as usize;
        if length >= 254 {
            let a = self.u8()? as usize;
            let b = self.u8()? as usize;
            let c = self.u8()? as usize;
            length = a | (b << 8) | (c << 16);
        }
        let bytes = self.take(length).ok_or("truncated")?;
        String::from_utf8(bytes.to_vec()).map_err(|e| e.to_string())
    }
}

// "/source/flags,alias,inside", where flags may also hold l (lookbehind) and y (greedy).
fn parse_pattern(item: &str) -> Result<Pattern, String> {
    let begin = item.find('/').ok_or("no opening slash")?;
    let end = item.rfind('/').ok_or("no closing slash")?;
    if end <= begin {
        return Err(format!("bad pattern {item}"));
    }

    let source = &item[begin + 1..end];
    let options = &item[end + 1..];
    let alias_begin = options.find(',').ok_or("no alias")?;
    let alias_end = options.rfind(',').ok_or("no inside")?;

    let alias = if alias_end > alias_begin {
        &options[alias_begin + 1..alias_end]
    } else {
        ""
    };
    let inside = &options[alias_end + 1..];
    let inside = if inside.is_empty() {
        None
    } else {
        Some(inside.parse::<usize>().map_err(|e| e.to_string())?)
    };

    let mut flags = Flags::default();
    let mut lookbehind = false;
    let mut greedy = false;

    for c in options[..alias_begin].chars() {
        match c {
            'l' => lookbehind = true,
            'y' => greedy = true,
            'i' => flags.icase = true,
            'm' => flags.multiline = true,
            's' => flags.dot_all = true,
            'u' => flags.unicode = true,
            _ => {}
        }
    }

    Ok(Pattern {
        source: source.to_string(),
        flags,
        lookbehind,
        greedy,
        alias: alias.to_string(),
        inside,
        regex: Compiled::new(),
    })
}

impl Grammars {
    pub fn load(bytes: &[u8]) -> Result<Grammars, String> {
        let mut reader = Reader { bytes, offset: 0 };

        let count = reader.u16()?;
        let mut patterns = Vec::with_capacity(count as usize);
        for _ in 0..count {
            patterns.push(parse_pattern(&reader.string()?)?);
        }

        let count = reader.u16()?;
        let mut grammars = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let keys = reader.u8()?;
            let mut tokens = Vec::with_capacity(keys as usize);
            for _ in 0..keys {
                let name = reader.string()?;
                let ids = reader.u8()?;
                let mut indices = Vec::with_capacity(ids as usize);
                for _ in 0..ids {
                    let index = reader.u16()? as usize;
                    if index >= patterns.len() {
                        return Err(format!("pattern {index} out of range"));
                    }
                    indices.push(index);
                }
                tokens.push(GrammarToken {
                    name,
                    patterns: indices,
                });
            }
            grammars.push(Grammar { tokens });
        }

        for pattern in &patterns {
            if pattern
                .inside
                .is_some_and(|inside| inside >= grammars.len())
            {
                return Err("inside grammar out of range".into());
            }
        }

        let count = reader.u16()?;
        let mut languages = BTreeMap::new();
        let mut order = Vec::new();
        for _ in 0..count {
            let name = reader.string()?;
            let display_name = reader.string()?;
            let grammar = reader.u16()? as usize;
            if grammar >= grammars.len() {
                return Err(format!("grammar {grammar} out of range"));
            }
            // The first entry for a name wins.
            if let Entry::Vacant(entry) = languages.entry(name) {
                order.push(entry.key().clone());
                entry.insert(Language {
                    display_name,
                    grammar,
                });
            }
        }

        // A name joins the group of the first one before it with the same grammar and display
        // name, which is the language it is an alias of.
        let mut listed = Vec::new();
        let mut groups = BTreeMap::new();
        for (name, key) in order.iter().enumerate() {
            let language = &languages[key];
            if language.display_name.is_empty() {
                continue;
            }
            let group = *groups
                .entry((language.grammar, language.display_name.as_str()))
                .or_insert(listed.len());
            listed.push(Listed { name, group });
        }

        Ok(Grammars {
            patterns,
            grammars,
            languages,
            order,
            listed,
        })
    }

    pub fn find(&self, name: &str) -> Option<usize> {
        self.languages.get(name).map(|language| language.grammar)
    }
}
