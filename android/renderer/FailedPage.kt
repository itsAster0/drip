package drip.renderer

import android.content.Context
import android.content.pm.ApplicationInfo
import android.graphics.Typeface
import android.os.Build
import android.view.Gravity
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.widget.Button
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView

/**
 * What the user sees when the engine can't go on, in place of the renderer's view. It is made of Android's own parts, so nothing that
 * went wrong can stop it. [again] is for a new engine and a new renderer.
 *
 * An app gives its own words, in the language of the phone. [why] is only shown in one that can be debugged.
 */
class FailedPage(
    context: Context,
    why: String,
    title: String = "Something went wrong",
    words: String = "What was saved is still there.",
    button: String = "Try again",
    again: () -> Unit,
) : ScrollView(context) {
    init {
        // Clear of the bars, and in the middle of the rest.
        fitsSystemWindows = true
        isFillViewport = true
        val page = LinearLayout(context)
        page.orientation = LinearLayout.VERTICAL
        page.gravity = Gravity.CENTER
        val unit = resources.displayMetrics.density
        val edge = (24 * unit).toInt()
        page.setPadding(edge, edge, edge, edge)
        fun text(words: String, look: Int) = TextView(context).also {
            it.text = words
            it.setTextAppearance(look)
            it.gravity = Gravity.CENTER
            it.setPadding(0, 0, 0, edge / 2)
            page.addView(it, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
        }
        text(title, android.R.style.TextAppearance_DeviceDefault_Large).also {
            if (Build.VERSION.SDK_INT >= 28) it.isAccessibilityHeading = true
        }
        text(words, android.R.style.TextAppearance_DeviceDefault_Medium)
        val press = Button(context)
        press.text = button
        press.setOnClickListener { again() }
        page.addView(press, LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT))
        if (context.applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE != 0) {
            text(why, android.R.style.TextAppearance_DeviceDefault_Small).run {
                typeface = Typeface.MONOSPACE
                setTextIsSelectable(true)
                setPadding(0, edge, 0, 0)
            }
        }
        addView(page, LayoutParams(MATCH_PARENT, WRAP_CONTENT))
        // A screen reader says it when the page comes.
        if (Build.VERSION.SDK_INT >= 28) accessibilityPaneTitle = title
    }
}
