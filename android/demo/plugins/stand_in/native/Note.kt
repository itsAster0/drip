package plugin.stand_in

import android.graphics.Color
import android.widget.TextView
import drip.plugin.App
import drip.plugin.PhoneView

/** Has only events, so there is nothing to answer. */
class NotesAnswer(@Suppress("UNUSED_PARAMETER") app: App) : Notes

/** A view of Android's own. A tap on it tells the script its words. */
class Note(app: App) : PhoneView {
    override val view = TextView(app.context).apply {
        setBackgroundColor(Color.YELLOW)
        setOnClickListener { NotesEvents(app).pressed(text.toString()) }
    }

    override fun data(data: String) {
        view.text = data
    }
}
