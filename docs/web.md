# Websites in the app

The plugin [`web`](../plugins/web.drip) shows a website with Android's own web view. **It has no Kotlin.** It describes what it wants, and the plugin
[`os`](os.md) does it. How it's used is in [the guide](guide/web.md).

| File | What it is |
|---|---|
| `plugins/web.drip` | The page, its state, what it says, and what an app can tell it |
| `plugins/webkit.drip` | All that `android.webkit` has, written by [tools/os](../tools/os). An app gets only what it uses |
| `plugins/os` | The bridge, with the class that Android wants for a `WebViewClient` |

## Answers of your own

`client:` and `chrome:` of a page take answers to what Android calls, and they come before those of `web`. This one gives a file from the app in place of
the server's:

```
use os
use web
use webkit

let own = webkit.when_should_intercept_request_view_request((it, request) => os.Does {
  only_if: os.same(request.web_resource_request_get_url().uri_get_path(), .Words("/logo.svg"))
  give: webkit.new_web_resource_response(
    "image/svg+xml",
    "utf-8",
    os.make("java.io.ByteArrayInputStream.new(byte[])", [.Words("<svg/>")])
  ).it
})

screen Portal() { web.page("https://portal.example.com", client: [own]) }
```

Android waits for such an answer on a thread of its own, so it's a description and no function of the app.

## What it keeps to

- **Only named sites open in a page.** The bridge compares the whole address with a pattern, because Android waits for that answer. So neither
  `https://site.com@other.com` nor `https://site.com.other.com` passes for `site.com`.
- **A link is refused when Android asks, and everything else when the request goes out.** Android doesn't ask before a form goes to another site. The page
  then gets the status 204, with which it stays as it is. This guard comes before the answers of the app.
- Scripts, styles and messages only go to these sites. A frame inside of a page can be from anywhere, gets none of them and can't pass for the app.
- Files of the phone, content of other apps, and unsafe parts in a safe page are off. An app can turn them on in `settings`.
- A wrong certificate always ends the load.
- **A file from another app that leads into this app is taken as none**, because that app wrote the address and not the user.
- Android ends the process of a page when memory is short, and would end the app too. Here the page says `.Lost`, and `web.reload()` makes a new one.

## What Android can't promise

- **`first` can come too late.** Android has no way without a library to run a script before those of the page. For a page that the app has itself (`html`) it is right in
  it. A page of a server waits for the event `drip`.
- **Pages share a process, so every web view of the app has to answer when it ends.** `web` does. One that an app makes with `os` alone needs its own answer to
  `onRenderProcessGone`, or Android ends the app.
- **`headers` go with the first question only.** By default Android adds the app's package name as `X-Requested-With`. On Android 9+, pass `requested_with: []` to `web.page` (or `web.hide_app_name(s)` / `web.requested_with(s, origins)` in `settings:`) to suppress it or restrict it to listed origins without `androidx.webkit`. Older phones and WebViews without the boundary interface ignore it safely.
- `web.send` between two pages reaches nobody. A page that has to hear something says first that it's ready.

## What it costs

An app with one page has 62 kB more in its module, and 13 kB more in an update, which is compressed. The first web view takes Android a moment, as in every app.

## Tests

`happen(Os.heard, web.play(.Outside(url: "https://a.com", tapped: true)))` says in a test of an app what a page would. `calls(Os.tell)` counts what the app
told it.

The emulator's tests ([OsTests.kt](../android/test/OsTests.kt)) use pages that the app itself gives, so they need no network. They look at everything above but
these: a wrong certificate, a page that gets the location, and a camera that is allowed.

## Decisions

| Decision | Reason |
|---|---|
| `settings` is a function that gives steps | `webkit` has a function for each setting already. A record would say the same 60 things again, and would be late with each new Android |
| Steps and answers of your own, and not only what `web` knows | A page often needs one thing more, and that must not need a new plugin |
| `*.example.com` isn't `example.com` | As in `needs`. Whoever wants both writes both |
| Messages over a port, and no object in the page | Android would put an object into every frame of every site |
| An app answers `.Wants`, and no list of sites that may | It can ask the user, or look at which page it is |
