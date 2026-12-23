package drip.renderer

import android.os.Build
import android.view.View
import android.view.ViewGroup
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo

/** What a screen reader such as TalkBack hears of a part. */
internal class Access(private val view: View, private val screen: Screen) {
    private var says: Says? = null

    /** TalkBack knows a control by the name of Android's own class for it. It has none for a link or a tab. */
    val className: CharSequence?
        get() = when (says?.role) {
            1 -> "android.widget.Button"
            2 -> "android.widget.Switch"
            3 -> "android.widget.CheckBox"
            4 -> "android.widget.RadioButton"
            6 -> "android.widget.ImageView"
            8 -> "android.widget.SeekBar"
            else -> null
        }

    fun says(new: Says?) {
        val old = says
        says = new
        if (old == null && new == null) return
        // These two tell the screen reader by themselves when they change.
        view.contentDescription = new?.label?.ifEmpty { null }
        if (Build.VERSION.SDK_INT >= 30) view.stateDescription = new?.value?.ifEmpty { null }
        if (Build.VERSION.SDK_INT >= 28) view.isAccessibilityHeading = new?.role == 5
        weigh()
        if (old != null && new != null && old.state != new.state) {
            changed(if (Build.VERSION.SDK_INT >= 30) AccessibilityEvent.CONTENT_CHANGE_TYPE_STATE_DESCRIPTION else 0)
        }
    }

    /** Whether it is worth a stop. What only decorates isn't. Android decides for boxes that can be tapped. */
    fun weigh() {
        val says = says
        view.importantForAccessibility = when {
            says != null && says.has(Says.HIDDEN) -> View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
            says != null && (says.role != 0 || says.label.isNotEmpty()) || view is ScrollPart ||
                !(view as? TextPart)?.lines?.words.isNullOrEmpty() -> View.IMPORTANT_FOR_ACCESSIBILITY_YES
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
        if (view.contentDescription == null && merges(view)) {
            info.contentDescription = StringBuilder().also { words(view as ViewGroup, it) }.ifEmpty { null }
        }
        if (Build.VERSION.SDK_INT < 30 && !says?.value.isNullOrEmpty()) {
            info.contentDescription = listOfNotNull(info.contentDescription, says?.value).joinToString()
        }
    }

    /** A box that can be tapped speaks for what is in it, so a screen reader stops there once and not at each text. */
    fun important(asAndroid: Boolean): Boolean {
        if (!asAndroid || works(view)) return asAndroid
        var step = view.parent
        while (step is Group) {
            if (merges(step)) return false
            step = step.parent
        }
        return true
    }

    fun changed(what: Int) {
        if (view.isAttachedToWindow && screen.spoken) {
            @Suppress("DEPRECATION") // The constructor that replaces it needs Android 11.
            val event = AccessibilityEvent.obtain(AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED)
            event.contentChangeTypes = what
            view.sendAccessibilityEventUnchecked(event)
        }
    }

    private fun words(group: ViewGroup, out: StringBuilder) {
        for (i in 0 until group.childCount) {
            val child = group.getChildAt(i)
            if (works(child) || child.importantForAccessibility == View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS) {
                continue
            }
            val own = child.contentDescription ?: (child as? TextPart)?.lines?.words
            if (!own.isNullOrEmpty()) {
                if (out.isNotEmpty()) out.append(", ")
                out.append(own)
            } else if (child is ViewGroup) {
                words(child, out)
            }
        }
    }

    private companion object {
        fun merges(view: View) = view is BoxPart && (view.isClickable || view.isLongClickable)

        /** The user can do something with it, so it has a stop of its own. */
        fun works(view: View) = merges(view) || view is InputPart || view is ScrollPart || view is PhonePart
    }
}
