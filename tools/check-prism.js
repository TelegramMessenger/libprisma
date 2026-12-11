// Compares what the Rust engine highlights, as rust/examples/tokens.rs writes it, with what
// Prism itself does with the same text. The engine reads Prism's patterns untouched, so the two
// have to agree on every token.
const fs = require('fs')
const { load } = require('../generate.js')

// Prism counts UTF-16 units and the engine counts bytes. A text must have no astral characters:
// Prism reads each as two, and can end a token between them.
function dump(text, grammar) {
    const lines = []
    let position = 0

    const walk = tokens => {
        for (const token of Array.isArray(tokens) ? tokens : [tokens]) {
            if (typeof token === 'string') {
                position += Buffer.byteLength(token)
                continue
            }

            const line = lines.push('') - 1
            const start = position
            walk(token.content)

            // grammars.dat keeps the first alias of a pattern
            const alias = [].concat(token.alias || [])[0] || ''
            lines[line] = `${token.type} ${alias} ${start}:${position - start}`
        }
    }

    walk(Prism.tokenize(text, grammar))
    return lines
}

// The engine highlights the code in a diff by the names of its files, which Prism does not.
const SKIPPED = ['diff']

async function main() {
    const [textPath, tokensPath] = process.argv.slice(2)
    const text = fs.readFileSync(textPath, 'utf8').replaceAll('\r', '')
    const languages = fs.readFileSync(tokensPath, 'utf8').split(/^# /m).slice(1)
        .filter(language => !SKIPPED.includes(language.split(/\s/)[0]))

    await load()

    let wrong = 0
    for (const language of languages) {
        const [name, ...found] = language.trimEnd().split('\n')
        const expected = dump(text, Prism.languages[name])

        const line = expected.findIndex((value, index) => value !== found[index])
        if (line >= 0 || expected.length !== found.length) {
            const at = line >= 0 ? line : expected.length
            console.log(`${name}: Prism has "${expected[at] || 'no more'}", the Rust engine "${found[at] || 'no more'}"`)
            wrong++
        }
    }

    console.log(`${languages.length - wrong} of ${languages.length} languages highlight ${textPath} as Prism does.`)
    process.exit(wrong || !languages.length ? 1 : 0)
}

main()
