# Switches

A developer can change a value without making a release. **Everyone can read every value and change it on their own phone.**
Keep secrets and checks for permission, prices and payments on the service that does the work.

## In the app

```
use switches.of(Flags) as flags
use switches.live(Alerts) as alerts

enum SortBy { Recent, Nearest }
type Flags { new_list: bool = false, rows: int = 12, scale: num = 1.0, heading: text = "Stops", order: SortBy = .Recent }
type Alerts { pause_orders: bool = false }

screen Home() {
  column {
    text(flags.heading())
    if flags.new_list() { text("New list") }
    if alerts.pause_orders() { text("Orders paused") }
  }
}
```

| Decision | Reason |
|---|---|
| [Generate names](spec.md#names-made-from-a-type) from a record. Each field makes a function with no inputs | The compiler checks the spelling and result type. Drawing reads state without waiting or making a record |
| `of` for the next engine start, `live` for the next answer | The list stays still under a finger. Only the app can opt a field into changing while shown |
| The field name alone is the public name, across the app and its channels | Moving a declaration or joining `beta` keeps the same value and share. Use a fresh name for a different meaning |
| The [release list](release.md#the-list) carries the defaults of that module | The slip already names each list, including one only in a store build. A repair brings the old declarations back with its code |
| One public file per app, replaced whole | A phone asks once, even outside every share. Taking a name out returns it to the default of each release |
| Select by `use` ([size and timing](counts.md#measurements)) | No switch code, class, permission, saved value, list bytes, timer or request in an app without it |

### What the build checks

The maker takes a plain record. Every field needs a build-time default of one of the five kinds above.
Refuse private values, keys, aliases, record rules, non-finite numbers and enums with inputs or error messages.
The build evaluates each default once. The getter uses that same constant. No state, effect or choice by build can supply it.
Use the qualified names of enum types and cases, never their positions. Reordering cases then changes nothing.

For any plugin, a generated `pub let release_<name>` publishes that constant to the list under the plugin's name.
The compiler supplies the maker's name, type and checked value. Only these explicit exports in generated plugin files count.
Repeated imports of one generated file count once. Reject duplicate names within a plugin, including across `of` and `live`.
Check limits in the build and again when reading. No new instruction or native interface per switch.

## Bytes

All lengths count bytes. Integers are little-endian. `S` is a nonempty UTF-8 name with a one-byte length in front.
Field, maker, plugin and case names are Drip identifiers up to 64 bytes. A qualified enum name takes up to 255 bytes.
`V` is a one-byte kind and a `u16` length followed by exactly that many bytes.

| Kind | Contents of V after the length |
|---|---|
| 1 bool | One byte, 0 or 1 |
| 2 int | Signed 64 bits |
| 3 num | Finite IEEE 754 binary64 |
| 4 text | UTF-8, 0 to 1,024 bytes |
| 5 enum | S qualified type, S case |

**At release time** append nothing without exports. Otherwise append `DPL1` (ASCII), `u16` bytes remaining in this section, `u16` count, then
S plugin, S field, S maker and V default per entry, in strictly increasing (plugin, field) byte order.
For kind 5 only, append the number of cases in one byte (1–64) and their S names in strictly increasing byte order.
The default must be among them. At most 128 entries and 64 KiB for the section, within the 256 KiB list limit.
The list signature covers it. The server, dashboard and release slips use `List::decode`. Kotlin forwards bytes unchanged to Rust.
`List::for_phone` checks framing for bundled and downloaded lists and skips the contents. No defaults affect eligibility or the build's short name.

**At a look** send `GET /ext/switches/<app>` under the server base, with `Host`, `User-Agent: drip` and `Accept-Encoding: identity`.
No query, body, cookies, credentials, validators or other app headers. HTTP framing, connection headers and TLS depend on the transport.
HTTPS only (loopback HTTP for tests), no redirects, 10 s connect and read timeouts by default (`switches.wait`). Reuse the update connection when the host keeps it open.
A complete 200 body is ASCII `DSW1`, a `u16` count (0–128), then these entries in strictly increasing name byte order, with nothing after them.

| Entry, in order | Bytes |
|---|---|
| Name | S field |
| Audience | One byte share 0–100, `u16` rule length 0–1,024, canonical UTF-8 [release rule](release.md#channels-and-shares). Empty fits all |
| Override | V |

An empty answer is six bytes. One `new_list` boolean at 10% without a rule takes 22 bytes including the header.
Bound the stream at 64 KiB even without a length. Check lengths before cutting or allocating. Reject a cut, oversized,
duplicate, unordered or otherwise unframed file. A timeout, any other status (even 404) or a rejected file leaves the last answer alone.
Within a framed entry, a bad share, rule, kind or value drops just that entry. Test random bytes and every cut.

## On the phone

Use the same public hooks as `counts`. The Android answer registers with `early: true` and `App.observe(AppObserver)`.
Use `AppInfo.id` and `AppInfo.server`. Fetch in `onSync` after an update look finishes, even one with no release.
Wait for `onShown` and `Switches.begin()` from `on App.active` in the running module. Remember one earlier look.
Headless jobs read the same saved values and never fetch. No network or extra file read on the path to the first screen.
Run off the UI and engine threads. Allow one request at a time and discard replies for an ended engine or replaced source.
Nothing here changes the result of an update look, marks a release good or bad, or delays its repair.

Use every update look by default. `settings switches { every: 6h  wait: 15s }` skips timed looks that come sooner while the app stays in memory (`switches.every`) and changes the 10 s timeout (`switches.wait`). A [new server revision](server.md#live-checks) bypasses that wait.
A new start and a failed look always ask again. The server is that of the releases, and without one nothing is asked. An app may pick its own native answer.

Give every plugin `App.fits(key, share, rule)` using local release facts, `Rule::parse_wire` and `Rule::fits`.
All clauses must fit, one value per clause suffices, and an unknown word fails. Even 100% needs the rule.
For 1–99%, take the first eight bytes of SHA-256 of the release chance bytes followed by the plugin's key.
Here the key is ASCII `switch`, a zero byte and the UTF-8 field name. Read the eight hash bytes as a little-endian u64. Include if its remainder modulo 100 is below the share.
Use the same persisted random number even without channels. If it can't be kept, skip partial shares. Zero includes nobody.
Growing a share keeps earlier phones. No phone fact, number or match result leaves the phone.
The chance is independent of counts and its id. Switches work with `ask: true` before consent.

Send the whole matching map in one `Switches.changed` event. Keep tagged values in `saved(in: .device)` and take
a `state` copy from that map before `main`. Ordinary getters read the copy. Live getters read the saved map. Recheck kind, enum type
and case on each read. Missing or wrong means this release's default, with no conversions. A good empty answer clears all.
Offline, the last decision stands until another good look. To escape a gone server, ship a new name and drop the old one.
Rotation, resume and jobs in this engine keep the copy. Workers take its value as an input, since they can't read state.
Live reads agree within an event until it waits. Another event can then change the answer. Test with `happen` and `earlier`.

## On the server

`drip switch app.drip new_list on --share 10 --for "android 12.."` and the [dashboard](server.md#switches) use the same login and preview.
`drip switch app.drip` lists defaults, cases, timing and which releases declare each name. Add `--json` for scripts.
The server indexes the checked lists by name. It accepts values from the newest release only and refuses conflicting declarations.
It marks older names, allows clearing them and shows which releases fall back. It cannot tell how many still run.
Each name has one override, initially for all at once, with the same [plans, rules, hours and moments](server.md#which-phones-and-when) as releases.
Changing only the share keeps the rule and hours. A new value replaces the old one when it begins. Outside the audience the code counts.
`--cancel` removes a waiting change. `--stop` removes the override, plan and waiting change at any hour.
The server reserves space for the larger of each name's current and waiting entries. It publishes the complete file even when empty.

The command sends a login POST to `/api/<app>/changes` with `seen <decimal log count>\n` then one change.
Encode it as `switch <name> <action> <value> <plan>` with single spaces and no final newline. Actions are `set`, `stop`, `cancel`.
For `set` use lowercase hex of V and of UTF-8 `Rollout::encode()` (shares, rule, hours, moment). Otherwise use two `-` fields.
The server alone logs `begin` and `step` with two `-` fields. Changes use the same log, 409 conflict reply and recovery as channels.

**Unsigned data.** Any login can change any app's switches. Whoever controls the server can also bypass the log, lie to
one client, replay old values or withhold changes indefinitely. A proxy sees addresses and timing. App behaviour can reveal a match.
They can trigger any path the developer put behind a switch, including a bug. They gain no signing key or new instructions.
Validate inputs where used. A live switch can take a whole look interval or longer to arrive and can never enforce a lock.
