package plugin.links_android

import android.content.Context
import android.util.Base64
import drip.plugin.App
import drip.plugin.Call
import java.security.SecureRandom
import javax.crypto.Mac
import javax.crypto.spec.SecretKeySpec
import plugin.links.Links

class LinksAnswer(private val app: App) : Links {
    /** Made once for each phone. Without it, trying all numbers of students would show whose link it is. */
    private val key by lazy {
        val kept = app.context.getSharedPreferences("drip.links", Context.MODE_PRIVATE)
        // fixed: the length of a key for this method
        val text = kept.getString("key", null) ?: Base64.encodeToString(ByteArray(32).also(SecureRandom()::nextBytes), Base64.NO_WRAP).also {
            // A link that is written now has to work after the phone has stopped the app.
            kept.edit().putString("key", it).commit()
        }
        SecretKeySpec(Base64.decode(text, Base64.NO_WRAP), "HmacSHA256")
    }

    override fun mark(call: Call<String>, account: String) = call.work {
        val mark = synchronized(this) { Mac.getInstance("HmacSHA256").run { init(key); doFinal(account.toByteArray()) } }
        // fixed: no two accounts of one phone get the same, and a link stays short
        call.done(Base64.encodeToString(mark, 0, 12, Base64.URL_SAFE or Base64.NO_WRAP))
    }
}
