// Colours for Drip in Helix, Zed and Neovim. It knows words and texts, and leaves what they mean to `drip lsp`.
// After a change: `npx tree-sitter-cli generate` in this folder, and commit `src`. `editors/check.sh` tries it on every example.

const RESERVED = ['let', 'var', 'return', 'if', 'else', 'match', 'for', 'in', 'while', 'break', 'continue', 'fail'];
// These mean something only right before a name, a text or each other. Anywhere else they are names.
const DECLARES = ['type', 'enum', 'state', 'saved', 'source', 'scope', 'screen', 'view', 'theme', 'behavior', 'effect'];
const BEFORE = [
  'use', 'as', 'pub', 'single', 'key', 'private', 'new', 'was', 'on', 'undo', 'look', 'from', 'answer', 'with', 'needs', 'has',
  'made', 'checked', 'by', 'ignore', 'targets', 'settings', 'env', 'test', 'always', 'word', 'worker', 'fresh', 'keep', 'rule',
];

module.exports = grammar({
  name: 'drip',
  word: $ => $._word,
  extras: $ => [/[\s\uFEFF]/, $.comment, $.doc_comment],

  rules: {
    source_file: $ => repeat($._part),

    _part: $ => choice(
      $._marked, $.function, $.declaration, $.call, $.name, $.type_name, $.member, $.block, $.text, $.constant, $.duration,
      $.number, $.color, $.operator, $.punctuation, alias(choice(...RESERVED), $.keyword),
    ),

    // `pub fn`, `on Push`, `saved source`, `test "it opens"`
    _marked: $ => prec.right(3, choice(
      seq(alias(choice(...BEFORE), $.keyword), $._after),
      // Everywhere else it's a usual name.
      seq(alias('value', $.keyword), alias('type', $.keyword), $.type_name),
    )),
    _after: $ => prec.right(3, choice(
      $._marked, $.function, $.declaration, $.call, $.name, $.type_name, $.text, alias(choice('for', 'let'), $.keyword),
    )),
    function: $ => seq(alias('fn', $.keyword), field('name', $.name)),
    declaration: $ => prec.right(3, seq(
      alias(choice(...DECLARES), $.keyword),
      choice($.declaration, field('name', choice($.name, $.type_name))),
    )),
    call: $ => prec(4, seq(field('name', $.name), token.immediate('('))),
    member: $ => prec(2, seq('.', field('name', choice($.name, $.type_name)))),
    block: $ => seq('{', repeat($._part), '}'),

    text: $ => seq(
      '"',
      repeat(choice(token.immediate(prec(2, /[^"\\{\n]+/)), $.escape, $.value)),
      token.immediate('"'),
    ),
    escape: _ => token.immediate(/\\(u\{[0-9A-Fa-f]{1,6}\}|[{"\\nrt])/),
    value: $ => seq(token.immediate('{'), repeat($._part), '}'),

    constant: _ => choice('true', 'false', 'nil'),
    duration: _ => /[0-9]+(ms|s|m|h|d)/,
    number: _ => /[0-9]+(\.[0-9]+)?/,
    color: _ => /#[0-9A-Fa-f]{6}/,
    type_name: _ => /[A-Z][A-Za-z0-9_]*/,
    name: $ => prec.right(1, choice($._word, ...DECLARES, ...BEFORE, 'value')),
    _word: _ => /[a-z_][A-Za-z0-9_]*/,
    operator: _ => choice(
      '=>', '->', '==', '!=', '<=', '>=', '&&', '||', '??', '..', '+=', '-=', '*=', '/=',
      '=', '<', '>', '+', '-', '*', '/', '%', '!', '?',
    ),
    punctuation: _ => choice('(', ')', '[', ']', ',', ':', '.'),

    doc_comment: _ => token(prec(1, /\/\/\/[^\n]*/)),
    comment: _ => token(/\/\/[^\n]*/),
  },
});
