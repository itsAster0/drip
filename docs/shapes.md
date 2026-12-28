# Fewer new APKs: engine shapes instead of one version

Over-the-air updates stop whenever `drip_code::VERSION` changes. That one number covers module bytes, instructions, look fields, built-in parts, settings, and built-in records and enums. In four weeks it went from 1 to 17, forcing a store build even for apps that use nothing new.

Plugins already avoid this: [`List`](release.md#the-list) compares each effect, event, native view and bundled file by what it looks like, never by a version number. **This design applies the same rule to the engine itself.** A script needs a new APK only when it uses something the app's engine lacks, `drip release` names what is missing and where in one plain sentence, and `has` lets a script fall back where that makes sense.

## 1. The 16 changes measured against this design

| Change | What changed | App doesn't use it | App uses it | Why under this design |
|---|---|---|---|---|
| 1→2 `b4484783` | Register states (`Func.lent`), 15 ops added, `RetNone` removed | **APK** | **APK** | Core `Func` layout and verifier changed (`FORMAT` bumps) |
| 2→3 `0361c19f` | Scopes, states, effects, starts tables; 12 ops; `Record.name` | **APK** | **APK** | Core module tables changed (`FORMAT` bumps) |
| 3→4 `f20f2d6e` | Saved `shapes`/`was`, `sources`/`groups`, `Op::Forget` | **APK** | **APK** | Core module tables and `ScopeState` changed (`FORMAT` bumps) |
| 4→5 `1ac04072` | `Op::CharT`, `Op::CodesT` (character codes) | Over the air | **APK** | Fixed append-only ops; absent unless `codes`/`character` used |
| 5→6 `739b2628` | `Op::ReadN` (parse `num` from text) | Over the air | **APK** | Fixed append-only op; absent unless `text.num()` used |
| 6→7 `f099fe9e` | `Op::SortL` (list sort) | Over the air | **APK** | Fixed append-only op; absent unless `sort()` used |
| 7→8 `4d5aa9e2` | `Was.turn` for saved type conversion | Over the air* | **APK** | *As a tagged trailing section (omitted when unused); inline would need an APK |
| 8→9 `cd5375c0` | `values` table, `Type::Func(9)`, `Op::NewF`/`CallF` | **APK** | **APK** | New `Type` tag and closure ABI (`FORMAT` bumps) |
| 9→10 `2ec0abd8` | `Op::AddF`, `Op::AddS` for atomic `+=` undo | Over the air | **APK** | Fixed append-only ops; absent unless state/field `+=` or `-=` used |
| 10→11 `2178d867` | Trailing `settings` (11 resource limits) | Over the air | **APK** | Tagged `(id, value)` pairs; omitted when all limits are default |
| 11→12 `341d6450` | `LOOK` (`pad_*`, `corners_*`, `clip`), `Spring`, `above(shade:)`, `on.past`, `Memory`/`Saved`/`Bounds` | Over the air | **APK** | Fixed `LOOK` IDs (no renumbering) + per-feature shapes in `List` |
| 12→13 `d615f73d` | `Piece.word` added for `arranged` custom layouts | Over the air | **APK** | Only `arranged` uses `Piece` |
| 13→14 `a1020f90` | `display_width`/`display_limit`, `Display.use`, `DisplaySize` | Over the air | **APK** | Tagged setting IDs + `display.size` feature only when used |
| 14→15 `f03f2b9c` | Optional `settle: Transition?` on `pager` and `drag` | Over the air | **APK** | Only apps using `pager`/`drag` hit the changed shape |
| 15→16 `e7c2e255` | Canvas gradients (`Brush`), dashes, `border_dash`, `labels` | Over the air | **APK** | Fixed `LOOK` ID for `border_dash`; `draw.labels` and `Figure`/`Brush` shapes only when used |
| 16→17 `aea3748f` | Shaders (`shader.def`, `Brush.Shader`, look fills `-3`/`-4`) | Over the air§ | **APK** | Plain `fill: Color` keeps old wire form; §apps using `canvas` also hit `Brush` |

**Result:** 12 of 16 changes (and all 8 since v10) need **no new APK** for apps that do not use them. The 4 that still do (1→2, 2→3, 3→4, 8→9) were core bytecode-container changes.

## 2. Every shared number or list position

| Border | Where (file and line) | What breaks today if they differ | How this design catches it |
|---|---|---|---|
| **Instructions (`Op`)** | `drip-code/src/bytes.rs:15-102, 272, 647`; `drip-code/src/lib.rs:212`; `drip-vm/src/load.rs:14-75` | Inserting an op shifts later numbers (`CharT`, `ReadN`, `SortL`), running the wrong instruction or failing `check`; out-of-range byte fails `decode` | Fixed append-only `u8` opcodes (retired ops stay holes); used non-base ops listed in `List`; `decode` refuses unknown bytes |
| **Module tables & `Settings`** | `drip-code/src/bytes.rs:130-296, 321-460`; `drip-code/src/settings.rs:46-66` | Appending `display_width`/`display_limit` made older `decode` fail with `"something follows the module"` | Core layout guarded by `FORMAT`; `Settings` uses tagged `(u16, u32)` pairs (non-default only); new optional tables use tagged trailing sections; unknown ID/tag fails `decode` |
| **`LOOK`, sentinels, `WHENS`** | `drip-code/src/views.rs:101-157`; `drip-compiler/src/lower/views.rs:10-13, 918-975, 1284`; `drip-engine/src/live/looks.rs:8-18, 480-574` | Inserting `pad_*`, `corners_*`, `clip`, or `border_dash` shifts later indices into the wrong look field or makes `Looks::read` bail early and drop fields; unknown `WHENS` bit is ignored | Permanent append-only `u16` IDs for look fields and sentinels (no negatives), permanent bit positions `0..63` for `WHENS`; used IDs/mask in `List` and module `needs`, refused on load if unknown |
| **Parts & engine effects (`MEANS`, `Tale` slots)** | `drip-engine/src/live/views.rs:247-341`; `views/tree.rs:20-73, 144-164, 1957`; `views/ons.rs:34-55`; `views/draw.rs:150-196`; `views/kept.rs:13`; `live/words.rs:58-73`; `live/looks.rs:333-388`; `drip/src/lists.rs:64` | Unknown `MEANS` name becomes `Means::Nothing` (part disappears); changing fixed input count (like `draw.pages` 5→10 in v15) makes older engines parse `settle` slots as `LOOK` indices | Replace empty `add_own` with real `Look` signatures in `List` and 64-bit shape digests in module `needs`; engine rejects unknown names or mismatched digests at load |
| **String/list mini-protocols** | `ShaderSpec::read` (`looks.rs:83-106`), `Track::read` (`looks.rs:128-149`), `Theme` words (`looks.rs:419-456`), `Phone.language` 59-slot `[text]` (`Languages.kt:58-77`; `language.drip:852-867`) | Drip types show only `text` or `[text]`, so changing line syntax or slot meaning is invisible to type comparison (`Phone.language` already pads `<59` defensively) | Give each mini-protocol an explicit schema tag in its engine capability (e.g. `track/1`, `shader_spec/1`, `Phone.language/59`) and bump that tag if its grammar changes |
| **Built-in records & enums (engine → script)** | `Piece`/`Area` (`views/draw.rs:2515-2534`), `Spot` (`draw.rs:677`), `Drag` (`ons.rs:435,464,516`), `SpaceUsed` (`drip-android/src/pressure.rs:28-31`), `Update`/`UpdateWeight`/`Error` (`android/engine/Engine.kt:592-597`), `Access` (`Permissions.kt:37`) | Inserting `Piece.word` shifts `fills` into `word` (wrong type/value) or `Vm::begin_held`/`answer` rejects the record (`Out::Refused`) | Every engine effect's `Look` carries the full `Shape` of its records and enums into `List` and module `needs`; any field/case change fails `lacks()` and load-time digest check |
| **Built-in records & enums (script → engine)** | `Placed`/`Place` (`draw.rs:2552-2565`), `Anchor`/`Side` (`draw.rs:2689-2716`), `Figure`/`FigureForm`/`PathStep`/`Brush` (`draw.rs:3010-3250`; `looks.rs:505-525`), `Size`/`Align`/`Justify`/`Motion`/`Transition`/`Moving`/`Shadow` (`looks.rs:236-265, 540-563, 860-878`; `tree.rs:568, 1656, 1957`), `Role`/`Keyboard`/`Purpose`/`Enter` (`tree.rs:76-88, 118-139`), `DisplaySize`/`ScrollAt` (`draw.rs:150, 169`), `Way` (`ons.rs:288`), `UpdateSetup` (`Engine.kt:577`), `Bounds` (`pressure.rs:79-115`) | Slice patterns like `canvas_shapes` return `None` (canvas goes blank); unknown enum tags fall into `_ =>` defaults (`Role::None`, `Align::Start`); `Brush` slot count change breaks `decode_brush` | Same: full record/enum `Shape`s travel with the engine effect or look ID that uses them; both `lacks()` and module `needs` digests catch every mismatch |
| **Built-in functions** | Empty-body `fn`s in `drip-compiler/src/language.drip` (`lower/calls.rs:353-450`; `lower/state.rs:330,401,1341`; `lower/views.rs:1343-1460`) | Pure Drip functions (`sin`, `trim`) share nothing with the engine. Empty-body functions lower to an `Op` or an engine `Ask`/`Tell`, guarded only by `VERSION` today | Automatically covered by `Op` and engine-effect tracking above |
| **Enum slot packing (native plugins)** | `drip-compiler/src/lower/types.rs:860`; `drip/tests/native.rs:493` (`the_places_of_values_stay`) | Generated Rust/Kotlin plugin code bakes enum slot indices into the APK; changing the packing rule corrupts plugin calls | Guarded by `FORMAT` (and kept tested by `the_places_of_values_stay`) |
| **Android renderer wire** | `android/renderer/Values.kt:55-113, 215-242, 299-310`; `Tree.kt:8-15, 46-75`; `drip-engine/src/layout/write.rs:41` | `Look.*`, `BOX..HOLDER`, and `MAKE..PAINTS` are strictly between `drip-engine` and `android/renderer` inside the **same APK** (`drip built` checks `mark()`) | Never crosses OTA; script-visible features built on it are caught at the script→engine border |
| **Workers' packed blocks** | `drip-code/src/pack.rs:10-77`; `drip-vm/src/pack.rs:13-700` | In-memory only between main VM and worker VMs in the **same APK**, with its own local `Packed::types` table | Never crosses OTA; only a new `Type` variant (`FORMAT` bump) changes `PackedType` |
| **Saved values** | `drip-engine/src/saved/format.rs:5-6`; `live/shape.rs:1-145`; `release/compare.rs:58-76, 150-169` | Already self-describing by field and case name; only `Was.turn` (`bytes.rs:254-266`) was inline in module bytes | Keep name-based saved format; move optional `was` extensions to tagged trailing sections |
| **Tests, `drip check`, `drip sim`** | `drip-compiler/src/show.rs:173-216`; `uses.rs:539-557`; `screens_asked.rs:145-166`; `drip/src/live.rs:944-1095`; `drip/src/sim/run.rs:424-431, 720-750` | Same `drip` binary compiles and runs the test (`UseWarning`, `ScreenWarning`, `SIM_ERROR`, test reports, `Updates.check` 5-slot `Update`) | Never crosses OTA; unit tests in `drip` catch drift within the same binary (`drip bug`/`replay` match `.lines` kept per release in `release/sent/`) |

## 3. The design and alternatives weighed

### Chosen design: per-capability shapes in `List` + fixed IDs + module `needs`

1. **Fixed, permanent numbers and meaning versions.**
   - `OPS` keeps permanent `u8` values (append-only; an instruction never changes its meaning — add a new number instead; removed ops become permanent holes).
   - `LOOK` and its sentinels (`shared`, `mark`, `shader_fill`, `dynamic_fill`) get permanent append-only `u16` IDs; `WHENS` gets permanent bit positions `0..63`; `Settings` gets tagged `(id: u16, value: u32)` pairs for non-default values only.
   - **Same shape, different meaning:** every look field, `when` bit, setting, mini-protocol and engine effect also carries a small **meaning version** starting at `1`, hashed into its 64-bit capability digest. Raise it whenever a capability changes its unit, default, order, grammar or behaviour while keeping the same shape.
2. **Release `List` and module `needs` share one source of truth for engine shapes.**
   - Narrow `Kind::Code` to `FORMAT` (container version only) and add `Kind::Op`, `Kind::Look`, `Kind::Setting` to `release::list::Kind` (older phones already return `NEWER` on unknown `Kind`).
   - Every engine capability (looks, `when` bits, settings, language effects and own effects) carries the same 64-bit digest from `parse_language_caps` in `List` and in module `needs`, and `lacks()` / `has` compare that digest directly. Plugin effects, events and native views keep their typed `Look` + `Shape` comparison.
   - Each build's `List` records all capabilities its engine has; `short_name()` hashes them automatically, so `drip-server` needs no format change. Each release's `List` records **only** what the compiled module actually uses.
   - **When only the engine changed:** `drip release` sends over the air, builds no store app and asks nothing for that reason alone, and prints one plain line that a new app for the store would bring the newer engine.
3. **Module `needs` and build-time engine table give defense in depth.**
   - Append a small `needs` section to `.dripm`: used `WHENS` bitmask (`u64`), used `LOOK` IDs (`[u16]`), and `(effect_name, shape_digest: u64)` for each used engine effect/part (digest of canonical shape, meaning version, referenced `Shape`s, and any mini-protocol tag).
   - `drip-engine/build.rs` generates the engine's sorted `ENGINE_CAPS` table directly from `language.drip` at build time (zero hand-written digests). `decode()` refuses unknown `FORMAT`, opcodes, setting IDs, or trailing tags; `EngineCaps::check_module()` checks `needs` before instruction 0 runs.
4. **Records with more or fewer fields, and new optional arguments.**
   - **Rule:** new fields on built-in records and new optional inputs on engine parts go **only at the end**, with defaults.
   - **Plugin effects.** Append optional inputs only when their defaults keep the old behaviour. Give a change of meaning a new name. The compiler fills defaults for the inputs an older build knows, so even a changed default there reaches the plugin.
   - For each build, compare the shorter signature with the build's list, including input names, order, types, private marks and result. Drop the tail only when all calls use its plain defaults. If a call needs more, try the fallback of `has` first. The module and signed list use one signature per call. The phone still checks exact equality. Engine effects, views and looks stay strict.
   - **Saved values stay compatible:** the phone keeps users' saved values across every update, including values saved by version 17 modules.
5. **Plain one-sentence errors and `has`.**
   - When an older build lacks a used capability, `drip release` prints one plain sentence naming what is missing, `file:line:col`, and what to do — **with no numbers or digests**, e.g.:
     `chart.drip:18:5: build 4 doesn't have \`canvas\`; wrap it in \`if has canvas { .. } else { .. }\` or send a new app to the store.`
   - Extend `has` (evaluated at compile time against `can`, dead branch stripped) where a fallback makes sense: built-in views (`canvas`, `labels`, `arranged`), `shader`, `look.<field>` (e.g. `if has look.border_dash { box(border_dash: 4) { .. } } else { box(border: 1) { .. } }`), `Display.use`, `scroll.past`, `scroll.show`, `hold`, `on.back`, `scroll.turned`, `slip`. Do **not** expose raw opcodes, `FORMAT`, or declarative `app.drip` settings to `has`.
6. **What stays strict, and when `FORMAT` still goes up.**
   - **Always strict:** VM type/register-state checks (`drip-code/src/check.rs`), exact `Value::Record` widths in `drip-vm`, enum slot packing (`lower/types.rs`), unknown `Settings` IDs or trailing sections (never silently ignore a limit or rule), permissions and web hosts.
   - **`FORMAT` (replacing `VERSION`) bumps only for:** incompatible changes to mandatory module framing or `Type`/`Is` tags, verifier rule changes that alter safety, or changes to enum/record slot packing baked into native plugins (`the_places_of_values_stay`).

### Alternatives weighed

| Design | Gains | Why not chosen |
|---|---|---|
| **A. Name-based wire everywhere** (string keys in `look.set`, `draw.*`, `Value::Record`, like `saved`) | Field order never matters; no ID registry | Violates Drip's raw 64-bit slot VM (`docs/design.md`); adds string hashing/allocations to every redraw and bloats modules; still cannot fail closed on an unknown look like `clip` without a capability list |
| **B. Monotonic `min_version` + append-only numbers** (single `u32` in module, engine runs `min_version <= E`) | Tiny header (4 bytes), minimal APK code | Breaks on branches/cherry-picks; cannot say *which* feature is missing or drive `has`; cannot detect modified existing shapes (like `Piece.word` or `Brush` gaining a slot) without bumping a breaking floor for all apps |

## 4. Costs

Baselines measured in this repository: shipped sample modules are **27–124 kB** (`docs/release.md:504`), `libdrip.so` is **2.23 MB** and `classes.dex` is **231 kB** (`docs/counts.md:186`), cold-start release setup takes **0.04 ms** median (`docs/release.md:594`) and hashing 1 MB of modules takes **4.1–4.7 ms** (`docs/release.md:200`). Everything below is an **estimate**:

| Area | Estimate | Basis |
|---|---|---|
| **Module bytes (`.dripm`)** | **+200 to +400 B** (~0.3%–1.5%) | `needs` trailer: `u64` `whens` (8 B) + 15–30 `LOOK` IDs (30–60 B) + 20–40 used engine effect digests × 8 B (160–320 B). Default `Settings` is 4 B; 1 custom limit *shrinks* from 53 B to 10 B. Fixed `u16` look IDs add **0 B** (`Ins::Int` is already `i32`) |
| **Release `List` bytes** | **+2 to +4 kB** (build), **+1 to +2 kB** (release) | ~40–80 engine features + built-in `Shape`s; well under the 256 kB `MAX_LIST` limit |
| **Start time (phone)** | **< 10 µs** per start | Check ~20–40 sorted `(name, u64)` digests and ~20–30 `u16` look IDs at load; tagged `Settings` parse < 1 µs; **0 ns** added per frame (`u16` ID maps via dense `const` lookup table) |
| **APK size** | **+6 to +12 kB** in `libdrip.so` (~0.4%), **0 B** in `classes.dex` | ~2–4 kB `.rodata` for static capability table (~78 effects + 41 looks + 13 settings) + ~4–8 kB stripped Rust loader/mapper code; no Kotlin changes |

## 5. Safety is worth more than a saved APK

An engine must **never** run a script it interprets differently than the compiler meant. Two independent fail-closed gates enforce this:

1. **Before download (`List` + `lacks()`):** `drip release` refuses to target an older build, and the phone's `accept()` refuses the signed list before fetching any module.
2. **Before instruction 0 (`decode()` + `Engine::check_needs()`):** even if a `.dripm` arrives without a `List` (tests, `drip run`, or a buggy release tool), unknown `FORMAT`, opcodes, setting IDs, trailing sections, look IDs, `when` bits, or any mismatched 64-bit engine shape digest fail load cleanly (and on a phone trigger rollback to the last good release).

**How tests prove it:**

- **Older-engine vs. newer-module sweep:** from the first commit with `FORMAT` on (and until an older commit exists, by removing capabilities from `EngineCaps` and the build `List` in the test):
  1. *Compatible sweep:* sample apps using only features in the older build's `List` compile with `Way::Air`, pass `accept()`, and run on both engines to identical rendered trees and final state.
  2. *Hostile/incompatible sweep:* one minimal script per new op, look ID, `when` bit, setting ID, engine effect, meaning bump, and changed built-in record/enum must (a) return `Way::Store` naming the feature and `file:line`, (b) be refused by the older engine's `decode()`/`check_module()` even when the `List` is forged, and (c) compile to `Way::Air` and take the `else` branch when wrapped in `if has ...`.
- **Mini-protocol & build-time digest tests:** fixed-example grammar tests pin `ShaderSpec`, `Track`, `Theme`, `stays_words`, `rests_words`, and `phone_table` to their `MINI_PROTOCOLS` tags; `drip-engine/build.rs` derives `ENGINE_CAPS` directly from `language.drip`.

## 6. How a contributor can't get it wrong

- **Adding a pure Drip helper in `language.drip`:** write the function body. Nothing else; tests pass and every existing APK gets it over the air.
- **Adding a `Look` field, `Whens` bit, `Op`, or `Settings` field:** append one entry with the next unused ID at the end of `LOOK_IDS` / `WHENS_BITS` / `OP_DEFS` / `SETTING_IDS` in `drip-code/src/caps.rs` and handle it in `drip-engine`.
  - If forgotten or shifted, `frozen_ids_and_per_capability_shapes_are_guarded` fails naming the exact item and rule.
- **Changing meaning without changing shape (different unit, default, order, or mini-protocol grammar):** raise that item's `meaning` version (from `1` to `2`, ...) in `LOOK_IDS` / `WHENS_BITS` / `SETTING_IDS` / `MINI_PROTOCOLS` / `EFFECT_MEANINGS`. Never change an existing instruction's meaning: add a new opcode number instead.
- **Changing module framing or enum slot packing:** `bytes.rs` golden vectors and `native.rs::the_places_of_values_stay` fail and instruct bumping `FORMAT`.

## 7. Steps to build it

Each step is one commit with its tests:

1. **Freeze IDs, meaning numbers, mini-protocol tests, and split `told.rs` guard (useful on its own).** Give `OP_DEFS`, `LOOK_IDS` (including `shared`, `mark`, `shader_fill`, `dynamic_fill`), `WHENS_BITS`, `SETTING_IDS`, and `MINI_PROTOCOLS` permanent IDs and meaning versions with frozen-ID and fixed-example tests.
2. **Tagged `Settings`, module `needs` trailer, `FORMAT`, and build-time `ENGINE_CAPS`.** Switch `bytes.rs` to `FORMAT` (18), tagged `(u16, u32)` settings, and the trailing `needs` section; generate `ENGINE_CAPS` from `language.drip` in `drip-engine/build.rs` and verify on load; prove saved values from v17 still load.
3. **Real engine shapes in `List`, per-feature `drip release`, and engine-only OTA.** Add `Kind::Op`, `Kind::Look`, `Kind::Setting` and `Look.meaning`; emit real `Look` + `Shape`s for engine effects; report missing capabilities in one plain sentence with no numbers or digests; send OTA with a one-line note when only the engine changed.
4. **Extend `has` to engine capabilities.** Allow `if has canvas`, `labels`, `arranged`, `shader`, `look.<field>`, `Display.use`, `scroll.past`, `scroll.show`, `hold`, `on.back`, `scroll.turned`, `slip` at compile time, stripping dead branches so no op, look ID or effect leaks into older builds' modules; add `has` hints to `drip release` errors.
5. **Prefix lowering for plugin calls** — an empty `query` keeps the old `Http.get` call.
6. **Older-engine compatibility sweep and docs.** Add the reduced-engine vs. newer-module sweep (compatible, forged-list hostile, meaning-bump, and `has` fallback cases) and update `docs/module.md`, `docs/release.md`, and `docs/guide/release.md`.
