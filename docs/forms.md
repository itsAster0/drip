# Forms

[`plugins/form.drip`](../plugins/form.drip) makes a form for any record. It's a plugin on the public interface alone, so an app can have another one instead.

```
use form.of(Outing) as outing

type Outing {
  place: text
  leave: date
  back: date
  night: Night
  rule place != "", "Say where you go"
  rule back > leave, "Come back after you leave"
}
enum Night { Home, Hotel(name: text, stars: int) }

saved draft = outing.draft()

screen Plan() {
  scroll { outing.Form(draft) { new => send(new) } }
}
```

| What | It is |
|---|---|
| `outing.Draft` | What was typed so far. It's a record with a text for a number and a `date?` for a `date`, so half of a form is one too |
| `outing.draft()` | An empty one, with the defaults of the fields |
| `outing.edit(old)` | One that begins with a record |
| `outing.Form(draft) { new => }` | Every field in its order, and a button. The block gets the record when all of it is right |
| `outing.Field(draft, .Place, tr("Where to?"))` | One field, for another order, title or keyboard: `how: form.Typing { keyboard: .Email, most: 80 }` |
| `outing.Send(draft, tr("Send")) { new => }` | The button alone |

## The fields

| Type | Shown as |
|---|---|
| `text`, `int`, `num`, and a type `= new` one of these | `input`. A number has its keyboard and is read as the user's language writes it, so `1,5` is right in German |
| `bool` | `toggle` |
| `date`, `time` | `pick_date`, and `pick_time` next to it |
| `enum` without values | `select` |
| `enum` with values | `select`, and below it the fields of the chosen case |
| A record | Its fields below its name |
| `T?` of a text, number, day, time or choice | The same, and left empty it's `nil` |
| `private text`, or a private number | `input` with `secret` |
| Anything else, and the `key` | Not at all: `outing.draft(id: new_id)` takes it. One with a default can be left out there |

- **What the form can't show is an input of `draft`**, so a missing field is a mistake of the build and never an empty value that nobody saw.
- The names come from the fields, `first_name` as "First name". They and the names of the cases are in the list for translators.
- **Fields that count only for one kind belong into a case of an `enum`.** Only those of the chosen one are shown, checked and sent. What was typed for another one stays in the
  draft, for when the user changes their mind.

## Messages

- **A mistake is said at its field, once the user was there.** For an input that's when they go on to another one, for a choice when they made it. The button says all that is left.
- It's the first thing that is wrong: that nothing is there, that it's no number, then the first broken rule that names this field first. A rule waits until each field in it can be read.
- After the button, the first field with a mistake gets the focus and the keyboard, which moves the page there.
- A screen reader says a new message right away. After the button only the first one, because five in a row help nobody. The field itself has its name and its message.
- The enter key goes to the next field. The button can't be pressed twice: it waits until the block is over.

## What stays

- A draft is a record like any other. In a `saved` it's there after a restart, with the messages. After `send`, the app puts a new one there: `draft = outing.draft()`.
- **What is private isn't in the draft.** A type with a private field also has `outing.secret()`. It goes into a `state` of the screen, `state secret = outing.secret()`, and `Form`, `Field` and
  `Send` take it after the draft. So a password is gone with its screen. It isn't filled in from `edit(old)` either.
- A later release can change the type. A new field begins empty in an old draft, as for any other saved record.

| Decision | Reason |
|---|---|
| A draft is its own type | Half of a form breaks the rules, and a `date` that isn't there is no date. So the record itself exists only when it's right |
| The app holds the draft | It decides how long it lives: in a view, a file, a `saved` or an account. The plugin has no state |
| `Form` has no inputs for titles or keyboards | One that needs them writes its fields out with `Field`, one line each, and sees their order |
| A space at the end of a text goes | Keyboards add one after each word that they offer, and nobody sees it |
| A point is refused where the language writes a comma | `1.500` is 1500 there. A guess would send a wrong price |
| A draft keeps a number as `7.25`, and only its field shows `7,25` | A saved draft stays right when the phone gets another language, and one that is made at the start doesn't know the language yet |
| Private values need a second name | It's the price for never writing them down. Only the few types that have some pay it |

## What a plugin needed from the language

Each was missing for any plugin with fields of its own, so it's there for all:

- `input` has `leave`, a function for when the user goes on, and `about`, its name for a screen reader. `autofocus` that becomes true later moves the focus there.
- `pick_date`, `pick_time` and `select` take a value that is `nil`, with a `hint` to show for it, and `about`. `button` has `about` too.
- `at.with(day, in: zone)` is the same time on another day.
- `ShapeField` has `otherwise`, a call that gives the default, and `Shape` has the `rules` of each type.
- In a test, `write` moves the focus to its field, as a finger does.

**Not there:** a list in a form, `min` and `max` for a date, and moving to a mistake that isn't in an `input`: the message is said, and a user who looks finds it in red.
