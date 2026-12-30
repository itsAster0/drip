package drip.test

import android.os.SystemClock
import android.view.MotionEvent
import drip.renderer.BoxPart
import drip.renderer.CanvasPart
import drip.renderer.ScrollPart
import kotlin.math.abs

private fun World.strokePad(): BoxPart = main {
    renderer.view.parts().filterIsInstance<BoxPart>().last { box ->
        box.parts().any { it is CanvasPart }
    }
}

private fun World.strokeStatusOnMain(): String =
    renderer.view.words().firstOrNull { it.startsWith("b=") } ?: ""

private fun World.strokeStatus(): String = main { strokeStatusOnMain() }

/** Frame-batched `strokes` collection with MotionEvent history, thinning past 256, scroll claim, and RTL mirroring. */
internal val strokeTests = listOf<Pair<String, World.() -> Unit>>(
    "draw_strokes: collects MotionEvent history, batches once a frame, thins keeping first and last, and keeps scroll still" to {
        val pad = strokePad()
        val scroll = main { renderer.view.parts().filterIsInstance<ScrollPart>().first() }
        val unit = main { renderer.view.resources.displayMetrics.density }

        // 1. Dispatch DOWN + MOVE with 3 historical points + UP inside one frame -> 1 batch with all 5 points.
        main {
            val began = SystemClock.uptimeMillis()
            val down = MotionEvent.obtain(began, began, MotionEvent.ACTION_DOWN, 10f * unit, 20f * unit, 0.4f, 1f, 0, 1f, 1f, 0, 0)
            pad.onTouchEvent(down)
            down.recycle()

            val move = MotionEvent.obtain(began, began + 4, MotionEvent.ACTION_MOVE, 20f * unit, 30f * unit, 0.5f, 1f, 0, 1f, 1f, 0, 0)
            move.addBatch(began + 8, 30f * unit, 40f * unit, 0.6f, 1f, 0)
            move.addBatch(began + 12, 40f * unit, 50f * unit, 0.7f, 1f, 0)
            move.addBatch(began + 16, 50f * unit, 60f * unit, 0.75f, 1f, 0)
            pad.onTouchEvent(move)
            move.recycle()

            val up = MotionEvent.obtain(began, began + 20, MotionEvent.ACTION_UP, 60f * unit, 70f * unit, 0.8f, 1f, 0, 1f, 1f, 0, 0)
            pad.onTouchEvent(up)
            up.recycle()
        }
        until("first stroke batch delivered") { strokeStatusOnMain().startsWith("b=1 ") }
        same("b=1 c=6 f=10,20,0 l=60,70,20 p=80", strokeStatus(), "expected all historical points in one batch")

        // 2. Dispatch 270 points in one frame -> thinned to 256, still 1 batch, first and last stay intact.
        main {
            val began = SystemClock.uptimeMillis()
            val down = MotionEvent.obtain(began, began, MotionEvent.ACTION_DOWN, 12f * unit, 15f * unit, 0.5f, 1f, 0, 1f, 1f, 0, 0)
            pad.onTouchEvent(down)
            down.recycle()

            val move = MotionEvent.obtain(began, began + 1, MotionEvent.ACTION_MOVE, 20f * unit, 20f * unit, 0.5f, 1f, 0, 1f, 1f, 0, 0)
            for (step in 2..268) {
                move.addBatch(began + step, (20f + step * 0.5f) * unit, 25f * unit, 0.6f, 1f, 0)
            }
            pad.onTouchEvent(move)
            move.recycle()

            val up = MotionEvent.obtain(began, began + 270, MotionEvent.ACTION_UP, 180f * unit, 190f * unit, 0.9f, 1f, 0, 1f, 1f, 0, 0)
            pad.onTouchEvent(up)
            up.recycle()
        }
        until("thinned stroke batch delivered") { strokeStatusOnMain().startsWith("b=2 ") }
        same("b=2 c=262 f=12,15,0 l=180,190,270 p=90", strokeStatus(), "expected 256 points keeping first and last")

        // 3. Real vertical finger drag on the pad must claim the finger so the surrounding scroll stays at 0.
        val place = main { IntArray(2).also(pad::getLocationOnScreen) }
        val startX = place[0] + pad.width / 2
        val startY = place[1] + pad.height - 30
        val endY = place[1] + 30
        drag(startX, startY, startX, endY)
        until("real finger stroke delivered") {
            val status = strokeStatusOnMain()
            val batches = status.substringAfter("b=").substringBefore(" ").toIntOrNull() ?: 0
            batches > 2
        }
        same(0, main { scroll.scrollY }, "strokes must take the finger from surrounding scrolls")
    },
    "draw_strokes, mirrored: mirrors x in right to left" to {
        val pad = strokePad()
        val unit = main { renderer.view.resources.displayMetrics.density }
        val padWidth = main { pad.width }
        main {
            val began = SystemClock.uptimeMillis()
            val down = MotionEvent.obtain(began, began, MotionEvent.ACTION_DOWN, 20f * unit, 30f * unit, 0.5f, 1f, 0, 1f, 1f, 0, 0)
            pad.onTouchEvent(down)
            down.recycle()
            val up = MotionEvent.obtain(began, began + 10, MotionEvent.ACTION_UP, 20f * unit, 30f * unit, 0.5f, 1f, 0, 1f, 1f, 0, 0)
            pad.onTouchEvent(up)
            up.recycle()
        }
        until("mirrored stroke delivered") { strokeStatusOnMain().startsWith("b=1 ") }
        val reportedX = strokeStatus().substringAfter("f=").substringBefore(",").toInt()
        val expectedX = Math.round(padWidth / unit - 20f)
        check(abs(reportedX - expectedX) <= 2) { "expected mirrored x near $expectedX, got $reportedX (${strokeStatus()})" }
    },
)
