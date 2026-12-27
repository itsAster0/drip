package drip.test

import android.os.Build
import android.view.HapticFeedbackConstants as Haptic
import android.view.View
import android.view.ViewGroup
import drip.plugin.App
import plugin.feel_android.FeelAnswer

val feelTests: List<Pair<String, World.() -> Unit>> = listOf(
    "feel a tick only on a new choice under the finger" to {
        val places = listOf(0f, 800f)
        show {
            make(1, Writer.SCROLL).put(0, 1, 0).place(1, 0, 300, 1000, 600).scroll(1, true, 1800, 600)
            make(2, Writer.BOX).put(1, 2, 0).place(2, 100, 0, 800, 600)
            make(3, Writer.BOX).put(1, 3, 1).place(3, 900, 0, 800, 600)
            rest(1, places, 0, tick = true)
            make(4, Writer.BOX).put(0, 4, 1).place(4, 0, 1000, 1000, 400).hears(4, 4)
            rest(4, places, 0, tick = true)
        }
        val heard = mutableListOf<Int>()
        main {
            val probe = object : View(activity) {
                override fun performHapticFeedback(kind: Int): Boolean {
                    heard += kind
                    return false
                }
            }
            activity.addContentView(probe, ViewGroup.LayoutParams(1, 1))
            probe.isFocusableInTouchMode = true
            check(probe.requestFocus())
        }
        fun ticks(n: Int) = main { same(List(n) { Haptic.CLOCK_TICK }, heard) }
        down(850, 600)
        move(850, 600, 150, 600)
        ticks(0)
        up(150, 600)
        ticks(1)
        until("second page") { find(1)!!.scrollX == 800 }
        drag(300, 600, 450, 600)
        until("back to second page") { find(1)!!.scrollX == 800 }
        ticks(1)
        tap(50, 600)
        until("first page") { find(1)!!.scrollX == 0 }
        ticks(2)
        show { rest(1, places, 1, tick = true) }
        until("script chose second page") { find(1)!!.scrollX == 800 }
        ticks(2)
        drag(100, 1200, 800, 1200)
        ticks(3)
        show { rest(4, places, 1) }
        drag(800, 1200, 100, 1200)
        ticks(3)
    },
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
