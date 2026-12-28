package drip.test

import android.view.View
import android.view.ViewTreeObserver
import drip.demo.DemoActivity
import drip.renderer.BoxPart
import kotlin.math.abs

private fun World.box(text: String): BoxPart {
    var step: View? = showing(text) ?: throw Wrong("no \"$text\"")
    while (!(step is BoxPart && step.moves)) step = step?.parent as? View ?: throw Wrong("nothing moves \"$text\"")
    return step
}

private fun World.sends(event: String, value: Double) = (activity as DemoActivity).engine.happened("sensors.Sensors.$event", listOf(value))

private infix fun Float.about(other: Float) = abs(this - other) < 0.6f

/** What moves with a number that a plugin sends. */
internal val leanTests: List<Pair<String, World.() -> Unit>> = listOf(
    "leans: parts glide with the phone, without a script" to {
        shows("Card")
        val (card, needle) = main { box("Card") to box("Needle 0") }
        val unit = main { unit() }
        // The sensor of the emulator says its own once.
        settle()
        sends("roll", 0.0)
        sends("pitch", 50.0)
        until("the middle") { card.translationX about 0f && card.translationY about 0f }
        val seen = ArrayList<Float>()
        val look = ViewTreeObserver.OnPreDrawListener { seen += card.translationX; true }
        main { card.viewTreeObserver.addOnPreDrawListener(look) }
        sends("roll", 10.0)
        until("half the way right") { card.translationX about 20 * unit && needle.rotation about 10f }
        main { card.viewTreeObserver.removeOnPreDrawListener(look) }
        val between = seen.filter { it > unit && it < 19 * unit }
        check(between.size > 4) { "it jumped: $seen" }
        same(seen.sorted(), seen, "it only goes one way")
        // Beyond the last point it stays there.
        sends("roll", -80.0)
        until("all the way left") { card.translationX about -40 * unit && needle.rotation about -80f }
        // It comes to rest, so a phone that lies still draws nothing.
        until("rest") { !renderer.screen.movers.active }
        // Drawn again, and new on the page, it is where the phone leans.
        press("Draw")
        shows("Needle 1")
        same(true, main { box("Needle 1").rotation about -80f }, "after another drawing")
        press("Show")
        until("gone") { showing("Card") == null }
        press("Show")
        shows("Card")
        same(true, main { box("Card").translationX about -40 * unit }, "a new one")
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "leans: nothing moves with Remove animations" to {
        shows("Card")
        val card = main { box("Card") }
        scaled {
            sends("roll", 10.0)
            settle()
            same(0f, main { card.translationX }, "still")
        }
    },
)
