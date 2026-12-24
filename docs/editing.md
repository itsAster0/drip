# Editing a copy

[`plugins/edit.drip`](../plugins/edit.drip) keeps a copy of a record to change, and puts the changes back. It's plain Drip and a few [functions made from a type](spec.md#functions-made-from-a-type), so
the language got no new word for it.

```
use edit

state profile = Profile { id: 7, name: "Ada", home: Place { city: "Goa" } }

screen Change() {
  state draft = edit.draft_of(profile)
  input(value: draft.now.name) { new => draft.now.name = new }
  input(value: draft.now.home.city) { new => draft.now.home.city = new }
  for name in draft.clashes(profile) { text("Somebody else changed {name}") }
  button("Undo", disabled: !draft.changed()) { draft.reset() }
  button("Save", disabled: !draft.changed()) {
    profile = draft.commit(profile) else { return }
    back()
  }
}
```

| What | It does |
|---|---|
| `edit.draft_of(profile)` | Copies it. `draft.now` is the copy, and `draft.was` how it began |
| `draft.changed()` | Whether something in it is different. Typing a letter and removing it again is no change |
| `draft.reset()` | Begins anew with what it was |
| `draft.commit(profile)` | Gives a new record: the fields that were changed in the draft, and every other one as the original has it now |
| `draft.clashes(profile)` | The names of the fields that were changed in both, to something different |
| `draft.put(new)` | Puts another record there. A type with [rules](spec.md#rules) needs it, because its fields can't be set |

**When the original changed meanwhile**, such as by a fetch, each field counts by itself. So somebody's new phone number stays when the user only changed the name. Where both changed the
same field, the draft wins, because the user has just typed it. An app that wants to ask first looks at `clashes`.

- A record inside without a `key` is a part of the outer one: it's copied, and its fields count one by one. **One with a `key` stands for something of its own**, so the copy has the same one.
- A list, a map or an `enum` counts as a whole. Who added a stop while somebody else removed one sees a clash.
- `commit` can only fail when the fields of both together break a rule. A type without rules never fails there.
- A draft is a record. In a `saved` it's still there after a restart, and `was` too, so the changes still fit.
- A function in a field, or something that the engine owns, can't be compared. Then the build says which field it is.
- For a whole form of fields, [`outing.edit(old)`](forms.md) begins with a record. It keeps texts and not yet a record, since half of a form is none.

| Decision | Reason |
|---|---|
| A plugin, and no word | It needs nothing that the language hides. Whoever wants another way for a clash writes it in a plugin of their own |
| `commit` gives a new record and sets nothing | Only the file of a type can set its fields, and an old record that a list still holds would change without anybody seeing why |
| It takes the original again | The draft can't know which one is the right one now: a fetch puts another record into its place |
| `commit` hands the clash over to the draft without a question | Nearly always the user means what they typed last. A question that is always there gets no answer that somebody thought about |

## What it needed from the language

A function that was [made from a type](spec.md#functions-made-from-a-type) always gave something private for "any type", so `draft.now.name` was private too. Now a result with the same `T` in it isn't: its
fields say themselves what is private in them.
