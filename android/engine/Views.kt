package drip.engine

import drip.plugin.Plugins
import drip.renderer.PhoneMaker
import drip.renderer.PhoneView
import java.nio.ByteBuffer

/** The native views of the plugins, for `Renderer`. */
fun Plugins.phones(): Map<String, PhoneMaker> = views.mapValues { (_, make) ->
    { _ ->
        val made = make(app)
        object : PhoneView {
            override val view = made.view
            private var last: String? = null

            override fun data(bytes: ByteBuffer) {
                val data = ByteArray(bytes.remaining()).also(bytes::get).decodeToString()
                // The renderer also calls this when only the size is another one.
                if (data != last) made.data(data)
                last = data
            }
        }
    }
}
