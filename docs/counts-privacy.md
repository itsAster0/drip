# Privacy page and Google Play Data Safety texts for `counts`

> **This page is a help, not legal advice.** Check what laws and store rules apply to your app, your users and your hosting setup before publishing.

## Before you choose a setting

- **Default sends without asking:** with the defaults (`phones: .Month`, `ask: false`), the app sends counts and a monthly app-scoped id without asking first. In countries or regions where you must ask before sending analytics or device identifiers, set `ask: true` (and ask before calling `Counts.allow(true)`) or set `phones: .Off`. You decide what fits your app.
- **IP addresses and proxies:** `drip-server` keeps and logs no IP address, **but any proxy, CDN, load balancer or host in front of it sees each request's IP address and may log it** unless you disable or strip IP logging there. Say so honestly on your privacy page if your host logs IPs.
- **Small user sets:** for up to 256 phones in a day/release or month, the server keeps 64-bit hashes of each `id` to count distinct phones accurately. Anyone who has both the server's files and a specific phone's `id` could check whether that phone was in a small set.
- **An id of the app's own:** if the app calls `Counts.set_id`, the app chooses that id instead of the phone's random one. It isn't proven — anybody can send one — so use it for showing, never for access, and ask people first where the law says so. The server counts it as a phone and keeps its 64-bit hash in the same small-set sketches as the other ids, while the id itself is written nowhere else; somebody who has the files and guesses an id can check whether it is in a small set.

## Privacy page text (copy and adapt)

Replace `[App Name]` and `[your server / host]` with your own details. If your host or CDN logs IP addresses, add a sentence stating how long those server access logs are kept.

### When `phones: .Off`

> **[App Name] usage and crash counts.**
> To find bugs and keep the app reliable, [App Name] sends small daily counts of app starts, script bugs (location codes only, never your data or messages), crashes, early exits, memory warnings and rough usage bands, and rolled-back updates to [your server / host] over HTTPS. No user account, name, personal content, device identifier, advertising ID or phone model is sent. Our count server does not store IP addresses; [note here whether your web host/CDN keeps temporary network access logs]. Counts are kept in aggregated form for up to 90 days.

### When `phones: .Month` (default)

> **[App Name] usage and crash counts.**
> To count active installs and find bugs, [App Name] sends small daily counts of app starts, script bugs (location codes only, never your data or messages), crashes, early exits, memory warnings and rough usage bands, and rolled-back updates to [your server / host] over HTTPS. It includes a random app-scoped identifier derived from Android Keystore (or a local random key if Keystore is unavailable) that changes automatically every calendar month, is never backed up, and cannot identify you across other apps. No user account, name, personal content, hardware ID (`ANDROID_ID`, IMEI), advertising ID or phone model is sent. Our count server stores only aggregated totals and privacy-preserving counts (up to 90 days) and does not store IP addresses; [note here whether your web host/CDN keeps temporary network access logs].

### When `phones: .Always`

> **[App Name] usage and crash counts.**
> To count active installs and find bugs, [App Name] sends small daily counts of app starts, script bugs (location codes only, never your data or messages), crashes, early exits, memory warnings and rough usage bands, and rolled-back updates to [your server / host] over HTTPS. It includes a random app-scoped identifier derived from Android Keystore (or a local random key if Keystore is unavailable) that stays the same until you uninstall the app, clear its data or turn counts off, and cannot identify you across other apps. No user account, name, personal content, hardware ID (`ANDROID_ID`, IMEI), advertising ID or phone model is sent. Our count server stores only aggregated totals and privacy-preserving counts (up to 90 days) and does not store IP addresses; [note here whether your web host/CDN keeps temporary network access logs].

### Add this sentence when `ask: true` or when you offer a toggle

> You can turn these counts off at any time in the app's settings. Turning them off stops collection immediately, clears any unsent counts, and deletes the local identifier and Keystore key from your phone.

## Google Play Data Safety form

These answers cover **only** what the `counts` plugin sends. Include any other data your app collects separately.

| Play form question | `phones: .Off` | `phones: .Month` | `phones: .Always` |
|---|---|---|---|
| Collects or shares user data? | **Yes** (collected) | **Yes** (collected) | **Yes** (collected) |
| Encrypted in transit? | **Yes** (HTTPS only) | **Yes** (HTTPS only) | **Yes** (HTTPS only) |
| Shared with third parties? | **No** (unless sent to a third-party host) | **No** (unless sent to a third-party host) | **No** (unless sent to a third-party host) |
| **App info and performance -> Crash logs** | Collected (bug places, crashes, undone releases) | Collected (bug places, crashes, undone releases) | Collected (bug places, crashes, undone releases) |
| **App info and performance -> Diagnostics** | Collected (starts, bad starts, early exits, memory bands and limits) | Collected (starts, bad starts, early exits, memory bands and limits) | Collected (starts, bad starts, early exits, memory bands and limits) |
| **Device or other IDs** | **Not collected** | **Collected** (monthly app-scoped id) | **Collected** (app-scoped id until uninstall/clear/opt-out) |
| Purpose of collected data | App functionality, Analytics | App functionality, Analytics | App functionality, Analytics |
| Optional vs required (`ask: false`, no toggle) | Required | Required | Required |
| Optional vs required (`ask: true` or toggle via `Counts.allow`) | **Optional** (user can choose) | **Optional** (user can choose) | **Optional** (user can choose) |
| Data deletion | Local unsent queue cleared by `Counts.allow(false)` or uninstall; server keeps only aggregated totals (default 90 days, no user profile) | Same, plus `Counts.allow(false)` or uninstall/clear data deletes local salt and Keystore key immediately | Same, plus `Counts.allow(false)` or uninstall/clear data deletes local salt and Keystore key immediately |

> **Reminder:** if you set `ask: false` with `phones: .Month` or `.Always` and provide no opt-out toggle, mark the collected types as **Required**, and check whether local consent laws require `ask: true` before sending.
