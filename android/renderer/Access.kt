package drip.renderer

import android.content.ClipData
import android.content.ClipboardManager
import android.os.Build
import android.view.View
import android.view.ViewGroup
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityNodeInfo.AccessibilityAction

/** What a screen reader such as TalkBack hears of a part. */
internal class Access(private val view: View, private val screen: Screen) {
    private var says: Says? = null

    /** It lies over the screen, as a dialog does. */
    val over get() = says?.has(Says.OVER) == true

    /** A departing page or box fading out: invisible to screen readers, Tab and fingers. */
    val exiting get() = says?.run { role == 0 && has(Says.HIDDEN) && has(Says.DISABLED) && label.isEmpty() && value.isEmpty() } == true

    /** The user can do something with it, or could if it weren't off. */
    private val isControl get() = says?.run { role != 0 && role != 5 && role != 6 && role != 10 && !has(Says.HIDDEN) } == true
    private val means get() = says?.run { (role != 0 || label.isNotEmpty()) && !has(Says.HIDDEN) } == true
    val slides get() = says?.role == 8 && (view as? BoxPart)?.slides == true

    private val offers get() = (view as? BoxPart)?.offers.orEmpty()
    private val carries get() = (view as? BoxPart)?.carries.orEmpty()
    private val tip get() = (view as? BoxPart)?.tip.orEmpty()

    /** How much of its width a slider moves next, and how it was before. */
    private var step = STEP
    private var before: String? = null

    /** TalkBack knows a control by the name of Android's own class for it. It has none for a link or a tab. */
    val className: CharSequence?
        get() = when (says?.role) {
            1 -> "android.widget.Button"
            2 -> "android.widget.Switch"
            3 -> "android.widget.CheckBox"
            4 -> "android.widget.RadioButton"
            6 -> "android.widget.ImageView"
            8 -> "android.widget.SeekBar"
            10 -> "android.widget.ProgressBar"
            else -> null
        }

    fun says(new: Says?) {
        val old = says
        says = new
        (view as? BoxPart)?.stopTab()
        if (old == null && new == null) return
        if (new == null) {
            before = null
            if (Build.VERSION.SDK_INT >= 28 && old!!.has(Says.OVER)) From28.pane(view, null)
        }
        view.accessibilityLiveRegion = if (new?.has(Says.LIVE) == true) View.ACCESSIBILITY_LIVE_REGION_POLITE else View.ACCESSIBILITY_LIVE_REGION_NONE
        // These two tell the screen reader by themselves when they change.
        view.contentDescription = new?.label?.ifEmpty { null }
        if (Build.VERSION.SDK_INT >= 30) From30.state(view, new?.value?.ifEmpty { null })
        if (Build.VERSION.SDK_INT >= 28) From28.heading(view, new?.role == 5)
        weigh()
        if (old != null && new != null && (old.state != new.state || Build.VERSION.SDK_INT < 30 && old.value != new.value)) {
            changed(if (Build.VERSION.SDK_INT >= 30) AccessibilityEvent.CONTENT_CHANGE_TYPE_STATE_DESCRIPTION else AccessibilityEvent.CONTENT_CHANGE_TYPE_CONTENT_DESCRIPTION)
        }
    }

    fun copyTo(other: Access) {
        other.says(says)
    }

    /** Whether it is worth a stop. What only decorates isn't. Android decides for boxes that can be tapped. */
    fun weigh() {
        val says = says
        view.importantForAccessibility = when {
            view is BoxPart && view.flight?.source != null && view.flight?.target === view ->
                View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
            says != null && says.has(Says.HIDDEN) -> View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
            says != null && (says.role != 0 || says.label.isNotEmpty()) || view is ScrollPart || tip.isNotEmpty() ||
                !textWords(view).isNullOrEmpty() -> View.IMPORTANT_FOR_ACCESSIBILITY_YES
            else -> View.IMPORTANT_FOR_ACCESSIBILITY_AUTO
        }
    }

    fun fill(info: AccessibilityNodeInfo) {
        val says = says
        if (says != null) {
            info.isCheckable = says.has(Says.CHECKABLE)
            @Suppress("DEPRECATION") // What replaces it needs Android 16.
            info.isChecked = says.has(Says.ON)
            info.isSelected = says.has(Says.SELECTED)
            if (says.has(Says.DISABLED)) info.isEnabled = false
        }
        if (view.contentDescription == null && speaks(view)) {
            info.contentDescription = words().joinToString().ifEmpty { null }
        }
        // A picture without a name has no other words.
        if (info.contentDescription == null && tip.isNotEmpty() && first(view as ViewGroup) == null) info.contentDescription = tip
        if (eats(view) || view is BoxPart && !view.hearsTap && view.hearsTapTwice) {
            // It only keeps a tap from what is behind it, or closes the dialog, which is another action.
            info.isClickable = false
            info.removeAction(AccessibilityAction.ACTION_CLICK)
            if (over) info.addAction(AccessibilityAction.ACTION_DISMISS)
        }
        val offers = offers
        if (offers.isNotEmpty()) {
            // The menu of the long press has the same, which would only be a longer way.
            if (!(view as BoxPart).hearsLong) {
                info.isLongClickable = false
                info.removeAction(AccessibilityAction.ACTION_LONG_CLICK)
            }
            for ((which, name) in offers.withIndex()) info.addAction(AccessibilityAction(FIRST_OFFER + which, name))
        }
        if (carries.isNotEmpty()) {
            if (!(view as BoxPart).hearsLong) {
                info.isLongClickable = false
                info.removeAction(AccessibilityAction.ACTION_LONG_CLICK)
            }
            info.addAction(AccessibilityAction(COPY_CARRY, "Copy"))
        }
        if (slides) {
            info.addAction(AccessibilityAction.ACTION_SCROLL_FORWARD)
            info.addAction(AccessibilityAction.ACTION_SCROLL_BACKWARD)
        }
        val said = says?.value
        if (Build.VERSION.SDK_INT < 30 && !said.isNullOrEmpty()) {
            info.contentDescription = listOfNotNull(info.contentDescription, said).joinToString()
        }
    }

    /** Does what a screen reader asks for and Android doesn't know. False when it's something else. */
    fun act(action: Int): Boolean {
        if (over && action == AccessibilityAction.ACTION_DISMISS.id) return view.performClick()
        if (action == COPY_CARRY && carries.isNotEmpty()) {
            val board = view.context.getSystemService(ClipboardManager::class.java)
            board?.setPrimaryClip(ClipData.newPlainText("", carries))
            return true
        }
        if (action - FIRST_OFFER in offers.indices) {
            (view as BoxPart).node?.let { screen.events.offer(it, action - FIRST_OFFER) }
            return true
        }
        val way = when (action) {
            AccessibilityNodeInfo.ACTION_SCROLL_FORWARD -> 1
            AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD -> -1
            else -> return false
        }
        val node = (view as? BoxPart)?.node
        if (!slides || node == null) return false
        // The app can round the value. When the last step was too small for that, this one is larger.
        val value = says?.value
        step = if (value == before) minOf(1f, step * 2) else STEP
        before = value
        val across = way * step * view.width * if (view.layoutDirection == View.LAYOUT_DIRECTION_RTL) -1 else 1
        for (state in 0..2) screen.events.drag(node, state, if (state == 0) 0f else across, 0f, 0f, 0f, view.width / 2f, view.height / 2f)
        return true
    }

    /** A dialog is announced by the first thing it says. */
    fun announce() {
        val title = first(view as ViewGroup) ?: return
        if (Build.VERSION.SDK_INT >= 28) From28.pane(view, title)
        else @Suppress("DEPRECATION") view.announceForAccessibility(title)
    }

    /** A box that can be tapped or has a name speaks for what is in it, so a screen reader stops there once and not at each text. */
    fun important(asAndroid: Boolean): Boolean {
        if (over) return asAndroid
        if (!means && (eats(view) || holdsField(view))) return false
        if (!asAndroid || works(view)) return asAndroid
        var from = view
        while (true) {
            var step = from.parent
            while (step is Group) {
                if (speaks(step)) return false
                from = step
                step = step.parent
            }
            // The way goes on around the view of a plugin that holds this.
            from = (from as? Content)?.phone ?: return true
        }
    }

    fun changed(what: Int) {
        if (!view.isAttachedToWindow || !screen.spoken) return
        val target = spokenOwner()
        @Suppress("DEPRECATION") // The constructor that replaces it needs Android 11.
        val event = AccessibilityEvent.obtain(AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED)
        event.contentChangeTypes = if (target !== view) AccessibilityEvent.CONTENT_CHANGE_TYPE_CONTENT_DESCRIPTION else what
        target.sendAccessibilityEventUnchecked(event)
    }

    /** The enclosing box that speaks for this view, or this view itself when it has a stop of its own. */
    private fun spokenOwner(): View {
        if (over || works(view)) return view
        var from = view
        while (true) {
            var step = from.parent
            while (step is Group) {
                if (speaks(step)) return step
                from = step
                step = step.parent
            }
            from = (from as? Content)?.phone ?: return view
        }
    }

    /** The texts and names in this box. A picture of what a text next to it says too, such as a person's, isn't read twice. */
    private fun words(): List<CharSequence> {
        val texts = ArrayList<CharSequence>()
        val pictures = ArrayList<Int>()
        fun add(group: ViewGroup) {
            for (i in 0 until group.childCount) {
                val child = group.getChildAt(i)
                if (works(child) || child.importantForAccessibility == View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS) {
                    continue
                }
                val own = child.contentDescription ?: textWords(child)
                if (!own.isNullOrEmpty()) {
                    if ((child as? Part)?.access?.says?.role == 6) pictures += texts.size
                    texts += own
                } else if (child is ViewGroup) {
                    val before = texts.size
                    add(child)
                    if (texts.size == before && child is BoxPart && child.tip.isNotEmpty()) texts += child.tip
                }
            }
        }
        add(view as ViewGroup)
        return texts.filterIndexed { i, text -> i !in pictures || texts.indices.none { it !in pictures && texts[it] == text } }
    }

    private fun first(group: ViewGroup): CharSequence? {
        for (i in 0 until group.childCount) {
            val child = group.getChildAt(i)
            val own = child.contentDescription ?: textWords(child)
            if (!own.isNullOrEmpty()) return own
            if (child is ViewGroup) first(child)?.let { return it }
        }
        return null
    }

    companion object {
        /** As much of its width as Android's own slider moves. */
        const val STEP = 0.05f

        /** The numbers of actions from here on are for an app. */
        private const val FIRST_OFFER = 0x01000000

        /** Copies the text of a `carry` part to the clipboard for a screen reader or keyboard. */
        internal const val COPY_CARRY = FIRST_OFFER + 256

        /** Its tap does nothing for the user of a screen reader: it's a dialog, or the box in it that keeps taps away from it. */
        fun eats(view: View) = view is BoxPart && (view.covers || (view.parent as? Part)?.covers == true)

        /** The box around a field only makes it easier to hit. */
        fun holdsField(view: View) = view is BoxPart && view.childCount == 1 && view.getChildAt(0) is InputPart

        /** What a swipe does with it, such as with a sheet, is no reason to speak for a whole list in it. */
        private fun onlyHolds(view: BoxPart) = view.offers.isNotEmpty() && !view.isClickable && holdsScroll(view)

        private fun holdsScroll(group: ViewGroup): Boolean = (0 until group.childCount).any {
            val child = group.getChildAt(it)
            child is ScrollPart || child is ViewGroup && holdsScroll(child)
        }

        private fun textWords(view: View): String? = when (view) {
            is TextPart -> view.lines?.words
            is SelectableTextPart -> view.lines?.words
            else -> null
        }

        /** The user can do something with it, so it has a stop of its own. */
        fun works(view: View) = view is InputPart || view is ScrollPart || view is PhonePart && view.content == null ||
            view is TextPart && view.lines?.links?.isNotEmpty() == true ||
            view is SelectableTextPart && view.lines?.links?.isNotEmpty() == true ||
            view is BoxPart && (view.access.isControl || (view.isClickable || view.isLongClickable) && !eats(view) && !holdsField(view) && !onlyHolds(view))

        /** It has one stop for all that is in it. */
        fun speaks(view: View) = view is BoxPart && (works(view) || view.access.means)
    }
}
