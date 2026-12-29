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

    /** It has left the screen, and nothing else comes. Once, on the main thread. */
    fun gone() {}
}

/** One that has other views inside. */
interface PhoneBox : PhoneView {
    /**
     * Gets all of them as one view, once and before the first [data]. The plugin puts it somewhere into its own view, and may move it, clip it
     * and take it out for a while. It's always as large as the part, whatever is around it.
     */
    fun content(view: View)
}

/** Calls a function that was in the data of a view, by its number and with values for the engine. On the main thread. */
typealias PhoneCall = (function: Long, values: ByteBuffer) -> Unit

/** Makes the view of a plugin. */
typealias PhoneMaker = (Context, PhoneCall) -> PhoneView

/** [holds] when other parts are inside. Then it's in a [HolderPart]. */
internal class PhonePart(private val screen: Screen, holds: Boolean = false) : FrameLayout(screen.context), Part {
    override var node: Node? = null
    override val access = Access(this, screen)
    private var name: String? = null
    private var inside: PhoneView? = null
    private var last: PhoneData? = null
    val content = if (holds) Content(screen, this) else null

    init {
        if (holds) clipChildren = false
    }

    fun show(new: PhoneData) {
        last = new
        if (name != new.name) {
            build(new.name)
        }
        inside?.data(ByteBuffer.wrap(new.data))
    }

    private fun build(viewName: String) {
        content?.leave()
        removeAllViews()
        gone()
        name = viewName
        val call: PhoneCall = { function, values -> node?.let { screen.events.called(it, function, values) } }
        inside = screen.phones.getValue(viewName)(screen.phoneContext(), call).also {
            if (content != null) (it as? PhoneBox)?.content(content)
            addView(it.view, ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
        }
    }

    /** Rebuilds the native plugin view with the updated scaled context when display size changes while running. */
    fun rescale() {
        val current = last ?: return
        build(current.name)
        inside?.data(ByteBuffer.wrap(current.data))
        if (isLaidOut) fill(left, top, width, height)
    }

    /** Also when the renderer closes, and then nothing resets this. */
    fun gone() {
        inside?.also { inside = null }?.gone()
    }

    override fun recolour() {
        content?.let(screen::recolour)
    }

    override fun reset() {
        super.reset()
        last = null
        name = null
        gone()
        content?.let {
            it.leave()
            screen.drop(it)
            removeAllViews()
        }
    }

    override fun onMeasure(width: Int, height: Int) {
        content?.fit(MeasureSpec.getSize(width), MeasureSpec.getSize(height))
        super.onMeasure(width, height)
    }

    // As in a field: the place is known, so only what is inside is laid out again.
    private var waiting = false

    override fun requestLayout() {
        forceLayout()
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

/** A box whose children are inside the view of a plugin. To everything else it's a box like any other. */
internal class HolderPart(screen: Screen) : BoxPart(screen) {
    private val phone = PhonePart(screen, holds = true).also(::addView)

    override var node: Node?
        get() = phone.node
        set(value) {
            phone.node = value
        }

    fun show(new: PhoneData) {
        phone.show(new)
        // Now and not in the next frame, or what is inside would come after the rest.
        if (isLaidOut && phone.isLayoutRequested) phone.fill(0, 0, width, height)
    }

    override fun put(view: View, index: Int) = phone.content!!.put(view, index)

    override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) = phone.fill(0, 0, right - left, bottom - top)
}

/** What a [HolderPart] holds, as the one view that a plugin gets. The plugin decides where it is, and the engine what is in it. */
internal class Content(screen: Screen, val phone: PhonePart) : Group(screen) {
    override val access = Access(this, screen)
    private var wide = 0
    private var tall = 0

    override val covers get() = (phone.parent?.parent as? Part)?.covers == true

    override fun recolour() = Unit

    fun fit(width: Int, height: Int) {
        if (width == wide && height == tall) return
        wide = width
        tall = height
        // A view between them may ask with the same limits as before, and Android would answer that with the old size.
        var step: View = this
        while (step !== phone) {
            step.forceLayout()
            step = step.parent as? View ?: return
        }
    }

    override fun onMeasure(width: Int, height: Int) = setMeasuredDimension(wide, tall)

    /** Unlike in other groups, what is around it is Android's own. Nothing inside asks for this. */
    override fun requestLayout() {
        forceLayout()
        parent?.requestLayout()
    }

    override fun onDetachedFromWindow() {
        super.onDetachedFromWindow()
        screen.contentLeft()
    }

    fun leave() {
        (parent as ViewGroup?)?.removeView(this)
    }
}
