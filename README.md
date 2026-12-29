# Drip

A small typed language for phone apps. Screens and logic are written in Drip and can change over the air. The engine is
Rust, and the first renderer draws with Android's own views.

**This is an experiment.** Apps already build and run with `drip check`, `drip run` and `drip test`, and `drip build`
makes a module that [runs on Android](android/README.md). Plugins with native code come next.

```
view CourseRow(course: Course) {
  card {
    text(course.name, .title)
    text("{percent(course)}%", if is_low(course) { .bad } else { .good })
    button("Pin", .main) { pin(course) }
  }
}
```

To get the command `drip`, with [mise](https://mise.jdx.dev) set up in the shell:

    mise trust        # once
    mise run build    # again after each change or `git pull`
    drip check samples/timer/main.drip
    drip new ../my-app    # an app of your own

`drip` alone shows all commands, `drip help <command>` one of them, and `drip help completions` how Tab completes them.
It's in the `PATH` only in this folder and those below it. For all other places there is `cargo install --path crates/drip`.

Three rules decide the rest:

1. One way to do each thing.
2. If it can go wrong, you see it in the code.
3. The build finds the mistake, not the user.

| Read | For |
|---|---|
| [docs/first-app.md](docs/first-app.md) | An app of your own, from `drip new` to its first update |
| [docs/spec.md](docs/spec.md) | The language, version 1 |
| [docs/examples](docs/examples) | Two real screens |
| [docs/plan.md](docs/plan.md) | The steps, and when each is done |
| [docs/design.md](docs/design.md) | How it works inside, and why |
| [docs/forms.md](docs/forms.md) | A form for any record, made by the plugin `form` |
| [docs/editing.md](docs/editing.md) | Editing a copy of a record, with the plugin `edit` |
| [docs/pages.md](docs/pages.md) | Pages that read like what they show, with the plugin `design` |
| [docs/arrive.md](docs/arrive.md) | Calls that have to arrive, with the plugin `outbox`, and what must not be sent twice |
| [docs/flow.md](docs/flow.md) | Limits, retries and a pause for a broken server, with the plugin `flow` |
| [docs/tables.md](docs/tables.md) | Thousands of records with the plugin `table`, and what a new release does to them |
| [docs/open.md](docs/open.md) | What plugins can extend, decided and mostly not built yet |
| [docs/release.md](docs/release.md) | Updates over the air, from the developer's computer to the phone |
| [docs/shapes.md](docs/shapes.md) | Fewer new APKs: matching scripts and engines by shape instead of one version |
| [docs/server.md](docs/server.md) | A server of your own that keeps all releases, with channels and shares |
| [docs/embed.md](docs/embed.md) | Calling pure Drip functions from a Rust server |
| [docs/later.md](docs/later.md) | What waits for version 2 |
| [android](android/README.md) | The Android renderer and its demo |
| [trials](trials) | The speed trials behind the design |

The idea began in two other experiments: Perigee, which uses Luau, and a lab written in Blood.
