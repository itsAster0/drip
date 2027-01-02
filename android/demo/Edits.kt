package drip.demo

import android.os.Handler
import android.os.Looper
import android.view.Choreographer
import drip.engine.Engine
import java.io.DataInputStream
import java.io.DataOutputStream
import java.net.InetAddress
import java.net.Socket
import java.util.concurrent.Executors

/**
 * Gets the app from `tools/android-edit` on the developer's computer, through [port] of `adb reverse`: first the whole app, and then the
 * same again after each edit. Each message carries module bytes and optional `.lines` bytes, each with its length before it. Byte `1` goes
 * back when the user can see the frame, and `2` followed by a length-prefixed UTF-8 message carries warnings. Never in a store build.
 */
internal class Edits(private val engine: Engine, private val activity: DemoActivity, private val port: Int) : Thread("edits") {
    @Volatile
    private var out: DataOutputStream? = null
    private val sender = Executors.newSingleThreadExecutor()

    @Volatile
    private var waits = false

    override fun run() {
        var began = false
        try {
            // Never another machine: whoever sends an app here can do all that the demo may.
            val socket = Socket(InetAddress.getByAddress(byteArrayOf(127, 0, 0, 1)), port)
            out = DataOutputStream(socket.getOutputStream())
            val from = DataInputStream(socket.getInputStream())
            while (true) {
                val module = ByteArray(from.readInt()).also(from::readFully)
                val linesLen = from.readInt()
                val lines = if (linesLen > 0) ByteArray(linesLen).also(from::readFully) else null
                waits = true
                if (began) engine.edit(module, lines) else engine.start(module, activity, lines)
                began = true
            }
        } catch (error: java.io.IOException) {
            // The computer has stopped. The app goes on as it is.
            if (!began) activity.failed(error)
        } finally {
            out = null
            sender.shutdown()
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
                send { writeByte(1); flush() }
            }
        }
    }

    /** Forwards a developer warning to `tools/android-edit` off the engine thread. */
    fun said(what: String) {
        val bytes = what.encodeToByteArray()
        send {
            writeByte(2)
            writeInt(bytes.size)
            write(bytes)
            flush()
        }
    }

    private fun send(write: DataOutputStream.() -> Unit) {
        val stream = out ?: return
        runCatching { sender.execute { runCatching { stream.write() }.let {} } }.let {}
    }
}
