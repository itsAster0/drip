# Habits from other languages

Left is what people write out of habit, right is what to write here.

## Wrong in how it's written

`drip check` finds these, and `drip fix` changes the ones with one right answer.

| Wrong | Right | Why |
|---|---|---|
| `const size = 3` | `let size = 3` | One word for what never changes |
| `let mut size = 3` | `var size = 3` | `var` can be set again, only inside a function |
| `val size = 3` | `let size = 3` | The same |
| `function f() { }` | `fn f() { }` | |
| `fn f(): int { 1 }` | `fn f() -> int { 1 }` | The result comes after an arrow |
| `let f = (x: int?) => { }` | `let f: (int?) -> nil = x => { }` | Types belong on the name, not on the inputs of `=>` |
| `fn f(a) { }` | `fn f(a: int) { }` | Inputs have a type |
| `fn getName() { }` | `fn get_name() { }` | Capitals are for types, views, screens and effects |
| `a();` | `a()` | The end of the line ends a statement |
| `let t = 'a'` | `let t = "a"` | One kind of quotes |
| `if (a) b()` | `if a { b() }` | Always braces, no brackets needed |
| `let x = a ? b : c` | `let x = if a { b } else { c }` | `if` gives a value |
| `if a and b { }` | `if a && b { }` | |
| `if a === b { }` | `if a == b { }` | |
| `i++` | `i += 1` | |
| `for (item in items) { }` | `for item in items { }` | |
| `for (let i = 0; i < 10; i++) { }` | `for i in 0..10 { }` | Goes from 0 to 9 |
| `x = null` | `x = nil` | |
| `var counts = {}` | `var counts: [text: int] = [:]` | What starts empty says its type |
| `a?.name = "x"` | `if let b = a { b.name = "x" }` | `?.` is for reading. A change that may not happen shows it |
| `let n = a!` | `let n = a else { return }` | Nothing can be forced open |
| `let x = f() else return` | `let x = f() else { return }` | The block has braces |
| `let page = await Http.get(url)` | `let page = Http.get(url) else fail` | A call waits by itself, and it can fail |
| `async fn load() { }` | `fn load() { }` | The build works out what may pause |
| `let page = Http.get(url)?` | `let page = Http.get(url) else fail` | The way out is a word you can see |
| `try { f() } catch (e) { g(e) }` | `f() else err { g(err)  return }` | An error is handled at the call |
| `throw Failed("why")` | `fail("why")` | |
| `class Item { id: int }` | `type Item { id: int }` | No classes. Functions stand beside the type |
| `type Name = text` | `type Name = new text` | A type of its own. There are no second names |
| `enum Step { done }` | `enum Step { Done }` | |
| `match step { Step.Done => 1 }` | `match step { .Done => 1 }` | The type is known already |
| `match load { .Done(n) && n > 9 => 1 }` | `match load { .Done(n) if n > 9 => 1, _ => 0 }` | It may not fit, so `_` or `.Done(n)` has to follow |

## Reads fine, but is wrong

`drip check` finds these too, and `drip explain` with the code of a message says more.

| Wrong | Right | Why |
|---|---|---|
| `let copy = items.clone()` | `var copy = items` | A list is a value. Its records are still shared, so see the next line |
| `fail(err.message)` | `fail(err)` | The left one loses the kind, such as `.Offline` |
| `let item = Item(id: 1)` | `let item = Item { id: 1 }` | A record has braces |
| `let t = "Hello " + name` | `let t = "Hello {name}"` | `+` is for numbers |
| `if name { }` | `if name.len > 0 { }` | Only a `bool` is a condition |
| `if note != nil { text(note) }` | `if let it = note { text(it) }` | For a `state` or a field, which others can change in between |
| `items.map { it.name }` | `items.map(c => c.name)` | A small function has a name for its input |
| `let count = items.length` | `let count = items.len` | |
| `items.append(x)` | `items.push(x)` | |
| `let first = items.first` | `let first = items.get(0)` | `nil` when the list is empty |
| `let none = items.isEmpty()` | `let none = items.len == 0` | |
| `items.forEach(c => toast(c.name))` | `for c in items { toast(c.name) }` | |
| `let all: List<int> = []` | `let all: [int] = []` | |
| `fn f(s: string) { }` | `fn f(s: text) { }` | Also `num` for `float` and `double` |
| `wait(300)` | `wait(300ms)` | A length of time says its unit |
| `stops.item.name = "New"` | `stops.rename(item, "New")` | Only the file of a type sets its fields |
| `on change(a) { b = a * 2 }` | `let b = a * 2` | `on change` can't set state. Work it out while drawing |
| `on open { items = load() else fail }` | `source items: [Item] = load()` | A source also keeps, repeats and cancels |
| `Store.save("dark", dark)` | `saved dark = false` | Setting it saves it |
| `launch { sync() }` | `sync()` | An event may wait by itself |
| `button("Go", onClick: () => go(Home()))` | `button("Go") { go(Home()) }` | The block is the last input |

## Builds, but does something else

Nothing finds these for you.

| Wrong | Right | Why |
|---|---|---|
| `copy[i].name = "New"` | `copy[i] = Item { ..copy[i], name: "New" }` | The left one also renames it in the list that was copied |
| `let t = "Hello ${name}"` | `let t = "Hello {name}"` | The left one shows a `$` |
| `let half = n / 2` | `let half = div(n, 2)` | `/` gives a `num`, also for two of `int` |
| `let first = items[0]` | `let first = items.get(0) else { return }` | A place that isn't there is a bug |

To give an error your own words, write `fail(err, "No luck")` and not `fail("No luck")`, which loses the kind.
