package plugin.widgets_android

import drip.plugin.App
import drip.plugin.Call
import drip.plugin.Home
import drip.plugin.Tries
import drip.plugin.Word
import plugin.widgets.Picture
import plugin.widgets.Place
import plugin.widgets.Widgets

class WidgetsAnswer(private val app: App) : Widgets {
    private val shelf = Shelf.of(app.context)

    /** The widgets that the scripts have now. */
    @Volatile private var names = emptySet<String>()

    init {
        app.whenAtRest { work ->
            // What a widget itself has just drawn is no news.
            if (work !in names) Shelf.later.execute { if (work == null) drawNow() else shelf.drawSoon() }
        }
    }

    /** Before Android puts the app to sleep, so the user finds the new picture on the way back to the home screen. */
    private fun drawNow() {
        val wakes = (app.context.applicationContext as? Home)?.wakes ?: return
        for (name in shelf.placed().filter { it in names }) wakes.job(name) {}
    }

    override fun words(words: List<Word>) {
        names = words.filter { it.word == "widgets.widget" }.mapTo(HashSet()) { it.name }
        if (names.isEmpty()) return
        if (app.context.applicationContext !is Home) app.trouble("no widget can work, because the `Application` of the app isn't a `Home`")
        Shelf.later.execute {
            shelf.learns(names)
            for (name in names) if (!shelf.isThere(name)) app.trouble("the widget `$name` isn't in the manifest of this app, so it comes with the next one from the store")
        }
    }

    override fun draw(name: String) = Shelf.later.execute { if (name in shelf.placed()) shelf.drawSoon() }

    override fun places(call: Call<List<Place>>, name: String) = call.work { call.done(shelf.places(name)) }

    override fun put(call: Tries<Unit>, name: String, pictures: List<Picture>, rest: Long) = call.work {
        shelf.put(name, pictures, rest)
        call.done(Unit)
    }
}
