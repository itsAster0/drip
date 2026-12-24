package drip.engine

import android.os.Looper
import android.view.View
import drip.plugin.Plugins
import drip.plugin.Slots
import drip.renderer.PhoneBox
import drip.renderer.PhoneMaker
import java.nio.ByteBuffer
import java.nio.ByteOrder

/** The native views of the plugins, for `Renderer`. */
fun Plugins.phones(): Map<String, PhoneMaker> = views.mapValues { (_, make) ->
    { _, call ->
        val made = make(app) { function, inputs ->
            // Here and now, because it can be a list that the view goes on to change.
            val bytes = Bytes().values(inputs.toList()).take()
            if (Looper.myLooper() == Looper.getMainLooper()) call(function, bytes) else app.main { call(function, bytes) }
        }
        object : PhoneBox {
            override val view = made.view
            override fun content(view: View) = made.content!!(view)
            override fun data(bytes: ByteBuffer) = made.show(Slots(bytes.order(ByteOrder.LITTLE_ENDIAN).values().toMutableList()))
        }
    }
}
