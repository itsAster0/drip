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
    override fun browser(call: Tries<Unit>, url: String, most: Long) = open(call) {
        if (url.length > most || !url.startsWith("https://")) throw Invalid("web address")
        val address = runCatching { URI(url) }.getOrNull() ?: throw Invalid("web address")
        // fixed: there are no other ports
        if (address.host == null || address.rawUserInfo != null || address.port !in -1..65535) throw Invalid("web address")
        // Resolve as a browser even if the site has its own app.
        Intent(Intent.ACTION_VIEW, Uri.parse(url)).apply {
            selector = Intent(Intent.ACTION_VIEW, Uri.fromParts("https", "", null)).addCategory(Intent.CATEGORY_BROWSABLE)
        }
    }

    override fun mail(call: Tries<Unit>, to: String, subject: String, body: String, most: Long) = open(call) {
        // fixed: no mail address may be longer
        if (to.length > 254 || !address.matches(to)) throw Invalid("mail address")
        if (subject.length > most || subject.any { it.isISOControl() }) throw Invalid("mail subject")
        if (body.length > most) throw Invalid("mail body")
        val data = "mailto:${Uri.encode(to, "@")}?subject=${Uri.encode(subject)}&body=${Uri.encode(body)}"
        Intent(Intent.ACTION_SENDTO, Uri.parse(data))
    }

    override fun dial(call: Tries<Unit>, number: String) = open(call) {
        // fixed: no number is this long
        if (number.length > 64 || !phone.matches(number)) throw Invalid("phone number")
        Intent(Intent.ACTION_DIAL, Uri.fromParts("tel", number, null))
    }

    override fun map(call: Tries<Unit>, place: String, most: Long) = open(call) {
        if (place.length > most || place.isBlank() || place.any { it.isISOControl() }) throw Invalid("place")
        Intent(Intent.ACTION_VIEW, Uri.parse("geo:0,0?q=${Uri.encode(place)}"))
    }

    private class Invalid(val field: String) : Exception()

    private fun open(call: Tries<Unit>, make: () -> Intent) = call.main {
        val screen = app.activity ?: return@main call.fail(Error.Denied)
        val intent = try {
            make()
        } catch (wrong: Invalid) {
            return@main call.fail(Error.Failed("Check the ${wrong.field}"))
        }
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
