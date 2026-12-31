# AGENTS.md

Drip is a small typed language for phone apps, with its engine in Rust. Start with `docs/plan.md`.

## Work

- Do the first step in the plan that isn't ticked. Tick its boxes in the same commit as the work.
- Stop after each step and show the result of its "Done when". If a check fails, stop and bring the numbers.
- When documents disagree, the spec wins, then the design, then the plan. Fix the one that is wrong in the same commit.
- **Nothing has shipped, so everything inside may change:** the instructions, the bytes, the interfaces. Change what is wrong
  instead of working around it, and keep no support for older forms. Change every side in the same commit: `drip-code`, the
  interpreter, the compiler, the model with its proof, and the documents.
- Something that isn't in the plan goes to `docs/later.md`, not into the code.

## Rules

- **No crates from outside in the phone's library.** Only the program `drip` has any, for its command line, and `./check` looks
  that it stays so. Another one needs the owner's yes.
- **The engine stays small.** HTTP, crypto and other features are plugins, through the public interface only.
- **`unsafe` only in `drip-vm` and the Android library**, with a comment that says which check makes it safe.
- **The phone's library never contains the compiler.**
- **Hot code:** better instructions first, then plain Rust, SIMD by hand, C, assembly. Measure before and after. The
  plain Rust version stays, and tests compare the two.
- **Measure two versions on the same machine.** Cloud machines and the emulator say which is faster, not how fast a
  phone is.
- Never use a physical phone. On the emulator, touch only apps built from this repository.
- No secrets in commits or logs. Signing keys stay in `.keys/`, which git ignores.
- Docs are plain and short, and don't mention AI tools or models.
- Conventional Commits, subject under 72 characters, no co-author lines. Push only when asked.

## Machines

Use a [Heaven](https://heaven.dev/docs/getting-started.md) sandbox for builds, tests and long jobs, not this computer.

- Make one and use it again: `hvn sandbox create large nested --name drip-<task> --idle-timeout 30m --quiet`. `nested` is for the
  Android emulator. It costs money while it runs, and stops by itself after 30 idle minutes.
- Send the files that git knows and the new ones, never `.keys/`. A file that is gone here has to be deleted there too:
  `git ls-files -coz --exclude-standard | tar --null -T - -cz | hvn sandbox exec <name> --input - 'mkdir -p drip && tar xz -C drip'`.
- Everything runs as root there, but one test and the emulator's folder need an ordinary user:
  `useradd -d /work -M -s /bin/bash -G kvm drip; chown -R drip: /work` once, and then `runuser -u drip -- env HOME=/work bash -c '<command>'`.
- Then `hvn sandbox exec <name> --cwd drip 'PATH=$HOME/.cargo/bin:$PATH ./check'`.
- `hvn sandbox stop <name>` when you pause, `start <name> --idle-timeout 30m` to go on. The files stay. Delete it when the task is done.
- After a change to the instructions: `model/check`. It needs elan, so it isn't part of `./check`.
- `hvn sandbox --help` shows the rest. Pass GitHub access only to a machine that has to commit.
