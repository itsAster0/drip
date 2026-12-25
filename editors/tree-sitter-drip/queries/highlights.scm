; The first lines count least in Helix and Zed, and the last ones in Neovim is what counts. So no two of them are for the same node.
(comment) @comment
(doc_comment) @comment.documentation

(keyword) @keyword
(constant) @constant.builtin
(number) @number
(duration) @number
(color) @constant
(escape) @string.escape
(operator) @operator
(punctuation) @punctuation.delimiter

(text) @string
(value ["{" "}"] @punctuation.special)

(type_name) @type
(function name: (name) @function)
(call name: (name) @function)
(member name: (name) @property)
