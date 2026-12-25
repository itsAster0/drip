// ==UserScript==
// @name         Drip on GitHub
// @namespace    https://github.com/itsAster0/drip
// @version      1.0.0
// @description  Colours for .drip files on GitHub, from the grammar in the repository of Drip
// @match        https://github.com/*
// @match        https://gist.github.com/*
// @homepageURL  https://github.com/itsAster0/drip/blob/main/docs/editors.md#github
// @updateURL    https://raw.githubusercontent.com/itsAster0/drip/main/editors/github/drip.user.js
// @downloadURL  https://raw.githubusercontent.com/itsAster0/drip/main/editors/github/drip.user.js
// @grant        none
// ==/UserScript==

(() => {
  'use strict';

  // The same grammar as in VS Code, so a new word of the language has its colour here too, without a new version of this script.
  const GRAMMAR = 'https://raw.githubusercontent.com/itsAster0/drip/main/editors/vscode/syntaxes/drip.tmLanguage.json';
  const DAY = 24 * 60 * 60 * 1000;
  const KEPT = 'drip-grammar';

  // The colours are those of GitHub itself, so they follow its light and dark themes. The first name that fits counts.
  const COLOURS = [
    ['meta.embedded', null],
    ['comment', 'comment'],
    ['constant.character.escape', 'constant'],
    ['constant', 'constant'],
    ['string', 'string'],
    ['punctuation.section.embedded', 'keyword'],
    ['entity.name.type', 'variable'],
    ['entity.name.function', 'entity'],
    ['support.type', 'constant'],
    ['storage', 'keyword'],
    ['keyword', 'keyword'],
    ['variable.other.property', 'constant'],
  ];
  const FALLBACK = { comment: '#6e7781', constant: '#0550ae', string: '#0a3069', keyword: '#cf222e', variable: '#953800', entity: '#6639ba' };

  /** The colour for the name of a scope: null for the usual one of text, and undefined when the name says nothing about it. */
  function colourOf(scope) {
    const found = COLOURS.find(([name]) => scope === name || scope.startsWith(name + '.'));
    return found && found[1];
  }

  /**
   * Reads one line with a TextMate grammar, and gives the parts with a colour as `[from, to, colour]`, in order.
   * It knows what the grammar of Drip uses: `match`, `begin` and `end`, their captures, and `include` of a name in it.
   * Every rule of that grammar ends with its line, so each line can be read alone. A diff or a long file never has all of them.
   */
  function reader(grammar) {
    const compiled = new Map();
    const regex = (text) => {
      if (!compiled.has(text)) compiled.set(text, new RegExp(text, 'dg'));
      return compiled.get(text);
    };
    const find = (text, line, at) => {
      const it = regex(text);
      it.lastIndex = at;
      return it.exec(line);
    };
    const flat = (patterns) => patterns.flatMap((it) => {
      if (!it.include) return it.match || it.begin ? [it] : flat(it.patterns ?? []);
      const rule = grammar.repository[it.include.slice(1)];
      return rule ? flat([rule]) : [];
    });
    const rules = new Map();
    const rulesOf = (owner) => {
      if (!rules.has(owner)) rules.set(owner, flat(owner.patterns ?? []));
      return rules.get(owner);
    };
    const inner = (scope, around) => {
      const own = scope ? colourOf(scope) : undefined;
      return own === undefined ? around : own;
    };

    return (line) => {
      const colours = new Array(line.length).fill(null);
      const paint = (from, to, colour) => colours.fill(colour, from, to);
      const captured = (found, captures, around) => {
        for (const [group, { name }] of Object.entries(captures ?? {})) {
          const place = found.indices[group];
          if (place) paint(place[0], place[1], inner(name, around));
        }
      };
      const open = [{ rule: grammar, colour: null }];
      let at = 0;
      // The grammar comes from the web, so a mistake in a later one must not hang the page.
      for (let steps = 0; at < line.length && steps < 1000 + 4 * line.length; steps++) {
        const { rule, colour } = open[open.length - 1];
        const end = rule.end ? find(rule.end, line, at) : null;
        let best = end;
        let next = null;
        for (const it of rulesOf(rule)) {
          const found = find(it.match ?? it.begin, line, at);
          // At the same place the end comes first, and then the rule that is written first.
          if (found && (!best || found.index < best.index)) [best, next] = [found, it];
        }
        if (!best) {
          paint(at, line.length, colour);
          break;
        }
        const to = best.index + best[0].length;
        paint(at, best.index, colour);
        if (!next) {
          paint(best.index, to, colour);
          captured(best, rule.endCaptures ?? rule.captures, colour);
          open.pop();
          at = to;
          continue;
        }
        const own = inner(next.name, colour);
        paint(best.index, to, own);
        captured(best, next.match ? next.captures : next.beginCaptures ?? next.captures, own);
        if (next.begin) open.push({ rule: next, colour: own });
        // A rule that finds nothing must not stop here for ever.
        if (to === at && !next.begin) paint(at, ++at, colour);
        else at = to;
      }
      const parts = [];
      colours.forEach((colour, place) => {
        const last = parts[parts.length - 1];
        if (last && last[2] === colour && last[1] === place) last[1]++;
        else if (colour && line[place].trim()) parts.push([place, place + 1, colour]);
      });
      return parts;
    };
  }

  if (typeof document === 'undefined') {
    module.exports = { reader, GRAMMAR };
    return;
  }
  if (!globalThis.CSS?.highlights) {
    console.info('Drip on GitHub: this browser is too old for it');
    return;
  }

  const isDrip = (path) => /\.drip$/i.test((path ?? '').trim());

  /** Everything on the page that holds Drip and nothing else: mostly a line each. */
  function* places() {
    if (isDrip(decodeURIComponent(location.pathname))) yield* document.querySelectorAll('.react-file-line');
    for (const table of document.querySelectorAll('table[aria-label^="Diff for: "]')) {
      if (isDrip(table.getAttribute('aria-label'))) yield* table.querySelectorAll('.diff-text:not(.hunk) .diff-text-inner');
    }
    // Pages that GitHub hasn't made anew yet, and gists.
    for (const file of document.querySelectorAll('.file, .js-file')) {
      const path = file.dataset.tagsearchPath ?? file.querySelector('.gist-blob-name, .file-info a[title]')?.textContent;
      if (isDrip(path)) yield* file.querySelectorAll('.blob-code-inner:not(.blob-code-hunk), .js-file-line');
    }
    yield* document.querySelectorAll('pre[lang="drip"] > code');
  }

  // The browser paints over the letters, and nothing in the page changes. So GitHub's own code never meets something that it didn't make.
  const layers = {};
  const style = document.createElement('style');
  for (const [name, fallback] of Object.entries(FALLBACK)) {
    layers[name] = new Highlight();
    CSS.highlights.set(`drip-${name}`, layers[name]);
    style.textContent += `::highlight(drip-${name}) { color: var(--color-prettylights-syntax-${name}, ${fallback}) }\n`;
  }
  document.head.append(style);

  let read = null;
  let done = new Map();
  let known = new Map();
  let waits = false;

  function forget({ ranges }) {
    for (const [colour, range] of ranges) layers[colour].delete(range);
  }

  function draw(element) {
    const nodes = [];
    const walk = document.createTreeWalker(element, NodeFilter.SHOW_TEXT);
    while (walk.nextNode()) nodes.push(walk.currentNode);
    const text = nodes.map((it) => it.data).join('');
    const old = done.get(element);
    if (old && old.text === text && old.nodes.length === nodes.length && old.nodes.every((it, at) => it === nodes[at])) return old;
    if (old) forget(old);
    const ranges = [];
    // GitHub may know the language one day. Then its own colours stay.
    if (!element.querySelector('[class^="pl-"]')) {
      let [node, before] = [0, 0];
      let start = 0;
      for (const line of text.split('\n')) {
        if (!known.has(line)) known.set(line, read(line));
        for (const [from, to, colour] of known.get(line)) {
          // A part can go through several texts, as when a search marks some letters.
          for (let at = start + from; at < start + to;) {
            while (at >= before + nodes[node].length) before += nodes[node++].length;
            const upTo = Math.min(start + to, before + nodes[node].length);
            const range = new StaticRange({
              startContainer: nodes[node], startOffset: at - before, endContainer: nodes[node], endOffset: upTo - before,
            });
            layers[colour].add(range);
            ranges.push([colour, range]);
            at = upTo;
          }
        }
        start += line.length + 1;
      }
    }
    return { text, nodes, ranges };
  }

  function drawAll() {
    waits = false;
    if (!read) return;
    const now = new Map();
    for (const element of places()) now.set(element, draw(element));
    for (const [element, old] of done) if (!now.has(element)) forget(old);
    done = now;
    if (known.size > 20000) known.clear();
  }

  function soon() {
    if (waits) return;
    waits = true;
    requestAnimationFrame(drawAll);
  }

  function use(text) {
    read = reader(JSON.parse(text));
    // One that this script can't read fails here, and not in the middle of a page.
    read('fn first(a: text) -> int { "{a}" }');
    known.clear();
    for (const old of done.values()) forget(old);
    done.clear();
    soon();
  }

  async function start() {
    let kept = null;
    try {
      kept = JSON.parse(localStorage.getItem(KEPT));
      if (kept) use(kept.text);
    } catch {
      kept = null;
    }
    if (kept && Date.now() - kept.when < DAY) return;
    try {
      const answer = await fetch(GRAMMAR);
      if (!answer.ok) throw new Error(`GitHub said ${answer.status}`);
      const text = await answer.text();
      if (text !== kept?.text) use(text);
      localStorage.setItem(KEPT, JSON.stringify({ text, when: Date.now() }));
    } catch (error) {
      // The grammar of the last time still works.
      console.warn('Drip on GitHub: no new grammar', error);
    }
  }

  // GitHub changes the page without loading a new one, and makes the lines of a long file only when they are seen.
  let started = false;
  function look() {
    // Nothing is fetched on a page without Drip.
    if (!started && !places().next().done) {
      started = true;
      start();
    }
    if (started) soon();
  }
  new MutationObserver(look).observe(document.documentElement, { childList: true, subtree: true, characterData: true });
  look();
})();
