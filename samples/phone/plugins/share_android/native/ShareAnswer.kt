package plugin.share_android

import android.content.Intent
import drip.plugin.App
import drip.plugin.Error
import drip.plugin.Tries
import plugin.share.Share

class ShareAnswer(private val app: App) : Share {
    override fun send(call: Tries<Unit>, words: String, title: String, most: Long) = call.main {
        // A job runs without a screen.
        val activity = app.activity ?: return@main call.fail(Error.Denied)
        if (words.length > most) return@main call.fail(Error.Failed("This is too long to share"))
        val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, words)
        activity.startActivity(Intent.createChooser(send, title.ifEmpty { null }))
        call.done(Unit)
    }
}
