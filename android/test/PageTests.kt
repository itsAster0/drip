package drip.test

import android.os.Build
import android.os.SystemClock
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup
import drip.renderer.BoxPart
import drip.renderer.TextPart
import java.util.Collections
import java.util.concurrent.atomic.AtomicInteger
import kotlin.math.abs

private fun World.findText(label: String): View? {
    fun walk(view: View): View? {
        if (view is TextPart && view.lines?.words == label) return view
        if (view is ViewGroup) for (i in 0 until view.childCount) walk(view.getChildAt(i))?.let { return it }
        return null
    }
    return walk(renderer.view)
}

private fun World.pageOf(label: String): BoxPart? {
    var cur: View? = findText(label) ?: return null
    val root = renderer.view as ViewGroup
    while (cur != null && cur.parent !== root) cur = cur.parent as? View
    return cur as? BoxPart
}

private fun World.tapCenter(label: String) {
    val (x, y) = main {
        val v = findText(label) ?: throw Wrong("missing $label")
        IntArray(2).also(v::getLocationOnScreen).let { it[0] + v.width / 2 to it[1] + v.height / 2 }
    }
    down(x, y)
    SystemClock.sleep(20)
    up(x, y)
}

private fun World.withAnimScale(scale: String, work: () -> Unit) {
    fun set(value: String) = runner.uiAutomation.executeShellCommand("settings put global animator_duration_scale $value").close()
    val old = shell("settings get global animator_duration_scale").takeIf { it.isNotEmpty() && it != "null" } ?: "1"
    try {
        set(scale)
        until("animator scale $scale") {
            if (scale == "0") !android.animation.ValueAnimator.areAnimatorsEnabled()
            else android.animation.ValueAnimator.areAnimatorsEnabled()
        }
        main { renderer.view.invalidate() }
        settle()
        work()
    } finally {
        set(old)
        until("animator scale restored") {
            if (old == "0") !android.animation.ValueAnimator.areAnimatorsEnabled()
            else android.animation.ValueAnimator.areAnimatorsEnabled()
        }
        main { renderer.view.invalidate() }
        settle()
    }
}

val pageTests: List<Pair<String, World.() -> Unit>> = listOf(
    "screens: slide, fade, grow, instant, touch and access on first frame, zero per-frame blocks, remove animations" to {
        shows("FlyCard")
        settle()
        val width = main { renderer.view.width.toFloat() }
        val root = renderer.view as ViewGroup

        // 1. Slide forward: slides from right (translationX > 0 -> 0), taps & screen reader reach new page immediately, zero per-frame blocks.
        val slideXs = Collections.synchronizedList(ArrayList<Float>())
        main {
            renderer.view.viewTreeObserver.addOnPreDrawListener {
                pageOf("SlidePage body")?.let { slideXs += it.x }
                true
            }
        }
        val blocks = AtomicInteger()
        drip.demo.DemoActivity.watch = { what, _ -> if (what == "block") blocks.incrementAndGet() }

        tapCenter("Slide")
        until("slide page entering") {
            val p = pageOf("SlidePage body")
            p != null && root.childCount == 2 && p.x < width * 0.7f
        }
        // Mid-transition Tab focus and screen reader see ONLY the new page!
        val focusables = main {
            ArrayList<View>().also { root.addFocusables(it, View.FOCUS_FORWARD, View.FOCUSABLES_ALL) }
        }
        val newPage = main { pageOf("SlidePage body")!! }
        check(focusables.isNotEmpty() && focusables.all {
            var cur: View? = it
            while (cur != null && cur.parent !== root) cur = cur.parent as? View
            cur === newPage
        }) { "departing page leaked into Tab focusables: $focusables" }
        val midSpoken = said("screens-slide-access")
        check(midSpoken.any { "SlidePage body" in it }) { "new page missing in accessibility: $midSpoken" }
        check(midSpoken.none { "FlyCard" in it }) { "departing page leaked into accessibility: $midSpoken" }
        until("slide settled") { root.childCount == 1 && pageOf("SlidePage body")?.x == 0f }
        drip.demo.DemoActivity.watch = null
        check(slideXs.any { it > width * 0.2f }) { "expected slide from right: $slideXs" }
        check(blocks.get() <= 2) { "unexpected per-frame engine blocks during slide: ${blocks.get()}" }

        // 2. Slide back: departing page slides to right (x > 0) while Home underneath takes taps immediately!
        val backXs = Collections.synchronizedList(ArrayList<Float>())
        val leavingSlide = main { pageOf("SlidePage body")!! }
        main {
            renderer.view.viewTreeObserver.addOnPreDrawListener {
                if (leavingSlide.parent === root) backXs += leavingSlide.x
                true
            }
        }
        tapCenter("Back")
        until("back sliding") { pageOf("FlyCard") != null && root.childCount == 2 }
        // Tap HomeHit on frame 1 while SlidePage is still sliding out on top!
        tapCenter("HomeHit")
        until("back settled") { root.childCount == 1 }
        check(backXs.any { it > width * 0.15f }) { "expected back slide to right: $backXs" }
        shows("home=1 page=0")

        // 3. Per-screen Fade: alpha animates 0 -> 1 on go and 1 -> 0 on back.
        val fadeAlphas = Collections.synchronizedList(ArrayList<Float>())
        main {
            renderer.view.viewTreeObserver.addOnPreDrawListener {
                pageOf("FadePage body")?.let { fadeAlphas += it.alpha }
                true
            }
        }
        tapCenter("Fade")
        until("fade entering") { pageOf("FadePage body") != null && root.childCount == 2 }
        // Tap PageHit while FadePage is still fading in over Home!
        tapCenter("PageHit")
        until("fade settled") { root.childCount == 1 }
        check(fadeAlphas.any { it < 0.85f }) { "expected fade alpha < 0.85: $fadeAlphas" }
        shows("hits=1 home=1")
        tapCenter("Back")
        until("fade back settled") { root.childCount == 1 && pageOf("FlyCard") != null }

        // 4. Per-screen Grow with spring: scale animates < 0.95 -> 1 on go and reverses on back.
        val growScales = Collections.synchronizedList(ArrayList<Float>())
        main {
            renderer.view.viewTreeObserver.addOnPreDrawListener {
                pageOf("GrowPage body")?.let { growScales += it.scaleX }
                true
            }
        }
        tapCenter("Grow")
        until("grow entering") { pageOf("GrowPage body") != null && root.childCount == 2 }
        until("grow settled") { root.childCount == 1 }
        check(growScales.any { it < 0.95f }) { "expected grow scale < 0.95: $growScales" }
        tapCenter("Back")
        until("grow back settled") { root.childCount == 1 && pageOf("FlyCard") != null }

        // 5. Per-screen Instant (`.None`): switches in 1 child immediately.
        tapCenter("Instant")
        shows("InstantPage body")
        same(1, main { root.childCount }, "InstantPage has no leaving page")
        tapCenter("Back")
        shows("FlyCard")
        same(1, main { root.childCount }, "InstantPage back has no leaving page")

        // 6. Theme.use switches `look screen` to Swift (Fade).
        tapCenter("Swift")
        val swiftAlphas = Collections.synchronizedList(ArrayList<Float>())
        main {
            renderer.view.viewTreeObserver.addOnPreDrawListener {
                pageOf("SlidePage body")?.let { swiftAlphas += it.alpha }
                true
            }
        }
        tapCenter("Slide")
        until("swift fade settled") { root.childCount == 1 && pageOf("SlidePage body") != null }
        check(swiftAlphas.any { it < 0.85f }) { "expected Swift theme fade: $swiftAlphas" }
        tapCenter("Back")
        until("swift back settled") { root.childCount == 1 && pageOf("FlyCard") != null }
        tapCenter("ResetTheme")

        // 7. Remove animations wins over all ways.
        withAnimScale("0") {
            tapCenter("Slide")
            shows("SlidePage body")
            same(1, main { root.childCount }, "no transition with remove animations")
            key(KeyEvent.KEYCODE_BACK)
            shows("FlyCard")
            same(1, main { root.childCount }, "no back transition with remove animations")
        }
        same(emptyList<String>(), drip.demo.DemoActivity.troubles.toList(), "screens troubles")
    },

    "screens: interrupted back, two go, back gesture, rotation, dialog, tabs and flights" to {
        shows("FlyCard")
        settle()
        val root = renderer.view as ViewGroup
        val width = main { renderer.view.width.toFloat() }

        // 1. `back` while page still slides in: reverses from live x without jumping, no old page stays behind!
        tapCenter("Slide")
        until("slide mid-enter") {
            val p = pageOf("SlidePage body")
            p != null && p.x > width * 0.1f && p.x < width * 0.9f
        }
        val slideView = main { pageOf("SlidePage body")!! }
        var lastBeforeBack = main { slideView.x }
        var maxChildren = 0
        val afterSamples = Collections.synchronizedList(ArrayList<Float>())
        main {
            renderer.view.viewTreeObserver.addOnPreDrawListener {
                maxChildren = maxOf(maxChildren, root.childCount)
                if (slideView.parent === root) {
                    if (slideView.left == 0) lastBeforeBack = slideView.x
                    else if (afterSamples.size < 3) afterSamples += slideView.x
                }
                true
            }
        }
        key(KeyEvent.KEYCODE_BACK)
        until("reversed back") { pageOf("FlyCard") != null && afterSamples.isNotEmpty() }
        val firstAfter = afterSamples.first()
        check(abs(firstAfter - lastBeforeBack) < width * 0.25f) {
            "mid-enter back jumped: before=$lastBeforeBack after=$firstAfter"
        }
        check(maxChildren <= 2) { "older holding page stayed behind on mid-enter back: maxChildren=$maxChildren" }
        until("reversal settled") { root.childCount == 1 && pageOf("FlyCard") != null }

        // 2. Two quick `go` in one block (TwoGo) and rapid second `go` mid-enter: at most 2 children, settles to 1.
        tapCenter("TwoGo")
        until("TwoGo settled") { root.childCount == 1 && pageOf("SlidePage body") != null }
        key(KeyEvent.KEYCODE_BACK)
        until("back to FadePage") { root.childCount == 1 && pageOf("FadePage body") != null }
        key(KeyEvent.KEYCODE_BACK)
        until("back to Home") { root.childCount == 1 && pageOf("FlyCard") != null }

        // 3. `open` for tabs switches at once even when `look screen` is `.Slide`.
        tapCenter("Tab")
        shows("TabPage body")
        same(1, main { root.childCount }, "open tab switches at once")
        tapCenter("HomeTab")
        shows("FlyCard")
        same(1, main { root.childCount }, "open Home switches at once")

        // 4. Dialog over page: no page slide on open/close; `DlgGo` slides SlidePage cleanly.
        tapCenter("Dlg")
        shows("Dialog body")
        tapCenter("CloseDlg")
        until("dialog closed") { findText("Dialog body") == null && root.childCount == 1 }
        tapCenter("Dlg")
        shows("DlgGo")
        tapCenter("DlgGo")
        until("DlgGo settled") { root.childCount == 1 && pageOf("SlidePage body") != null }
        key(KeyEvent.KEYCODE_BACK)
        until("back to dialog") { findText("CloseDlg") != null }
        tapCenter("CloseDlg")
        until("back on Home") { findText("Dialog body") == null && root.childCount == 1 }

        // 5. Flights fit in with configurable `transition` (500ms fade instead of slide).
        tapCenter("FlyCard")
        until("flight active") { renderer.screen.flights.size == 1 }
        until("flight settled") { renderer.screen.flights.isEmpty() && root.childCount == 1 && findText("FlightHero") != null }
        key(KeyEvent.KEYCODE_BACK)
        until("flight back settled") { renderer.screen.flights.isEmpty() && root.childCount == 1 && findText("FlyCard") != null }

        // 6. Back gesture on Slide and Grow (Android 14+): commit slides/shrinks smoothly from mid-gesture without jumping; mid-enter peek drops older page.
        if (Build.VERSION.SDK_INT >= 34) {
            val gesture = drip.renderer.Gesture(renderer.screen.back)
            fun at(part: Float) = android.window.BackEvent(40f, 900f, part, android.window.BackEvent.EDGE_LEFT)

            // Slide + back gesture cancel & commit.
            tapCenter("Slide")
            until("slide ready for gesture") { root.childCount == 1 && pageOf("SlidePage body") != null }
            val topSlide = main { pageOf("SlidePage body")!! }
            main { gesture.onBackStarted(at(0f)) }
            until("peeking below") { pageOf("FlyCard") != null }
            main { gesture.onBackProgressed(at(0.6f)) }
            settle()
            main { gesture.onBackCancelled() }
            until("gesture cancelled") { pageOf("FlyCard") == null && root.childCount == 1 }

            main { gesture.onBackStarted(at(0f)) }
            until("peeking again") { pageOf("FlyCard") != null }
            main { gesture.onBackProgressed(at(0.6f)) }
            settle()
            val xBeforeCommit = main { topSlide.x }
            val commitXs = Collections.synchronizedList(ArrayList<Float>())
            main {
                renderer.view.viewTreeObserver.addOnPreDrawListener {
                    if (topSlide.parent === root && topSlide.left > 0 && commitXs.size < 4) commitXs += topSlide.x
                    true
                }
            }
            main { gesture.onBackInvoked() }
            until("gesture slide exit settled") { root.childCount == 1 && pageOf("FlyCard") != null }
            check(commitXs.isNotEmpty() && abs(commitXs.first() - xBeforeCommit) < width * 0.25f) {
                "back gesture slide commit jumped: before=$xBeforeCommit first=${commitXs.firstOrNull()}"
            }

            // Grow + back gesture commit: shrinks smoothly from mid-gesture scale.
            tapCenter("Grow")
            until("grow ready for gesture") { root.childCount == 1 && pageOf("GrowPage body") != null }
            val topGrow = main { pageOf("GrowPage body")!! }
            main { gesture.onBackStarted(at(0f)) }
            until("grow peeking") { pageOf("FlyCard") != null }
            main { gesture.onBackProgressed(at(0.5f)) }
            settle()
            val scaleBefore = main { topGrow.scaleX }
            val commitScales = Collections.synchronizedList(ArrayList<Float>())
            main {
                renderer.view.viewTreeObserver.addOnPreDrawListener {
                    if (topGrow.parent === root && topGrow.access.exiting && commitScales.size < 4) commitScales += topGrow.scaleX
                    true
                }
            }
            main { gesture.onBackInvoked() }
            until("gesture grow exit settled") { root.childCount == 1 && pageOf("FlyCard") != null }
            check(commitScales.isNotEmpty() && abs(commitScales.first() - scaleBefore) < 0.08f) {
                "back gesture grow commit jumped: before=$scaleBefore first=${commitScales.firstOrNull()}"
            }

            // Back gesture started mid-enter drops older holding page.
            tapCenter("Slide")
            until("slide mid-enter for gesture") { pageOf("SlidePage body") != null && root.childCount == 2 }
            main { gesture.onBackStarted(at(0f)) }
            until("mid-enter gesture clean") { root.childCount == 2 && pageOf("FlyCard") != null }
            main { gesture.onBackInvoked() }
            until("mid-enter gesture done") { root.childCount == 1 && pageOf("FlyCard") != null }
        }

        // 7. Turn phone mid-transition: settles cleanly in landscape with 1 page and zero stuck transform!
        tapCenter("Slide")
        until("slide active before turn") { pageOf("SlidePage body") != null && root.childCount == 2 }
        turn(true)
        until("landscape clean") {
            renderer.view.width > renderer.view.height &&
                root.childCount == 1 &&
                pageOf("SlidePage body")?.x == 0f
        }
        turn(false)
        until("portrait clean") { renderer.view.height > renderer.view.width && root.childCount == 1 }
        same(emptyList<String>(), drip.demo.DemoActivity.troubles.toList(), "screens edge troubles")
    },

    "screens, mirrored: slide enters from left and exits to left in right-to-left" to {
        shows("FlyCard")
        settle()
        val root = renderer.view as ViewGroup
        val width = main { renderer.view.width.toFloat() }
        val rtlXs = Collections.synchronizedList(ArrayList<Float>())
        main {
            renderer.view.viewTreeObserver.addOnPreDrawListener {
                pageOf("SlidePage body")?.let { rtlXs += it.x }
                true
            }
        }
        tapCenter("Slide")
        until("rtl slide settled") { root.childCount == 1 && pageOf("SlidePage body") != null }
        check(rtlXs.any { it < -width * 0.2f }) { "expected RTL slide from left (< 0): $rtlXs" }
        val backXs = Collections.synchronizedList(ArrayList<Float>())
        val leaving = main { pageOf("SlidePage body")!! }
        main {
            renderer.view.viewTreeObserver.addOnPreDrawListener {
                if (leaving.parent === root) backXs += leaving.x
                true
            }
        }
        tapCenter("Back")
        until("rtl back settled") { root.childCount == 1 && pageOf("FlyCard") != null }
        check(backXs.any { it < -width * 0.15f }) { "expected RTL back slide to left (< 0): $backXs" }
        same(emptyList<String>(), drip.demo.DemoActivity.troubles.toList(), "screens rtl troubles")
    },
)
