// Starts `drip lsp` and puts what it says into VS Code. It uses no library, so there is nothing to install and nothing to keep up to date.
const vscode = require('vscode');
const { spawn } = require('child_process');

const FILES = [{ language: 'drip', scheme: 'file' }];
/** So often it starts again by itself after it ended. */
const TRIES = 3;

let server = null;

/** One run of `drip lsp`, with the questions that have no answer yet. */
class Server {
  constructor(path, said) {
    this.waiting = new Map();
    this.next = 1;
    this.said = said;
    this.input = Buffer.alloc(0);
    this.open = new Set();
    this.child = spawn(path, ['lsp'], { stdio: ['pipe', 'pipe', 'pipe'] });
    this.child.stdout.on('data', bytes => this.receive(bytes));
    // A write after the end is no news: `close` says it.
    this.child.stdin.on('error', () => {});
    this.child.on('error', error => this.ended(error));
    this.child.on('close', () => this.ended(null));
    const capabilities = { textDocument: { completion: { completionItem: { snippetSupport: true } } } };
    this.ready = this.ask('initialize', { processId: process.pid, rootUri: null, capabilities });
    this.tell('initialized', {});
  }

  send(message) {
    const text = JSON.stringify({ jsonrpc: '2.0', ...message });
    this.child.stdin.write(`Content-Length: ${Buffer.byteLength(text)}\r\n\r\n${text}`);
  }

  tell(method, params) {
    this.send({ method, params });
  }

  /** The answer. When VS Code doesn't need it any more, the server hears that. */
  ask(method, params, token) {
    const id = this.next++;
    return new Promise((resolve, reject) => {
      this.waiting.set(id, { resolve, reject });
      this.send({ id, method, params });
      token?.onCancellationRequested(() => this.waiting.has(id) && this.tell('$/cancelRequest', { id }));
    });
  }

  receive(bytes) {
    this.input = Buffer.concat([this.input, bytes]);
    for (;;) {
      const end = this.input.indexOf('\r\n\r\n');
      if (end < 0) return;
      const length = Number(/content-length: *(\d+)/i.exec(this.input.toString('latin1', 0, end))?.[1]);
      const start = end + 4;
      if (this.input.length < start + length) return;
      const message = JSON.parse(this.input.toString('utf8', start, start + length));
      this.input = this.input.subarray(start + length);
      const waits = message.method === undefined && this.waiting.get(message.id);
      if (waits) {
        this.waiting.delete(message.id);
        if (message.error) waits.reject(new Error(message.error.message));
        else waits.resolve(message.result);
      } else if (message.method) {
        this.said(message.method, message.params);
      }
    }
  }

  ended(error) {
    if (this.over) return;
    this.over = true;
    for (const { reject } of this.waiting.values()) reject(new Error('`drip lsp` has ended'));
    this.waiting.clear();
    this.onEnd?.(error);
  }

  stop() {
    this.onEnd = null;
    if (this.over) return;
    this.ask('shutdown', null).then(() => this.tell('exit', null), () => {});
    setTimeout(() => this.child.kill(), 1000).unref();
  }
}

// From the protocol to VS Code. Both count lines and characters in the same way.
const position = it => new vscode.Position(it.line, it.character);
const range = it => new vscode.Range(position(it.start), position(it.end));
const uri = it => vscode.Uri.parse(it);
const location = it => new vscode.Location(uri(it.uri), range(it.range));
const change = it => new vscode.TextEdit(range(it.range), it.newText);

function diagnostic(it) {
  const made = new vscode.Diagnostic(range(it.range), it.message, it.severity - 1);
  made.code = it.code;
  made.source = it.source;
  made.relatedInformation = it.relatedInformation.map(
    note => new vscode.DiagnosticRelatedInformation(location(note.location), note.message));
  return made;
}

function workspaceEdit(it) {
  const edit = new vscode.WorkspaceEdit();
  for (const [file, changes] of Object.entries(it.changes)) edit.set(uri(file), changes.map(change));
  return edit;
}

function completion(it) {
  const item = new vscode.CompletionItem(it.label, it.kind - 1);
  item.detail = it.detail;
  item.sortText = it.sortText;
  item.filterText = it.filterText;
  if (it.documentation) item.documentation = new vscode.MarkdownString(it.documentation.value);
  item.range = range(it.textEdit.range);
  item.insertText = it.insertTextFormat === 2 ? new vscode.SnippetString(it.textEdit.newText) : it.textEdit.newText;
  return item;
}

function symbol(it) {
  const made = new vscode.DocumentSymbol(it.name, it.detail, it.kind - 1, range(it.range), range(it.selectionRange));
  made.children = it.children.map(symbol);
  return made;
}

/** The server also reads the translations of an app. */
const isOurs = document =>
  document.uri.scheme === 'file' && (document.languageId === 'drip' || /[\\/]texts[\\/][^\\/]+\.txt$/.test(document.uri.fsPath));
const named = document => ({ uri: document.uri.toString() });
const at = (document, place) => ({ textDocument: named(document), position: { line: place.line, character: place.character } });

function activate(context) {
  const problems = vscode.languages.createDiagnosticCollection('drip');
  let tries = 0;

  const open = document => {
    if (!server || !isOurs(document) || server.open.has(document.uri.toString())) return;
    server.open.add(document.uri.toString());
    server.tell('textDocument/didOpen', {
      textDocument: { ...named(document), languageId: document.languageId, version: document.version, text: document.getText() },
    });
  };

  const start = () => {
    server?.stop();
    problems.clear();
    server = null;
    if (!vscode.workspace.isTrusted) return;
    const path = vscode.workspace.getConfiguration('drip').get('path') || 'drip';
    server = new Server(path, (method, params) => {
      if (method === 'textDocument/publishDiagnostics') problems.set(uri(params.uri), params.diagnostics.map(diagnostic));
      if (method === 'window/showMessage') vscode.window.showInformationMessage(params.message);
    });
    server.ready.catch(() => {});
    server.onEnd = async error => {
      server = null;
      problems.clear();
      if (!error && tries++ < TRIES) return start();
      const why = error ? `\`${path}\` can't be started: ${error.message}` : '`drip lsp` ended several times';
      const settings = 'Open Settings';
      const picked = await vscode.window.showErrorMessage(`Drip: ${why}. The setting \`drip.path\` says where it is.`, settings);
      if (picked) vscode.commands.executeCommand('workbench.action.openSettings', 'drip.path');
    };
    vscode.workspace.textDocuments.forEach(open);
  };

  /** Asks and turns the answer into what VS Code wants. Nothing when there is none. */
  const ask = async (method, params, token, turn) => {
    if (!server) return undefined;
    const answer = await server.ask(`textDocument/${method}`, params, token);
    return answer ? turn(answer) : undefined;
  };
  /** The same where a mistake is no news for the user. */
  const quietly = (...all) => ask(...all).catch(() => undefined);

  const { languages, workspace } = vscode;
  const watcher = workspace.createFileSystemWatcher('**/{*.drip,texts/*.txt,.gitignore}');
  const changed = () => server?.tell('workspace/didChangeWatchedFiles', { changes: [] });
  const kinds = [vscode.CodeActionKind.QuickFix, vscode.CodeActionKind.SourceFixAll];
  context.subscriptions.push(
    problems,
    watcher, watcher.onDidChange(changed), watcher.onDidCreate(changed), watcher.onDidDelete(changed),
    { dispose: () => server?.stop() },
    vscode.commands.registerCommand('drip.restart', () => { tries = 0; start(); }),
    workspace.onDidGrantWorkspaceTrust(start),
    workspace.onDidChangeConfiguration(it => it.affectsConfiguration('drip.path') && start()),
    workspace.onDidOpenTextDocument(open),
    workspace.onDidCloseTextDocument(document => {
      if (server?.open.delete(document.uri.toString())) server.tell('textDocument/didClose', { textDocument: named(document) });
    }),
    workspace.onDidChangeTextDocument(({ document, contentChanges }) => {
      if (!server?.open.has(document.uri.toString()) || contentChanges.length === 0) return;
      // Their places are those from before any of them, with the last one first. So each one still fits.
      server.tell('textDocument/didChange', {
        textDocument: { ...named(document), version: document.version },
        contentChanges: contentChanges.map(it => ({ range: it.range, text: it.text })),
      });
    }),
    languages.registerHoverProvider(FILES, {
      provideHover: (document, place, token) => quietly('hover', at(document, place), token,
        it => new vscode.Hover(new vscode.MarkdownString(it.contents.value), range(it.range))),
    }),
    languages.registerDefinitionProvider(FILES, {
      provideDefinition: (document, place, token) => quietly('definition', at(document, place), token, location),
    }),
    languages.registerReferenceProvider(FILES, {
      provideReferences: (document, place, context, token) => quietly('references', { ...at(document, place), context }, token,
        it => it.map(location)),
    }),
    languages.registerRenameProvider(FILES, {
      prepareRename: (document, place, token) => ask('prepareRename', at(document, place), token, range),
      provideRenameEdits: (document, place, newName, token) => ask('rename', { ...at(document, place), newName }, token, workspaceEdit),
    }),
    languages.registerCompletionItemProvider(FILES, {
      provideCompletionItems: (document, place, token) => quietly('completion', at(document, place), token, it => it.map(completion)),
    }, '.'),
    languages.registerDocumentFormattingEditProvider(FILES, {
      provideDocumentFormattingEdits: (document, options, token) => quietly('formatting', { textDocument: named(document), options }, token,
        it => it.map(change)),
    }),
    languages.registerDocumentSymbolProvider(FILES, {
      provideDocumentSymbols: (document, token) => quietly('documentSymbol', { textDocument: named(document) }, token, it => it.map(symbol)),
    }),
    languages.registerCodeActionsProvider(FILES, {
      provideCodeActions: (document, place, context, token) => {
        const only = context.only ? [context.only.value] : undefined;
        const params = { textDocument: named(document), range: place, context: { diagnostics: [], only, triggerKind: context.triggerKind } };
        return quietly('codeAction', params, token, it => it.map(one => {
          const action = new vscode.CodeAction(one.title, vscode.CodeActionKind.Empty.append(one.kind));
          action.edit = workspaceEdit(one.edit);
          action.isPreferred = one.isPreferred;
          action.diagnostics = one.diagnostics?.map(diagnostic);
          return action;
        }));
      },
    }, { providedCodeActionKinds: kinds }),
  );
  start();
}

function deactivate() {
  server?.stop();
  server = null;
}

module.exports = { activate, deactivate };
