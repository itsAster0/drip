// Tries the script for GitHub without a browser: that it reads the grammar, and every file of Drip in this repository.
const { readFileSync } = require('node:fs');
const { execFileSync } = require('node:child_process');
const { join } = require('node:path');
const assert = require('node:assert');
const { reader, GRAMMAR } = require('./drip.user.js');

const root = join(__dirname, '../..');
const file = GRAMMAR.split('/main/')[1];
const read = reader(JSON.parse(readFileSync(join(root, file), 'utf8')));
const shown = (line) => read(line).map(([from, to, colour]) => `${line.slice(from, to)}:${colour}`).join(' ');

assert.equal(shown('fn add(a: int) -> text {'), 'fn:keyword add:entity int:constant ->:keyword text:constant');
assert.equal(shown('state open = false // no'), 'state:keyword open:variable =:keyword false:constant // no:comment');
assert.equal(shown('let state = 12.5'), 'let:keyword =:keyword 12.5:constant');
assert.equal(shown('let page = Http.get(url) else nil'), 'let:keyword =:keyword Http:variable get:entity else:keyword nil:constant');
assert.equal(shown('let item = load() else Item { id: 1 }'), 'let:keyword =:keyword load:entity else:keyword Item:variable 1:constant');
// What stands in a text between { } is code again, also with a text in it.
assert.equal(shown('"a {b.c + "d"} e\\n"'), '"a :string {:keyword c:constant +:keyword "d":string }:keyword e:string \\n:constant ":string');
assert.equal(shown('"never ends'), '"never ends:string');
assert.equal(shown(''), '');

const files = execFileSync('git', ['ls-files', '*.drip'], { cwd: root, encoding: 'utf8' }).trim().split('\n');
let parts = 0;
for (const name of files) {
  for (const line of readFileSync(join(root, name), 'utf8').split('\n')) {
    let last = 0;
    for (const [from, to] of read(line)) {
      assert(from >= last && to > from && to <= line.length, `${name}: ${line}`);
      last = to;
      parts++;
    }
  }
}
assert(parts > 10000);
console.log(`GitHub: ${files.length} files, ${parts} parts with a colour`);
