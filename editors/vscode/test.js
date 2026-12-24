// Runs the extension without VS Code: `node editors/vscode/test.js target/debug/drip`. What it uses of VS Code is made here, so this shows
// that the two speak with each other, and not how it looks.
const assert = require('assert');
const fs = require('fs');
const os = require('os');
const path = require('path');
const Module = require('module');

const drip = path.resolve(process.argv[2]);
const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'drip test बस '));
const providers = {};
const events = {};
const problems = new Map();
const later = name => handler => { events[name] = handler; return { dispose() {} }; };
const keeps = (...names) => class {
  constructor(...values) { names.forEach((name, at) => { this[name] = values[at]; }); }
};
class Kind {
  constructor(value) { this.value = value; }
  append(part) { return new Kind(part); }
}
class Uri {
  constructor(fsPath) { this.fsPath = fsPath; this.scheme = 'file'; }
  toString() { return 'file://' + this.fsPath.split('/').map(encodeURIComponent).join('/'); }
  static parse(text) { return new Uri(decodeURIComponent(text.slice('file://'.length))); }
}
const documents = [];
const vscode = {
  Uri,
  Position: keeps('line', 'character'),
  Range: keeps('start', 'end'),
  Location: keeps('uri', 'range'),
  TextEdit: keeps('range', 'newText'),
  Diagnostic: keeps('range', 'message', 'severity'),
  DiagnosticRelatedInformation: keeps('location', 'message'),
  CompletionItem: keeps('label', 'kind'),
  MarkdownString: keeps('value'),
  SnippetString: keeps('value'),
  Hover: keeps('contents', 'range'),
  CodeAction: keeps('title', 'kind'),
  DocumentSymbol: keeps('name', 'detail', 'kind', 'range', 'selectionRange'),
  WorkspaceEdit: class { constructor() { this.all = new Map(); } set(uri, edits) { this.all.set(uri.toString(), edits); } },
  CodeActionKind: { QuickFix: new Kind('quickfix'), SourceFixAll: new Kind('source.fixAll'), Empty: new Kind('') },
  commands: { registerCommand: () => ({}), executeCommand() {} },
  window: { showInformationMessage() {}, showErrorMessage: async text => { throw new Error(text); } },
  workspace: {
    isTrusted: true,
    textDocuments: documents,
    getConfiguration: () => ({ get: () => drip }),
    createFileSystemWatcher: () => ({ onDidChange: later('fileChanged'), onDidCreate: later('fileMade'), onDidDelete: later('fileGone') }),
    onDidGrantWorkspaceTrust: later('trust'),
    onDidChangeConfiguration: later('configuration'),
    onDidOpenTextDocument: later('open'),
    onDidCloseTextDocument: later('close'),
    onDidChangeTextDocument: later('change'),
  },
  languages: new Proxy({
    createDiagnosticCollection: () => ({ set: (uri, all) => problems.set(uri.toString(), all), clear: () => problems.clear() }),
  }, {
    get: (own, name) => own[name] ?? ((files, provider) => { Object.assign(providers, provider); return {}; }),
  }),
};
const load = Module._load;
Module._load = (name, ...rest) => name === 'vscode' ? vscode : load(name, ...rest);

const until = async (what, test) => {
  for (let tries = 0; tries < 400; tries++) {
    if (test()) return;
    await new Promise(done => setTimeout(done, 25));
  }
  throw new Error(`never: ${what}`);
};

async function main() {
  const file = path.join(folder, 'main.drip');
  let text = 'let bus = "🚌 बस"\nfn f() -> int { sise }\nlet size = 3\n';
  fs.writeFileSync(file, text);
  const uri = new Uri(file);
  const document = { uri, languageId: 'drip', version: 1, getText: () => text };
  documents.push(document);
  const extension = require('./extension.js');
  extension.activate({ subscriptions: [] });
  const token = { onCancellationRequested() {} };

  await until('the mistake', () => problems.get(uri.toString())?.length === 1);
  const [problem] = problems.get(uri.toString());
  assert.equal(problem.severity, 0);
  assert.match(problem.message, /sise[^]*Fix: /);
  const place = { line: 1, character: 17 };
  const [action] = await providers.provideCodeActions(document, new vscode.Range(place, place), { only: vscode.CodeActionKind.QuickFix }, token);
  assert.deepEqual(action.edit.all.get(uri.toString()).map(it => it.newText), ['size']);

  text = text.replace('sise', 'size');
  const range = { start: { line: 1, character: 16 }, end: { line: 1, character: 20 } };
  events.change({ document, contentChanges: [{ range, text: 'size' }] });
  await until('no mistake', () => problems.get(uri.toString())?.length === 0);
  const hover = await providers.provideHover(document, place, token);
  assert.match(hover.contents.value, /let size: int = 3/);
  const made = await providers.provideDefinition(document, place, token);
  assert.deepEqual([made.uri.fsPath, made.range.start.line], [file, 2]);
  assert.equal((await providers.provideReferences(document, place, { includeDeclaration: true }, token)).length, 2);
  const edit = await providers.provideRenameEdits(document, place, 'most', token);
  assert.equal(edit.all.get(uri.toString()).length, 2);
  await assert.rejects(providers.provideRenameEdits(document, place, 'a b', token), /can't be a name/);
  const names = await providers.provideCompletionItems(document, place, token);
  assert.ok(names.some(it => it.label === 'size' && it.insertText === 'size'));
  assert.deepEqual((await providers.provideDocumentSymbols(document, token)).map(it => it.name), ['bus', 'f', 'size']);
  assert.deepEqual(await providers.provideDocumentFormattingEdits(document, {}, token), []);
  events.close(document);
  await until('nothing for a closed app', () => (problems.get(uri.toString()) ?? []).length === 0);
  extension.deactivate();
  console.log('ok');
}

main().finally(() => fs.rmSync(folder, { recursive: true })).catch(error => { console.error(error); process.exit(1); });
