use crate::Highlighter;
use alloc::string::String;
use alloc::vec::Vec;
use crate::grammar::Grammar;
use regress::BudgetedMatch;

// Nodes are indices into one arena per tokenize call. A node unlinked from its list stays in
// the arena until the call returns, so a stale index reads an old node, never freed memory.
pub(crate) type NodeId = u32;

#[derive(Clone, Copy)]
pub(crate) enum Kind<'h> {
    // The sentinel of a circular list; `count` is how many nodes the list holds.
    Head {
        count: usize,
    },
    Text,
    Syntax {
        name: &'h str,
        alias: &'h str,
        children: NodeId,
    },
}

#[derive(Clone, Copy)]
pub(crate) struct Node<'h> {
    pub(crate) prev: NodeId,
    pub(crate) next: NodeId,
    pub(crate) len: usize,
    pub(crate) kind: Kind<'h>,
}

pub(crate) struct Arena<'h> {
    pub(crate) nodes: Vec<Node<'h>>,
}

impl<'h> Arena<'h> {
    fn len(&self, id: NodeId) -> usize {
        self.nodes[id as usize].len
    }

    pub(crate) fn next(&self, id: NodeId) -> NodeId {
        self.nodes[id as usize].next
    }

    fn prev(&self, id: NodeId) -> NodeId {
        self.nodes[id as usize].prev
    }

    fn is_syntax(&self, id: NodeId) -> bool {
        !matches!(self.nodes[id as usize].kind, Kind::Text)
    }

    fn count(&self, head: NodeId) -> usize {
        match self.nodes[head as usize].kind {
            Kind::Head { count } => count,
            _ => 0,
        }
    }

    fn set_count(&mut self, head: NodeId, count: usize) {
        self.nodes[head as usize].kind = Kind::Head { count };
    }

    fn push(&mut self, node: Node<'h>) -> NodeId {
        self.nodes.push(node);
        (self.nodes.len() - 1) as NodeId
    }

    fn empty_list(&mut self) -> NodeId {
        let head = self.nodes.len() as NodeId;
        self.push(Node {
            prev: head,
            next: head,
            len: 0,
            kind: Kind::Head { count: 0 },
        })
    }

    fn text_list(&mut self, len: usize) -> NodeId {
        let head = self.empty_list();
        self.add_after(head, head, len, Kind::Text);
        head
    }

    fn add_after(&mut self, head: NodeId, node: NodeId, len: usize, kind: Kind<'h>) -> NodeId {
        let next = self.next(node);
        let id = self.push(Node {
            prev: node,
            next,
            len,
            kind,
        });
        self.nodes[node as usize].next = id;
        self.nodes[next as usize].prev = id;
        let count = self.count(head);
        self.set_count(head, count + 1);
        id
    }

    fn remove_range(&mut self, head: NodeId, node: NodeId, count: usize) {
        let mut item = self.next(node);
        let mut removed = 0;
        while removed < count && item != head {
            let next = self.next(item);
            self.nodes[node as usize].next = next;
            self.nodes[next as usize].prev = node;
            item = next;
            removed += 1;
        }
        let left = self.count(head) - removed;
        self.set_count(head, left);
    }
}

struct GreedySearch {
    pattern: usize,
    from: usize,
    found: bool,
    start: usize,
    length: usize,
    lookbehind: usize,
}

struct State<'h> {
    arena: Arena<'h>,
    depth: usize,
    searches_left: usize,
    backtracks_left: u64,
    searches: Vec<GreedySearch>,
    searches_from: usize,
}

struct Rematch<'h> {
    token: &'h str,
    reach: usize,
    j: usize,
}

struct Part {
    node: NodeId,
    start: usize,
}

#[derive(Clone, Copy)]
struct SliceCursor {
    list: NodeId,
    node: NodeId,
    pos: usize,
}

const NONE: NodeId = NodeId::MAX;
const EMBEDDED_LANGUAGE: &str = "embedded-language";
const EMBEDDED_LANGUAGE_NAME: &str = "embedded-language-name";
const MAX_DEPTH: usize = 32;
const SEARCHES_PER_BYTE: usize = 64;
const SEARCHES_AT_LEAST: usize = 1024;

// One search can be quadratic in the text on its own, which the count of searches does not bound.
const BACKTRACKS_PER_BYTE: u64 = 1024;
const BACKTRACKS_AT_LEAST: u64 = 1 << 20;

impl Highlighter {
    // The token tree as an arena and the head of its top-level list.
    pub(crate) fn tokenize_tree<'h>(&'h self, text: &str, language: &str) -> (Arena<'h>, NodeId) {
        let mut grammar = self.grammars.find(language);
        let mut fixed = None;

        // "<host>-<language>": the embedded-language tokens of <host> hold <language>. Every
        // dash is tried as the split, since either may have dashes of its own.
        if grammar.is_none() {
            let mut host = None;
            for (split, _) in language.match_indices('-') {
                let Some(prefix) = self.grammars.find(&language[..split]) else {
                    continue;
                };
                if let Some(suffix) = self.grammars.find(&language[split + 1..]) {
                    grammar = Some(prefix);
                    fixed = Some(suffix);
                    break;
                }
                host.get_or_insert(prefix);
            }
            grammar = grammar.or(host);
        }

        let mut state = State {
            arena: Arena { nodes: Vec::new() },
            depth: 0,
            searches_left: SEARCHES_PER_BYTE
                .saturating_mul(text.len())
                .saturating_add(SEARCHES_AT_LEAST),
            backtracks_left: BACKTRACKS_PER_BYTE
                .saturating_mul(text.len() as u64)
                .saturating_add(BACKTRACKS_AT_LEAST),
            searches: Vec::new(),
            searches_from: 0,
        };

        let root = match grammar {
            Some(grammar) => {
                let root = self.tokenize_in(&mut state, text, grammar);
                let mut named = None;
                self.highlight_embedded(&mut state, root, 0, text, fixed, &mut named);
                root
            }
            None => state.arena.text_list(text.len()),
        };

        (state.arena, root)
    }

    fn grammar(&self, index: usize) -> &Grammar {
        &self.grammars.grammars[index]
    }

    fn tokenize_in<'h>(&'h self, state: &mut State<'h>, text: &str, grammar: usize) -> NodeId {
        // Grammars may include themselves through "inside", which can recurse on one text
        // forever.
        if state.depth >= MAX_DEPTH {
            return state.arena.text_list(text.len());
        }

        state.depth += 1;
        let searches_from = state.searches_from;
        state.searches_from = state.searches.len();

        let list = state.arena.text_list(text.len());
        self.match_grammar(state, text, list, grammar, list, 0, None);

        state.searches.truncate(state.searches_from);
        state.searches_from = searches_from;
        state.depth -= 1;
        list
    }

    // The first match of a greedy pattern from `pos` on, searching the whole text so the
    // pattern sees what is before `pos`. Returns where the match starts once its lookbehind
    // group is taken off, and its length from there.
    fn match_greedy(
        &self,
        state: &mut State,
        pattern: usize,
        pos: usize,
        text: &str,
    ) -> Option<(usize, usize)> {
        let index = state.searches[state.searches_from..]
            .iter()
            .position(|search| search.pattern == pattern)
            .map(|index| index + state.searches_from);

        let (index, fresh) = match index {
            Some(index) => (index, false),
            None => {
                state.searches.push(GreedySearch {
                    pattern,
                    from: 0,
                    found: false,
                    start: 0,
                    length: 0,
                    lookbehind: 0,
                });
                (state.searches.len() - 1, true)
            }
        };

        let search = &state.searches[index];
        if fresh || pos < search.from || (search.found && pos > search.start) {
            state.searches_left = state.searches_left.saturating_sub(1);
            let result = self.search(pattern, pos, text, &mut state.backtracks_left);
            let search = &mut state.searches[index];
            search.from = pos;
            match result {
                Some((start, length, lookbehind)) => {
                    search.found = true;
                    search.start = start;
                    search.length = length;
                    search.lookbehind = lookbehind;
                }
                None => search.found = false,
            }
        }

        let search = &state.searches[index];
        if !search.found {
            return None;
        }
        Some((
            search.start + search.lookbehind,
            search.length - search.lookbehind,
        ))
    }

    // Start, length and lookbehind length of the first match at or after `pos`.
    fn search(
        &self,
        pattern_index: usize,
        pos: usize,
        text: &str,
        backtracks_left: &mut u64,
    ) -> Option<(usize, usize, usize)> {
        let pattern = &self.grammars.patterns[pattern_index];
        let regex = pattern.regex()?;
        if pos > text.len() || !text.is_char_boundary(pos) {
            return None;
        }
        // Running out reads as no match; the node loop stops before acting on anything else.
        let BudgetedMatch::Match(found) = regex.find_from_with_budget(text, pos, backtracks_left)
        else {
            return None;
        };
        let lookbehind = if pattern.lookbehind {
            found
                .group(1)
                .map_or(0, |group| group.end.saturating_sub(group.start))
        } else {
            0
        };
        let length = found.end() - found.start();
        Some((found.start(), length, lookbehind.min(length)))
    }

    #[allow(clippy::too_many_arguments)]
    fn match_grammar<'h>(
        &'h self,
        state: &mut State<'h>,
        text: &str,
        list: NodeId,
        grammar: usize,
        start_node: NodeId,
        start_pos: usize,
        mut rematch: Option<&mut Rematch<'h>>,
    ) {
        for token in &self.grammar(grammar).tokens {
            for (x, &pattern_index) in token.patterns.iter().enumerate() {
                if let Some(rematch) = &rematch {
                    if rematch.j == x && rematch.token == token.name {
                        return;
                    }
                }

                let pattern = &self.grammars.patterns[pattern_index];
                let mut pos = start_pos;
                let mut current = state.arena.next(start_node);

                'nodes: while current != list {
                    'body: {
                        if let Some(rematch) = &rematch {
                            if pos >= rematch.reach {
                                break 'nodes;
                            }
                        }

                        // Out of budget. It stops here, where no edit to the list is half done.
                        if state.searches_left == 0 || state.backtracks_left == 0 {
                            return;
                        }

                        if state.arena.count(list) > text.len() {
                            return;
                        }

                        if state.arena.is_syntax(current) {
                            break 'body;
                        }

                        let mut remove_count = 1;
                        let str_start;
                        let str_end;
                        let match_from;
                        let match_len;

                        if pattern.greedy {
                            let Some((index, length)) =
                                self.match_greedy(state, pattern_index, pos, text)
                            else {
                                break 'nodes;
                            };
                            if index >= text.len() {
                                break 'nodes;
                            }

                            let from = index;
                            let to = index + length;
                            let mut p = pos + state.arena.len(current);

                            // The node holding the match's start.
                            while from >= p {
                                current = state.arena.next(current);
                                if current == list {
                                    return;
                                }
                                p += state.arena.len(current);
                            }
                            p -= state.arena.len(current);
                            pos = p;

                            // The match starts inside a token, which cannot be.
                            if state.arena.is_syntax(current) {
                                break 'body;
                            }

                            let mut k = current;
                            while k != list && (p < to || !state.arena.is_syntax(k)) {
                                remove_count += 1;
                                p += state.arena.len(k);
                                k = state.arena.next(k);
                            }
                            remove_count -= 1;

                            str_start = pos;
                            str_end = p;
                            match_from = from - pos;
                            match_len = length;
                        } else {
                            state.searches_left = state.searches_left.saturating_sub(1);
                            let end = pos + state.arena.len(current);
                            let Some(str) = text.get(pos..end) else {
                                return;
                            };
                            let Some((start, length, lookbehind)) =
                                self.search(pattern_index, 0, str, &mut state.backtracks_left)
                            else {
                                break 'body;
                            };
                            str_start = pos;
                            str_end = end;
                            match_from = start + lookbehind;
                            match_len = length - lookbehind;
                        }

                        let str_len = str_end - str_start;
                        if match_from + match_len > str_len {
                            return;
                        }
                        let before = match_from;
                        let after = str_len - match_from - match_len;

                        let reach = pos + str_len;
                        if let Some(rematch) = rematch.as_deref_mut() {
                            if reach > rematch.reach {
                                rematch.reach = reach;
                            }
                        }

                        let mut remove_from = state.arena.prev(current);
                        if before > 0 {
                            remove_from =
                                state.arena.add_after(list, remove_from, before, Kind::Text);
                            pos += before;
                        }

                        state.arena.remove_range(list, remove_from, remove_count);

                        let match_start = str_start + match_from;
                        let Some(matched) = text.get(match_start..match_start + match_len) else {
                            return;
                        };
                        let children = match pattern.inside {
                            Some(inside) => self.tokenize_in(state, matched, inside),
                            None => state.arena.text_list(match_len),
                        };

                        current = state.arena.add_after(
                            list,
                            remove_from,
                            match_len,
                            Kind::Syntax {
                                name: &token.name,
                                alias: &pattern.alias,
                                children,
                            },
                        );

                        if after > 0 {
                            state.arena.add_after(list, current, after, Kind::Text);
                        }

                        if remove_count > 1 {
                            // At least one token was swallowed, so what was matched around it is
                            // matched again. Only a greedy pattern gets here.
                            let mut nested = Rematch {
                                token: &token.name,
                                reach,
                                j: x,
                            };
                            let prev = state.arena.prev(current);
                            self.match_grammar(
                                state,
                                text,
                                list,
                                grammar,
                                prev,
                                pos,
                                Some(&mut nested),
                            );

                            if let Some(rematch) = rematch.as_deref_mut() {
                                if nested.reach > rematch.reach {
                                    rematch.reach = nested.reach;
                                }
                            }
                        }
                    }

                    pos += state.arena.len(current);
                    current = state.arena.next(current);
                }
            }
        }
    }

    // `fixed` is the language the caller named, which wins over any the text names. Otherwise an
    // embedded-language-name token sets `named` for the parts after it, in whichever parent.
    fn highlight_embedded<'h>(
        &'h self,
        state: &mut State<'h>,
        list: NodeId,
        mut pos: usize,
        text: &str,
        fixed: Option<usize>,
        named: &mut Option<usize>,
    ) {
        let mut content = String::new();
        let mut parts = Vec::new();
        let mut language = None;

        let mut node = state.arena.next(list);
        while node != list {
            let current = state.arena.nodes[node as usize];
            if let Kind::Syntax { name, children, .. } = current.kind {
                if name == EMBEDDED_LANGUAGE_NAME {
                    if fixed.is_none() {
                        let name = text
                            .get(pos..pos + current.len)
                            .unwrap_or("")
                            .to_ascii_lowercase();
                        *named = self.grammars.find(&name);
                    }
                    self.highlight_embedded(state, children, pos, text, fixed, named);
                } else if name == EMBEDDED_LANGUAGE {
                    let grammar = fixed.or(*named);
                    if grammar != language {
                        self.highlight_parts(state, &mut parts, &mut content, language);
                        language = grammar;
                    }
                    if language.is_some() {
                        if let Some(code) = text.get(pos..pos + current.len) {
                            parts.push(Part {
                                node,
                                start: content.len(),
                            });
                            content.push_str(code);
                        }
                    }
                } else {
                    self.highlight_embedded(state, children, pos, text, fixed, named);
                }
            }
            pos += current.len;
            node = current.next;
        }

        self.highlight_parts(state, &mut parts, &mut content, language);
    }

    fn highlight_parts<'h>(
        &'h self,
        state: &mut State<'h>,
        parts: &mut Vec<Part>,
        content: &mut String,
        language: Option<usize>,
    ) {
        let Some(language) = language else {
            parts.clear();
            content.clear();
            return;
        };
        if parts.is_empty() {
            return;
        }

        let highlighted = self.tokenize_in(state, content, language);
        let mut cursors = Vec::new();

        for part in parts.iter() {
            let length = state.arena.len(part.node);
            let children = state.arena.empty_list();
            append_slice(
                &mut state.arena,
                children,
                children,
                highlighted,
                0,
                part.start,
                part.start + length,
                &mut cursors,
                0,
            );
            if let Kind::Syntax { name, alias, .. } = state.arena.nodes[part.node as usize].kind {
                state.arena.nodes[part.node as usize].kind = Kind::Syntax {
                    name,
                    alias,
                    children,
                };
            }
        }

        parts.clear();
        content.clear();
    }
}

// Appends to `out` the part of `tokens` between `from` and `to`. A token crossing either end is
// cut there. The slices of one run are taken in order, so `cursors` keeps, per depth, where the
// last one stopped: a slice costs the tokens it holds, not every token before it.
#[allow(clippy::too_many_arguments)]
fn append_slice(
    arena: &mut Arena,
    out: NodeId,
    mut tail: NodeId,
    tokens: NodeId,
    pos: usize,
    from: usize,
    to: usize,
    cursors: &mut Vec<SliceCursor>,
    depth: usize,
) -> NodeId {
    if cursors.len() == depth {
        cursors.push(SliceCursor {
            list: NONE,
            node: NONE,
            pos: 0,
        });
    }
    if cursors[depth].list != tokens {
        cursors[depth] = SliceCursor {
            list: tokens,
            node: arena.next(tokens),
            pos,
        };
    }

    let mut node = cursors[depth].node;
    let mut pos = cursors[depth].pos;

    while node != tokens && pos < to {
        let current = arena.nodes[node as usize];
        let start = pos.max(from);
        let end = (pos + current.len).min(to);

        if start < end {
            match current.kind {
                Kind::Syntax {
                    name,
                    alias,
                    children,
                } => {
                    let sliced = arena.empty_list();
                    append_slice(
                        arena,
                        sliced,
                        sliced,
                        children,
                        pos,
                        start,
                        end,
                        cursors,
                        depth + 1,
                    );
                    tail = arena.add_after(
                        out,
                        tail,
                        end - start,
                        Kind::Syntax {
                            name,
                            alias,
                            children: sliced,
                        },
                    );
                }
                _ => tail = arena.add_after(out, tail, end - start, Kind::Text),
            }
        }

        // It runs on into the next slice, which starts with it.
        if pos + current.len > to {
            break;
        }

        pos += current.len;
        node = current.next;
    }

    cursors[depth].node = node;
    cursors[depth].pos = pos;
    tail
}
