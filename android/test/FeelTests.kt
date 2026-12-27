package drip.test

import android.os.Build
import android.view.HapticFeedbackConstants as Haptic
import android.view.View
import android.view.ViewGroup
import drip.plugin.App
import plugin.feel_android.FeelAnswer

val feelTests: List<Pair<String, World.() -> Unit>> = listOf(
    "feel_android sends each request once to the focused view" to {
        val app = App(activity.applicationContext)
        val feel = FeelAnswer(app)
        val heard = mutableListOf<Int>()
        main {
            val probe = object : View(activity) {
                override fun performHapticFeedback(kind: Int): Boolean {
                    heard += kind
                    return false // Android may decline. Don't retry.
                }
            }
            activity.addContentView(probe, ViewGroup.LayoutParams(1, 1))
            probe.isFocusableInTouchMode = true
            check(probe.requestFocus())
            feel.reject() // No screen attached yet.
            app.activity = activity
        }
        feel.select()
        feel.confirm()
        feel.reject()
        main {
            val expected = if (Build.VERSION.SDK_INT >= 30) {
                listOf(Haptic.CLOCK_TICK, Haptic.CONFIRM, Haptic.REJECT)
            } else {
                listOf(Haptic.CLOCK_TICK, Haptic.LONG_PRESS, Haptic.LONG_PRESS)
            }
            check(heard == expected) { "expected $expected, got $heard" }
        }
    },
)
