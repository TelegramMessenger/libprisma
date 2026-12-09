// The functions declared in include/prisma.h. A panic cannot unwind out of them: an `extern "C"`
// function aborts instead.
use crate::{Highlighter, Token};
use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;
use core::ptr;

#[repr(C)]
pub struct PrismaStr {
    data: *const u8,
    length: usize,
}

impl PrismaStr {
    fn new(value: &str) -> PrismaStr {
        PrismaStr {
            data: value.as_ptr(),
            length: value.len(),
        }
    }

    const NULL: PrismaStr = PrismaStr {
        data: ptr::null(),
        length: 0,
    };
}

#[repr(C)]
pub struct PrismaToken {
    r#type: PrismaStr,
    alias: PrismaStr,
    start: usize,
    length: usize,
    end: usize,
}

#[repr(C)]
pub struct PrismaLanguage {
    name: PrismaStr,
    display_name: PrismaStr,
    group: usize,
}

pub struct PrismaTokens {
    tokens: Vec<PrismaToken>,
}

/// # Safety
/// `data` must hold `length` readable bytes, or be anything when `length` is 0.
unsafe fn bytes<'a>(data: *const u8, length: usize) -> &'a [u8] {
    if length == 0 || data.is_null() {
        &[]
    } else {
        unsafe { core::slice::from_raw_parts(data, length) }
    }
}

/// # Safety
/// `grammars` must hold `length` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn prisma_highlighter_new(
    grammars: *const u8,
    length: usize,
) -> *mut Highlighter {
    match Highlighter::new(unsafe { bytes(grammars, length) }) {
        Ok(highlighter) => Box::into_raw(Box::new(highlighter)),
        Err(_) => ptr::null_mut(),
    }
}

/// # Safety
/// `highlighter` must come from `prisma_highlighter_new`, or be null, and no tokens of it may be
/// left.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn prisma_highlighter_free(highlighter: *mut Highlighter) {
    if !highlighter.is_null() {
        drop(unsafe { Box::from_raw(highlighter) });
    }
}

/// # Safety
/// `highlighter` must be live, and `text` and `language` must hold as many readable bytes as
/// their lengths say.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn prisma_tokenize(
    highlighter: *const Highlighter,
    text: *const u8,
    text_length: usize,
    language: *const u8,
    language_length: usize,
) -> *mut PrismaTokens {
    let highlighter = unsafe { &*highlighter };
    let text = unsafe { bytes(text, text_length) };
    let language = unsafe { bytes(language, language_length) };

    // Offsets are into the bytes the caller passed, so text that is not UTF-8 cannot be
    // converted first: it is left as one text token.
    let tokens = match (core::str::from_utf8(text), core::str::from_utf8(language)) {
        (Ok(text), Ok(language)) => highlighter.tokenize(text, language),
        _ => vec![Token {
            start: 0,
            len: text.len(),
            syntax: None,
            end: 1,
        }],
    };

    let tokens = tokens
        .into_iter()
        .map(|token| PrismaToken {
            r#type: token
                .syntax
                .map_or(PrismaStr::NULL, |syntax| PrismaStr::new(syntax.name)),
            alias: token
                .syntax
                .map_or(PrismaStr::NULL, |syntax| PrismaStr::new(syntax.alias)),
            start: token.start,
            length: token.len,
            end: token.end,
        })
        .collect();

    Box::into_raw(Box::new(PrismaTokens { tokens }))
}

/// # Safety
/// `tokens` must come from `prisma_tokenize` and not be freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn prisma_tokens_count(tokens: *const PrismaTokens) -> usize {
    unsafe { &*tokens }.tokens.len()
}

/// # Safety
/// `tokens` must come from `prisma_tokenize` and not be freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn prisma_tokens_data(tokens: *const PrismaTokens) -> *const PrismaToken {
    unsafe { &*tokens }.tokens.as_ptr()
}

/// # Safety
/// `tokens` must come from `prisma_tokenize`, or be null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn prisma_tokens_free(tokens: *mut PrismaTokens) {
    if !tokens.is_null() {
        drop(unsafe { Box::from_raw(tokens) });
    }
}

/// # Safety
/// `highlighter` must be live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn prisma_language_count(highlighter: *const Highlighter) -> usize {
    unsafe { &*highlighter }.languages().len()
}

/// # Safety
/// `highlighter` must be live, `index` below `prisma_language_count` and `language` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn prisma_language_at(
    highlighter: *const Highlighter,
    index: usize,
    language: *mut PrismaLanguage,
) {
    let Some(found) = unsafe { &*highlighter }.language_at(index) else {
        return;
    };
    unsafe {
        language.write(PrismaLanguage {
            name: PrismaStr::new(found.name),
            display_name: PrismaStr::new(found.display_name),
            group: found.group,
        })
    };
}

/// # Safety
/// `highlighter` must be live and `language` hold `length` readable bytes, which must stay valid
/// as long as the result is used, since an unknown language reads as itself.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn prisma_language_name(
    highlighter: *const Highlighter,
    language: *const u8,
    length: usize,
) -> PrismaStr {
    let highlighter = unsafe { &*highlighter };
    let language = unsafe { bytes(language, length) };
    match core::str::from_utf8(language) {
        Ok(language) => PrismaStr::new(highlighter.language_name(language)),
        Err(_) => PrismaStr {
            data: language.as_ptr(),
            length: language.len(),
        },
    }
}
