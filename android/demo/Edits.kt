package drip.demo

import android.os.Handler
import android.os.Looper
import android.view.Choreographer
import drip.engine.Engine
import java.io.DataInputStream
import java.net.InetAddress
import java.net.Socket

/**
 * Gets the app from `tools/android-edit` on the developer's computer, through [port] of `adb reverse`: first the whole app, and then the
 * same again after each edit. Each has its length before it. A byte goes back when the user can see it. This belongs into no app for the store.
 */
internal class Edits(private val engine: Engine, private val activity: DemoActivity, private val port: Int) : Thread("edits") {
    private var socket: Socket? = null

    @Volatile
    private var waits = false

    override fun run() {
        var began = false
        try {
            // Never another machine: whoever sends an app here can do all that the demo may.
            val socket = Socket(InetAddress.getByAddress(byteArrayOf(127, 0, 0, 1)), port).also { this.socket = it }
            val from = DataInputStream(socket.getInputStream())
            while (true) {
                val module = ByteArray(from.readInt()).also(from::readFully)
                waits = true
                if (began) engine.edit(module) else engine.start(module, activity)
                began = true
            }
        } catch (error: java.io.IOException) {
            // The computer has stopped. The app goes on as it is.
            if (!began) activity.failed(error)
        }
    }

    /** The renderer has something new. On the engine's thread. */
    fun given() {
        if (!waits) return
        waits = false
        val main = Handler(Looper.getMainLooper())
        // The renderer works on the main thread, and one frame later the user sees it.
        main.post {
            Choreographer.getInstance().postFrameCallback {
                Thread { runCatching { socket!!.getOutputStream().write(1) } }.start()
            }
        }
    }
}
