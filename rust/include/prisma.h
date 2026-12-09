// The C interface of the Rust highlighter, built with the crate's c-api feature.
//
// Strings are UTF-8, given as a pointer and a length, and never NUL-terminated. A highlighter
// can be used from several threads at once; the tokens of one call belong to that caller. The
// strings in tokens and languages point into the highlighter, so it must outlive them.
#pragma once

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct prisma_highlighter prisma_highlighter;
typedef struct prisma_tokens prisma_tokens;

typedef struct prisma_str {
    const char* data;
    size_t length;
} prisma_str;

// The tokens of a text are in document order, each followed by its descendants, and those at
// any one level cover the text they are in without gaps.
typedef struct prisma_token {
    // Null data for plain text.
    prisma_str type;
    // Empty when the token has none.
    prisma_str alias;
    // Byte offset in the text, and length in bytes.
    size_t start;
    size_t length;
    // Index of the first token after this one's descendants.
    size_t end;
} prisma_token;

typedef struct prisma_language {
    // The name the grammars know it by, such as "js".
    prisma_str name;
    // The name to show, such as "JavaScript".
    prisma_str display_name;
    // Index of the language this one is an alias of, or its own.
    size_t group;
} prisma_language;

// Loads the contents of grammars.dat, which can be freed afterwards. Null if it is malformed.
prisma_highlighter* prisma_highlighter_new(const uint8_t* grammars, size_t length);
void prisma_highlighter_free(prisma_highlighter* highlighter);

// Tokenizes text as a language from the list below or "<host>-<language>", where the
// embedded-language tokens of host hold language. Text in a language with no grammar, or that is
// not UTF-8, is one plain-text token. Never null.
prisma_tokens* prisma_tokenize(const prisma_highlighter* highlighter, const char* text, size_t text_length, const char* language, size_t language_length);
size_t prisma_tokens_count(const prisma_tokens* tokens);
const prisma_token* prisma_tokens_data(const prisma_tokens* tokens);
void prisma_tokens_free(prisma_tokens* tokens);

// The languages a user can pick, each before its aliases.
size_t prisma_language_count(const prisma_highlighter* highlighter);
void prisma_language_at(const prisma_highlighter* highlighter, size_t index, prisma_language* language);

// The name to show for a language. One without a display name, or unknown, reads as itself, and
// the result then points into the argument.
prisma_str prisma_language_name(const prisma_highlighter* highlighter, const char* language, size_t length);

#ifdef __cplusplus
}
#endif
