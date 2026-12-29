# Websites in the app

With `use web`, `web.page(url)` shows a website. Its look, its scripts and where it may go are all in Drip, so an update over the air can change them.

```
use web

let SITE = "https://portal.example.com"

state now = web.Now { }

screen Portal() {
  column(width: .fill, height: .fill) {
    if now.loading { progress(now.progress / 100) }
    if let trouble = now.trouble { button("Try again") { web.reload() } }
    web.page(
      "{SITE}/home",
      inside: ["*.example.com"],
      css: "header \{ display: none }",
      last: "document.querySelector('main')?.scrollIntoView()",
      settings: s => [s.set_text_zoom(120)]
    ) { it => heard(it) }
  }
  if now.can_back { on back { web.back() } }
}

fn heard(it: web.Said) {
  match it {
    .Changed(new) => { now = new }
    .Outside(url, tapped) => { toast("This link leaves the site") }
    .File(file) => { toast("{file.name} can't be saved here") }
    _ => { }
  }
}

test "the title and the way back" {
  open(Portal())
  happen(Os.heard, web.play(.Changed(now: web.Now { can_back: true })))
  press_back()
  check(calls(Os.tell) == 1)
}
```

- **The plugin says what it uses of Android**, and that goes into the APK. After it, all on this page needs no new one. A file of the app that uses `webkit` itself needs no line for it.
- **Only the site of the address opens in the page, and those in `inside`:** `shop.example.com`, `*.example.com` for all names below it, or `*` for any. Another address comes as `.Outside`, with `tapped` for one that a finger opened. `apps.browser(url)` of the plugin `apps` opens it in the browser.
- `css`, `first` and `last` go into each page of these sites. `css` changes in the open page too. `first` runs as early as Android can, `last` when the page is loaded.
- **`now` says how the page is:** `url`, `title`, `progress`, `loading`, `there`, `can_back`, `can_forward`, and `trouble`, which is `.Silent(code)`, `.Refused(status)`, `.Unsafe` or `.Lost`. After `web.open` one more of the page before can come, so whoever waits for the end waits for `loading: true` first.
- `web.back()` `web.forward()` `web.reload()` `web.stop()` `web.open(url)` `web.mark(words)` and `web.run(script)`, which gives the answer of the script as JSON, work on the page that is on the screen. Two pages at once each need a `name:`, and `web.back("shop")` takes it.
- With `html:` the page shows a text of the app itself in place of a website.

## Messages
With `messages: true` a page of these sites has `drip`:

```js
const begin = () => { drip.send("ready"); drip.hear(words => show(words)); };
if (window.drip) begin(); else addEventListener("drip", begin);
```

`drip.send(words)` comes as `.Message(words)`, and `web.send(words)` goes to `drip.hear`. Frames inside of the page don't get it. **Whoever can write into the page can send anything**, so look at what comes.

## Cookies and signing out
| | |
|---|---|
| `web.cookie(url, "id=1; Secure; HttpOnly")` | Sets a cookie. In the list `before:` of a page it comes before the page loads |
| `web.cookies(url)` | What a server there gets, as a `private text` |
| `web.no_cookies()` | Takes all cookies away. In the list `gone:` that happens when the page leaves the screen |
| `web.forget()` | Takes away everything that pages have left: cookies, storage, files and words of forms |

## More of a page
- **A file that the page asks for** is chosen in Android's own list. Nothing has to be done for it.
- **A film over the whole screen** comes as `.Whole(yes)`. Show `web.whole()` over the page while it's `true`. `web.leave_whole()` ends it.
- **Camera, microphone and location:** with `asks: true` they come as `.Wants(want)`, and `web.allow(want, yes)` answers. The app needs the permission itself. Without `asks` a page gets none of them.
- **Pull to refresh:** `pull_to_refresh(now.loading, () => web.reload()) { web.page(url, touch: .Pulls) }`.

## Everything else that Android can
`webkit` has every function of Android's web view, with its types.

- `settings:` takes any of `WebSettings`, `also:` a list of any other steps, and `Os.tell([web.of().zoom_in()])` does one later.
- `client:` and `chrome:` take answers of your own to what Android calls, before those of `web`. [web.md](../web.md#answers-of-your-own) shows one that gives a file from the app in place of the server's.
- For another class of Android, `drip android <class>` writes such a file. See [os.md](../os.md).
