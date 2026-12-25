# Editors

`drip lsp` tells an editor what is wrong, what a name means, where it's made and who uses it. It also gives names for a place, new names and formatting.
[In the editor](editor.md) says how. Here is how to set up four of them. Each needs the command `drip` in the `PATH`:

```sh
cargo install --path crates/drip
drip lsp < /dev/null    # ends at once, and says nothing
```

`mise run build` makes the command too, but only for a shell in this folder. An editor then needs its full path, `~/drip/target/release/drip`.

Below, `~/drip` is the folder of this repository.

## VS Code

The extension is in [editors/vscode](../editors/vscode). It uses no library, and nothing has to be built. Nobody has published it yet, so link it:

```sh
ln -s ~/drip/editors/vscode ~/.vscode/extensions/drip.drip-0.1.0
```

Then start VS Code again. In Cursor or VSCodium it's the same in their own folder.

- When `drip` isn't in the `PATH` of VS Code, the setting `drip.path` says where it is.
- A folder can bring this setting too, so nothing starts in a folder that you don't trust.
- **Drip: Restart the Server** starts a new `drip` after you have built one.
- To format and to repair on saving: `"[drip]": { "editor.formatOnSave": true, "editor.codeActionsOnSave": { "source.fixAll": "explicit" } }`

## Neovim

This is for 0.11 or later. The colours need a C compiler once:

```sh
cd ~/drip/editors/tree-sitter-drip
mkdir -p ~/.config/nvim/parser ~/.config/nvim/queries/drip
cc -shared -fPIC -Os -I src src/parser.c -o ~/.config/nvim/parser/drip.so
cp queries/highlights.scm ~/.config/nvim/queries/drip/
```

In `init.lua`:

```lua
vim.filetype.add({ extension = { drip = "drip" } })
vim.lsp.config("drip", { cmd = { "drip", "lsp" }, filetypes = { "drip" }, root_markers = { "app.drip", ".git" } })
vim.lsp.enable("drip")
vim.api.nvim_create_autocmd("FileType", { pattern = "drip", callback = function() vim.treesitter.start() end })
```

`K` shows what a name is, `grn` gives it a new one, `grr` shows who uses it, `gra` makes a fix, and `Ctrl-]` goes to where it's made.

## Helix

In `~/.config/helix/languages.toml`, with the whole path to this repository:

```toml
use-grammars = { only = ["drip"] }

[language-server.drip]
command = "drip"
args = ["lsp"]

[[language]]
name = "drip"
scope = "source.drip"
file-types = ["drip"]
roots = ["app.drip"]
comment-token = "//"
indent = { tab-width = 2, unit = "  " }
language-servers = ["drip"]
auto-format = true

[[grammar]]
name = "drip"
source = { path = "/home/ada/drip/editors/tree-sitter-drip" }
```

The first line is about building only. The other languages keep the grammars that came with Helix. Then:

```sh
mkdir -p ~/.config/helix/runtime/queries/drip ~/.config/helix/runtime/grammars
cp ~/drip/editors/tree-sitter-drip/queries/highlights.scm ~/.config/helix/runtime/queries/drip/
hx --grammar build
hx --health drip
```

## Zed

Zed starts a language server only through an extension, and that one needs a crate from Zed. Nothing here takes code from outside, so it isn't in this
repository. It's four files of your own, in any folder:

`extension.toml`. The last commit of the repository goes into `rev`:

```toml
id = "drip"
name = "Drip"
version = "0.1.0"
schema_version = 1
authors = ["You"]

[grammars.drip]
repository = "file:///home/ada/drip"
rev = "0000000000000000000000000000000000000000"
path = "editors/tree-sitter-drip"

[language_servers.drip]
name = "Drip"
languages = ["Drip"]
```

`languages/drip/config.toml`, with a copy of `highlights.scm` beside it:

```toml
name = "Drip"
grammar = "drip"
path_suffixes = ["drip"]
line_comments = ["// "]
tab_size = 2
```

`Cargo.toml`:

```toml
[package]
name = "drip-zed"
version = "0.1.0"
edition = "2021"

[lib]
crate-type = ["cdylib"]

[dependencies]
zed_extension_api = "0.7"
```

`src/lib.rs`:

```rust
use zed_extension_api as zed;

struct Drip;

impl zed::Extension for Drip {
    fn new() -> Self {
        Drip
    }

    fn language_server_command(&mut self, _: &zed::LanguageServerId, folder: &zed::Worktree) -> zed::Result<zed::Command> {
        let command = folder.which("drip").ok_or("`drip` isn't in the PATH")?;
        Ok(zed::Command { command, args: vec!["lsp".into()], env: folder.shell_env() })
    }
}

zed::register_extension!(Drip);
```

Then **zed: install dev extension** takes the folder.

## GitHub

GitHub doesn't know Drip. [A small script](../editors/github/drip.user.js) for the browser gives `.drip` files their colours there:

1. Install [Tampermonkey](https://www.tampermonkey.net) or Violentmonkey in the browser. In Chrome, Tampermonkey also needs "Allow User Scripts" in its details on the page of extensions.
2. Open <https://raw.githubusercontent.com/itsAster0/drip/main/editors/github/drip.user.js>, and say yes to **Install**.

- It works by itself on files, blame, commits, pull requests, gists and code marked with `drip` in a text.
- It reads the grammar for VS Code from this repository, at most once a day. So a new word gets its colour without a new script.
- The colours are GitHub's own, light and dark. Nothing in the page is changed: the browser only paints the letters.
- It needs Chrome or Edge 105, Safari 17.2 or Firefox 140.

## The colours

There are two small grammars, because no single one works in all four: [one for VS Code](../editors/vscode/syntaxes/drip.tmLanguage.json) and
[one for the others](../editors/tree-sitter-drip/grammar.js). Both know only words and texts. What a name means is the work of the server.

| Decision | Reason |
|---|---|
| A word such as `key` or `state` has its colour only before a name | Anywhere else it is a name |
| A test holds both against the list of words in the [spec](spec.md#words) | A new word can't be forgotten |
| `src/parser.c` is made from `grammar.js` and kept here | Helix, Zed and Neovim build it, and none of them makes it |
| No colours from the server | They would come later than the letters |

## What was tried

| Editor | Tried with |
|---|---|
| VS Code | [test.js](../editors/vscode/test.js) runs the extension against the real server, with a small stand-in for VS Code. Not yet in VS Code itself |
| Neovim | Version 0.13 without a screen: mistakes and colours as above |
| Helix | Version 25.07 without a screen: `hx --health drip` finds the server, the grammar and the colours |
| Zed | Only that the Rust code compiles. Not yet in Zed itself |
| GitHub | Chrome without a window and signed out: a file in light and dark, blame, a commit, code in a text, and going from page to page. On every line of Drip here it gives the colours that VS Code's own reader gives. Not yet inside Tampermonkey, nor on a pull request or a gist |
| The grammar for three of them | [check.sh](../editors/check.sh) reads every file of Drip in this repository without a mistake, and also runs `test.js` and the [test](../editors/github/test.js) of the script for GitHub |

## For agents

An agent that writes Drip needs no server. `drip check --json` has the same messages with the same codes, words and changes, and a test compares the two.
`drip at`, `drip docs` and `drip fix` answer the other questions.
