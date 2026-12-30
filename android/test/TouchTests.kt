package drip.test

import android.os.SystemClock
import drip.renderer.BoxPart
import drip.renderer.ScrollPart

private fun World.boxWith(label: String): BoxPart = main {
    renderer.view.parts().filterIsInstance<BoxPart>().last {
        it.parts().any { child -> (child as? drip.renderer.TextPart)?.lines?.words?.toString() == label }
    }
}

internal val touchTests: List<Pair<String, World.() -> Unit>> = listOf(
    "touches: down and up pair across tap, scroll, disabled and window focus loss" to {
        val box = boxWith("PressMe")
        val (pressX, pressY) = main {
            val place = IntArray(2).also(box::getLocationOnScreen)
            place[0] + box.width / 2 to place[1] + box.height / 2
        }
        // 1. Tap fires down, up, and tap without blocking tap.
        tap(pressX, pressY)
        until("tap counted") { "d=1 u=1 t=1 od=0 ou=0" in renderer.view.words() }

        // 1b. A touch-only box (no tap) also pairs down and up.
        val onlyBox = boxWith("OnlyTouch")
        val (onlyX, onlyY) = main {
            val place = IntArray(2).also(onlyBox::getLocationOnScreen)
            place[0] + onlyBox.width / 2 to place[1] + onlyBox.height / 2
        }
        tap(onlyX, onlyY)
        until("only touch paired") { "d=1 u=1 t=1 od=1 ou=1" in renderer.view.words() }

        // 2. Starting on the box and scrolling fires down then up when scroll takes the finger, and scrolls cleanly.
        val scroll = main { renderer.view.parts().filterIsInstance<ScrollPart>().single() }
        down(pressX, pressY)
        until("down fired") { "d=2 u=1 t=1 od=1 ou=1" in renderer.view.words() }
        move(pressX, pressY, pressX, pressY - 350, steps = 10, rest = true)
        until("up fired on scroll take") { "d=2 u=2 t=1 od=1 ou=1" in renderer.view.words() }
        up(pressX, pressY - 350)
        settle()
        check(main { scroll.scrollY } > 100) { "scroll was blocked by touch" }
        same("d=2 u=2 t=1 od=1 ou=1", main { renderer.view.words().first() }, "no extra up on finger lift")

        // Scroll back to top.
        main { scroll.scrollTo(0, 0) }
        settle()

        // 3. Losing window focus while finger is down fires up once.
        down(onlyX, onlyY)
        until("down 3 fired") { "d=2 u=2 t=1 od=2 ou=1" in renderer.view.words() }
        main { renderer.view.onWindowFocusChanged(false) }
        until("up 3 fired on focus loss") { "d=2 u=2 t=1 od=2 ou=2" in renderer.view.words() }
        up(onlyX, onlyY)
        settle()
        same("d=2 u=2 t=1 od=2 ou=2", main { renderer.view.words().first() }, "no duplicate up after focus loss")

        // 4. Disabled part hears nothing.
        press("ToggleOff")
        SystemClock.sleep(100)
        tap(pressX, pressY)
        settle()
        same("d=2 u=2 t=1 od=2 ou=2", main { renderer.view.words().first() }, "disabled part heard touch")
    },
)
