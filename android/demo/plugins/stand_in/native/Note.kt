package plugin.stand_in

import android.graphics.Color
import android.widget.TextView
import drip.plugin.App

class Note(app: App) : NoteView {
    override val view = TextView(app.context).apply { setBackgroundColor(Color.YELLOW) }

    override fun show(words: String, pressed: (String) -> Unit) {
        view.text = words
        view.setOnClickListener { pressed(words) }
    }
}
