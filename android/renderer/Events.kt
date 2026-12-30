package drip.renderer

import java.nio.ByteBuffer
import java.nio.ByteOrder

/** Writes what the user did. One block of memory is enough, because events come one after another on the main thread. */
internal class Events(private val deliver: (ByteBuffer) -> Unit) {
    private var bytes = ByteBuffer.allocateDirect(256).order(ByteOrder.LITTLE_ENDIAN)

    private var closed = false

    private fun start(kind: Int): ByteBuffer {
        bytes.clear()
        return bytes.put(kind.toByte())
    }

    private fun ByteBuffer.bool(value: Boolean) = put(if (value) 1 else 0)

    private fun ByteBuffer.send() {
        flip()
        if (!closed) deliver(this)
    }

    fun close() {
        closed = true
    }

    fun tap(node: Node, x: Float, y: Float) = start(1).putInt(node.id).putFloat(x).putFloat(y).send()
    fun long(node: Node) = start(2).putInt(node.id).send()

    fun drag(node: Node, state: Int, x: Float, y: Float, speedX: Float, speedY: Float, fromX: Float, fromY: Float) =
        start(3).putInt(node.id).put(state.toByte()).putFloat(x).putFloat(y).putFloat(speedX).putFloat(speedY)
            .putFloat(fromX).putFloat(fromY).send()

    fun scrolled(node: Node, x: Int, y: Int) = start(4).putInt(node.id).putInt(x).putInt(y).send()

    private fun room(size: Int) {
        if (bytes.capacity() < size) bytes = ByteBuffer.allocateDirect(size * 2).order(ByteOrder.LITTLE_ENDIAN)
    }

    fun typed(node: Node, run: Int, text: CharSequence) {
        val value = text.toString().toByteArray()
        room(value.size + 13)
        start(5).putInt(node.id).putInt(run).putInt(value.size).put(value).send()
        // It can have been a password.
        for (i in 0 until value.size + 13) bytes.put(i, 0)
    }

    fun submit(node: Node) = start(6).putInt(node.id).send()
    fun focus(node: Node, on: Boolean) = start(7).putInt(node.id).bool(on).send()
    fun back() = start(8).send()

    fun window(window: Window) {
        val bytes = start(9).putInt(window.width).putInt(window.height).putFloat(window.unit).putFloat(window.fontScale)
        bytes.putInt(window.left).putInt(window.top).putInt(window.right).putInt(window.bottom).putInt(window.keyboard)
        bytes.bool(window.dark).bool(window.lessMotion).bool(window.mirrored).putInt(window.shortSide).send()
    }

    fun rests(node: Node, place: Int) = start(11).putInt(node.id).putShort(place.toShort()).send()

    /** The pager has come all the way to this page. */
    fun stands(node: Node, place: Int) = start(20).putInt(node.id).putShort(place.toShort()).send()

    fun link(node: Node, link: Int) = start(12).putInt(node.id).putShort(link.toShort()).send()
    fun zoomed(node: Node, scale: Float) = start(16).putInt(node.id).putFloat(scale).send()
    fun backs(on: Boolean, fromRight: Boolean) = start(14).bool(on).bool(fromRight).send()
    fun arrives(node: Node) = start(15).putInt(node.id).send()
    fun offer(node: Node, which: Int) = start(13).putInt(node.id).put(which.toByte()).send()

    fun called(node: Node, function: Long, values: ByteBuffer) {
        room(values.remaining() + 13)
        start(17).putInt(node.id).putLong(function).put(values).send()
        // As in a field.
        for (i in 0 until bytes.limit()) bytes.put(i, 0)
    }

    fun pictured(node: Node, width: Int, height: Int) = start(10).putInt(node.id).putInt(width).putInt(height).send()

    fun passed(node: Node, which: Int, past: Boolean) = start(18).putInt(node.id).putShort(which.toShort()).bool(past).send()
    fun slipped(node: Node, away: Boolean) = start(19).putInt(node.id).bool(away).send()
    fun selected(node: Node, run: Int, from: Int, to: Int) = start(21).putInt(node.id).putInt(run).putInt(from).putInt(to).send()
    fun touched(node: Node, down: Boolean, x: Float, y: Float) = start(22).putInt(node.id).bool(down).putFloat(x).putFloat(y).send()
    fun tappedTwice(node: Node, x: Float, y: Float) = start(23).putInt(node.id).putFloat(x).putFloat(y).send()

    fun dropped(node: Node, words: String) {
        val value = words.toByteArray()
        room(value.size + 9)
        start(24).putInt(node.id).putInt(value.size).put(value).send()
        for (i in 0 until value.size + 9) bytes.put(i, 0)
    }

    fun strokes(node: Node, xs: FloatArray, ys: FloatArray, forces: FloatArray, times: IntArray, count: Int) {
        room(7 + count * 16)
        val out = start(25).putInt(node.id).putShort(count.toShort())
        for (at in 0 until count) {
            out.putFloat(xs[at]).putFloat(ys[at]).putFloat(forces[at]).putInt(times[at])
        }
        out.send()
    }

    fun captured(token: Int, ok: Boolean, text: String) {
        val value = text.toByteArray()
        room(value.size + 10)
        start(26).putInt(token).bool(ok).putInt(value.size).put(value).send()
    }
}

/** What the engine has to know about the window. */
internal data class Window(
    val width: Int,
    val height: Int,
    val unit: Float,
    val fontScale: Float,
    val left: Int,
    val top: Int,
    val right: Int,
    val bottom: Int,
    val keyboard: Int,
    val dark: Boolean,
    val lessMotion: Boolean,
    val mirrored: Boolean,
    val shortSide: Int,
)
