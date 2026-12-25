#!/bin/bash
# Tries the grammar for Helix, Zed and Neovim on every file of Drip here, then the extension for VS Code and the script for GitHub:
# `editors/check.sh target/debug/drip`. It needs `tree-sitter` and `node` in the PATH, and a C compiler.
drip=$(realpath "$1") || exit 1
cd "$(dirname "$0")/tree-sitter-drip" || exit 1
before=$(cksum src/parser.c); tree-sitter generate || exit 1
[ "$before" = "$(cksum src/parser.c)" ] || { echo "src/parser.c was old. Commit the new one"; bad=1; }
find ../../docs ../../plugins ../../crates ../../samples ../../trials -name '*.drip' > /tmp/drip-files
tree-sitter parse -q --paths /tmp/drip-files 2>/dev/null | grep -v '^$' && bad=1
node ../vscode/test.js "$drip" || bad=1
node ../github/test.js || bad=1
echo "$(wc -l < /tmp/drip-files) files"
exit ${bad:-0}
