package drip.renderer

import android.content.Context
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import java.nio.ByteBuffer

/** A view that a plugin brings. */
interface PhoneView {
    val view: View

    /** Bytes that only the plugin understands. It's called on the main thread. */
    fun data(bytes: ByteBuffer)
}

/** Makes the view of a plugin. */
typealias PhoneMaker = (Context) -> PhoneView

internal class PhonePart(private val screen: Screen) : FrameLayout(screen.context), Part {
    override var node: Node? = null
    override val access = Access(this, screen)
    private var name: String? = null
    private var inside: PhoneView? = null

    fun show(new: PhoneData) {
        if (name != new.name) {
            removeAllViews()
            name = new.name
            inside = screen.phones.getValue(new.name)(context).also {
                addView(it.view, ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
            }
        }
        inside?.data(ByteBuffer.wrap(new.data))
    }

    override fun recolour() = Unit

    // As in a field: the place is known, so only what is inside is laid out again.
    private var waiting = false

    override fun requestLayout() {
        super.requestLayout()
        if (!waiting && isLaidOut) {
            waiting = true
            postOnAnimation(again)
        }
    }

    private val again = Runnable {
        waiting = false
        if (isLayoutRequested) fill(left, top, width, height)
    }
}
