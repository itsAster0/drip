package plugin.apps_android

import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import drip.plugin.App
import drip.plugin.Error
import drip.plugin.Tries
import java.net.URI
import plugin.apps.Apps

class AppsAnswer(private val app: App) : Apps {
    override fun browser(call: Tries<Unit>, url: String) = open(call) {
        if (url.length > 8192 || !url.startsWith("https://")) return@open null
        val address = runCatching { URI(url) }.getOrNull() ?: return@open null
        if (address.host == null || address.rawUserInfo != null || address.port !in -1..65535) return@open null
        // Resolve as a browser even if the site has its own app.
        Intent(Intent.ACTION_VIEW, Uri.parse(url)).apply {
            selector = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_APP_BROWSER)
        }
    }

    override fun mail(call: Tries<Unit>, to: String, subject: String, body: String) = open(call) {
        if (to.length > 254 || subject.length > 512 || body.length > 16_000) return@open null
        if (!address.matches(to) || subject.any { it.isISOControl() }) return@open null
        val data = "mailto:${Uri.encode(to, "@")}?subject=${Uri.encode(subject)}&body=${Uri.encode(body)}"
        Intent(Intent.ACTION_SENDTO, Uri.parse(data))
    }

    override fun dial(call: Tries<Unit>, number: String) = open(call) {
        if (number.length > 64 || !phone.matches(number)) return@open null
        Intent(Intent.ACTION_DIAL, Uri.fromParts("tel", number, null))
    }

    override fun map(call: Tries<Unit>, place: String) = open(call) {
        if (place.length > 512 || place.isBlank() || place.any { it.isISOControl() }) return@open null
        Intent(Intent.ACTION_VIEW, Uri.parse("geo:0,0?q=${Uri.encode(place)}"))
    }

    private fun open(call: Tries<Unit>, make: () -> Intent?) = call.main {
        val screen = app.activity ?: return@main call.fail(Error.Denied)
        val intent = make() ?: return@main call.fail(Error.Failed("Check the details for the other app"))
        try {
            screen.startActivity(intent)
        } catch (_: ActivityNotFoundException) {
            return@main call.fail(Error.Failed("No app on this phone can do that"))
        } catch (_: SecurityException) {
            return@main call.fail(Error.Denied)
        }
        call.done(Unit)
    }

    private val address = Regex("[a-zA-Z0-9._+-]+@[a-zA-Z0-9-]+([.][a-zA-Z0-9-]+)+")
    private val phone = Regex("[+]?[0-9][0-9 ()-]*")
}
