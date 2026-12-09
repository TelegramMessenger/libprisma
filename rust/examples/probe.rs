// Compiles every pattern of a grammars.dat with regress, as the Rust engine does, and writes what
// each one matches in a corpus, in the format of tools/PatternProbe.java, so the two can be diffed.
use regress::{Flags, Regex};
use std::fmt::Write as _;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let [_, grammars, corpus, output] = &args[..] else {
        eprintln!("probe <grammars.dat> <corpus> <out>");
        std::process::exit(2);
    };

    let table = std::fs::read(grammars).unwrap();
    let corpus = std::fs::read_to_string(corpus).unwrap().replace('\r', "");
    let mut reader = Reader {
        bytes: &table,
        offset: 0,
    };
    let mut out = String::new();
    let mut failed = 0;

    let count = reader.u16();
    for index in 0..count {
        let item = reader.string();
        let (Some(begin), Some(end)) = (item.find('/'), item.rfind('/')) else {
            continue;
        };
        if end <= begin {
            continue;
        }
        let options = &item[end + 1..];
        let mut flags = Flags::default();
        for c in options[..options.find(',').unwrap_or(options.len())].chars() {
            match c {
                'i' => flags.icase = true,
                'm' => flags.multiline = true,
                's' => flags.dot_all = true,
                'u' => flags.unicode = true,
                _ => {}
            }
        }

        let regex = match Regex::with_flags(&item[begin + 1..end], flags) {
            Ok(regex) => regex,
            Err(error) => {
                failed += 1;
                if failed <= 20 {
                    eprintln!(
                        "pattern {index}: {error}\n    {:.140}",
                        &item[begin + 1..end]
                    );
                }
                continue;
            }
        };

        let _ = write!(out, "{index}");
        for found in regex.find_iter(&corpus) {
            let _ = write!(out, " {}:{}", found.start(), found.end());
        }
        out.push('\n');
    }

    std::fs::write(output, out).unwrap();
    println!("compiled {} of {count} patterns", count as usize - failed);
    if failed > 0 {
        eprintln!("{failed} patterns regress will not take.");
        std::process::exit(1);
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl Reader<'_> {
    fn u8(&mut self) -> u8 {
        let value = self.bytes.get(self.offset).copied().unwrap_or(0);
        self.offset += 1;
        value
    }

    fn u16(&mut self) -> u16 {
        u16::from(self.u8()) | (u16::from(self.u8()) << 8)
    }

    fn string(&mut self) -> String {
        let mut length = usize::from(self.u8());
        if length >= 254 {
            length = usize::from(self.u8())
                | (usize::from(self.u8()) << 8)
                | (usize::from(self.u8()) << 16);
        }
        let end = (self.offset + length).min(self.bytes.len());
        let value = String::from_utf8_lossy(&self.bytes[self.offset.min(end)..end]).into_owned();
        self.offset += length;
        value
    }
}
