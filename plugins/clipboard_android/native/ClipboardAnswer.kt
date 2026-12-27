package plugin.clipboard_android

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.os.Build
import android.os.PersistableBundle
import drip.plugin.App
import drip.plugin.Error
import drip.plugin.Tries
import plugin.clipboard.Clipboard

private const val LIMIT = 100_000

class ClipboardAnswer(private val app: App) : Clipboard {
    override fun copy(call: Tries<Boolean>, words: String, secret: Boolean) = call.main {
        val screen = app.activity ?: return@main call.fail(Error.Denied)
        if (words.length > LIMIT) return@main call.fail(Error.Failed("Too much text to copy"))
        val clip = ClipData.newPlainText("", words)
        if (secret && Build.VERSION.SDK_INT >= 33) {
            clip.description.extras = PersistableBundle().apply { putBoolean(ClipDescription.EXTRA_IS_SENSITIVE, true) }
        }
        screen.getSystemService(ClipboardManager::class.java).setPrimaryClip(clip)
        call.done(Build.VERSION.SDK_INT < 33)
    }

    override fun read(call: Tries<String?>) = call.main {
        val screen = app.activity?.takeIf { it.hasWindowFocus() } ?: return@main call.fail(Error.Denied)
        val clip = screen.getSystemService(ClipboardManager::class.java).primaryClip
        // Never follow a URI or turn an intent into text. Drop spans before crossing into the script.
        val words = clip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.text ?: return@main call.done(null)
        if (words.length > LIMIT) return@main call.fail(Error.Failed("Too much text to paste"))
        val plain = words.toString()
        if (!Charsets.UTF_8.newEncoder().canEncode(plain)) return@main call.fail(Error.Failed("Invalid clipboard text"))
        call.done(plain)
    }
}
