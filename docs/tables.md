# Tables

`plugins/table.drip` keeps thousands of records on the phone, and the app holds only those that it shows. `plugins/table_android` does it with the SQLite of
Android. Neither needs anything from the language or the engine that another plugin couldn't have.

```
use table
use table.of(Course) as courses

type Course { key id: int, name: text, teacher: text?, credits: num = 1.5 }

fn move(old: Course, new: Course) -> nil! {
  table.write([courses.remove(old.id), courses.put(new)]) else fail
}

screen Courses() {
  courses.List([courses.over(.Credits(2))], by: .Name, empty: tr("No courses")) { course => text(course.name) }
}
```

| Call | What it does |
|---|---|
| `table.write([..])` | All of these changes or none. They can be for several tables. After it they are on the disk |
| `courses.put(course)` `courses.remove(id)` `courses.clear()` | A change for `write`. `put` takes the place of the record with the same key |
| `courses.get(id)` | A record or `nil` |
| `courses.find([..], by: .Name, down: true, most: 20)` | The records for which all of the conditions are true |
| `courses.count([..])` | How many there are, without reading them |
| `courses.is(.Teacher("Ada"))` `is_not` `over` `under` `holds` | A condition. `holds` looks for a part of a text, and large letters are the same as small ones |
| `courses.List([..], by: .Name) { course => .. }` | A list that reads only the rows that are seen. After a `write` it reads again what that changed |

**A list in memory is right up to some thousands of records.** A `saved` list is simpler: it's there at once, and one event changes it together with other state.

## In a row

| Type of a field | In SQLite |
|---|---|
| `int` `bool` `duration` `time` | A whole number. The last two in milliseconds |
| `num` | A number |
| `text`, `date`, an `enum` without values | A text |
| Any other | A text with its parts: `["house","A","number",7]`. A record has the names of its fields, so a new field with a default finds its way. No condition can ask for it |

A `T?` is the same or nothing. A type with a rule is looked at again when it's read. A `private` field stops the build.

## In a new release

| The type | The table |
|---|---|
| Has a new field with a default, or a `T?` | Rows that are there get the default |
| Has a new field without | Fails before anything changes, unless the table is empty. The message says which field |
| Has lost a field | Keeps it, so that a release that comes back finds it. `put` doesn't touch it |
| Has another type for a field | Fails in the same way. A new name for the field is the way out |

This happens at the first use, as one whole with the first `write`.

## Decisions

| Decision | Reason |
|---|---|
| Changes are a list, and there is nothing to open | With a handle a transaction could stay open while a script waits for a server, and nobody else could write. A list goes over in one piece |
| It isn't `saved` | An event that changes a state and a table isn't one whole: `else undo` takes back the state only. So `write` comes first, and then the state |
| The list reads all keys, and then rows in blocks of 50, with the block before and after | A place in the list stays where it is while the finger moves, also when records come in above it. A key is small. With a question for each row, a quick fling showed an empty list for 0.6 seconds on the emulator |
| The rows that lists have read are sources of `table.drip`, and `write` lets those expire that it changed | What is on the screen is read again at once, and the rest when it's shown. A record is made from its row while that is drawn, so nothing here may change anything, and JSON as `plugins/json.drip` reads it can't be used |
| The keys of a list are in its source, and the plugin only notes which blocks were read | The engine keeps a source while a page shows it, also one under another, and lets go of the others. Every text in a search is a list of its own: with a note of the keys, 403 searches left 403 lists and 6,194 keys behind for as long as the app ran. A list that was let go reads its keys again |
| Records from `get` and `find` are new ones each time | They are what is in the table now, and changing one changes no table |
| One writes at a time, in the order of the calls, and nobody reads meanwhile | An answer that SQLite gives in pieces has all of them from the same moment |
| A damaged file is kept under another name, and the call fails | Android would remove it, and nobody would hear of it |

**Not there:** an index of one's own for a search in very many rows, and hearing of a `write` that another part of the app does without this plugin. Each can come when an app
needs it.

## Speed

On the emulator, which says little about a phone: 10,000 new records in one `write` take 0.6 to 1.1 seconds, and a count with a search in them 9 ms. Most of the first is
the way of the values from the script to Android.

An app that doesn't `use table` has nothing of it: neither the plugin nor its Kotlin goes into the build.

## Tests

```
test "a new course is in the list" {
  answer(Table.write, table_pretend.write)
  answer(Table.read, table_pretend.read)
  answer(Table.rows, table_pretend.rows)
  ..
}
```

`plugins/table_pretend.drip` follows the same rules, also over an `earlier { }`. The tests on Android stop SQLite at every point: they cut its files after
many numbers of bytes and look whether each `write` is there as a whole or not at all. Another test does 150 random changes and questions with both and compares the answers.
