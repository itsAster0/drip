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

private fun parseStrokeEvent(line: String): List<Triple<Float, Float, Int>> {
    val parts = line.split(" ")
    val count = parts[2].toInt()
    return List(count) { at ->
        val values = parts[3 + at].split(",")
        Triple(values[0].toFloat(), values[1].toFloat(), values[3].toInt())
    }
}

/** Frame-batched `strokes` collection with MotionEvent history, even thinning preserving stroke boundaries, scroll claim, and RTL mirroring. */
internal val strokeTests = listOf<Pair<String, World.() -> Unit>>(
    "draw_strokes: collects MotionEvent history, batches once a frame, thins evenly keeping boundaries, and keeps scroll still" to {
        val pad = strokePad()
        val scroll = main { renderer.view.parts().filterIsInstance<ScrollPart>().first() }
        val unit = main { renderer.view.resources.displayMetrics.density }

        // 1. Dispatch DOWN + MOVE with 3 historical points + UP inside one frame -> 1 batch with all 6 points.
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

        // 2. Dispatch 270 points in one frame (0..268 + UP at 270): 0..255 thins to 129, plus 14 remaining = 143 points in 1 batch.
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
        same("b=2 c=149 f=12,15,0 l=180,190,270 p=90", strokeStatus(), "expected 143 evenly thinned points keeping first and last")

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
    "strokes thinning matches engine for a long curve and three strokes in one batch" to {
        show {
            make(1, Writer.BOX).put(0, 1, 0).place(1, 0, 0, 400, 400).hears(1, 256)
        }
        val box = view(1) as BoxPart

        // 1. One long curve (300 points, same points as Rust `engine.rs` test): expects exact 173 points.
        events.clear()
        main {
            val began = SystemClock.uptimeMillis()
            val down = MotionEvent.obtain(began, began, MotionEvent.ACTION_DOWN, 0f, 0f, 0.5f, 1f, 0, 1f, 1f, 0, 0)
            box.onTouchEvent(down)
            down.recycle()
            val move = MotionEvent.obtain(began, began + 1, MotionEvent.ACTION_MOVE, 1f, 7f, 0.5f, 1f, 0, 1f, 1f, 0, 0)
            for (step in 2..298) {
                move.addBatch(began + step, step.toFloat(), ((step * 7) % 100).toFloat(), 0.5f, 1f, 0)
            }
            box.onTouchEvent(move)
            move.recycle()
            val up = MotionEvent.obtain(began, began + 299, MotionEvent.ACTION_UP, 299f, ((299 * 7) % 100).toFloat(), 0.5f, 1f, 0, 1f, 1f, 0, 0)
            box.onTouchEvent(up)
            up.recycle()
        }
        until("curve strokes event") { events.any { it.startsWith("strokes 1 ") } }
        val curvePoints = parseStrokeEvent(events.first { it.startsWith("strokes 1 ") })
        val expectedCurve = ArrayList<Triple<Float, Float, Int>>().apply {
            for (step in 0..254 step 2) add(Triple(step.toFloat(), ((step * 7) % 100).toFloat(), step))
            add(Triple(255f, ((255 * 7) % 100).toFloat(), 255))
            for (step in 256..299) add(Triple(step.toFloat(), ((step * 7) % 100).toFloat(), step))
        }
        same(expectedCurve, curvePoints, "long curve thinning must match engine exactly")

        // 2. Three strokes in one batch (100 pts at y=10, 3 pts at y=20, 160 pts at y=30; total 263 pts, same as Rust test):
        // expects exact 137 points with all 3 stroke starts (time=0) and ends (99, 10, 159) preserved.
        events.clear()
        main {
            fun sendStroke(y: Float, times: IntArray) {
                val began = SystemClock.uptimeMillis()
                val down = MotionEvent.obtain(began, began, MotionEvent.ACTION_DOWN, times[0].toFloat(), y, 0.5f, 1f, 0, 1f, 1f, 0, 0)
                box.onTouchEvent(down)
                down.recycle()
                if (times.size > 2) {
                    val move = MotionEvent.obtain(began, began + times[1], MotionEvent.ACTION_MOVE, times[1].toFloat(), y, 0.5f, 1f, 0, 1f, 1f, 0, 0)
                    for (at in 2 until times.size - 1) {
                        move.addBatch(began + times[at], times[at].toFloat(), y, 0.5f, 1f, 0)
                    }
                    box.onTouchEvent(move)
                    move.recycle()
                }
                val last = times.last()
                val up = MotionEvent.obtain(began, began + last, MotionEvent.ACTION_UP, last.toFloat(), y, 0.5f, 1f, 0, 1f, 1f, 0, 0)
                box.onTouchEvent(up)
                up.recycle()
            }
            sendStroke(10f, IntArray(100) { it })
            sendStroke(20f, intArrayOf(0, 5, 10))
            sendStroke(30f, IntArray(160) { it })
        }
        until("three strokes event") { events.any { it.startsWith("strokes 1 ") } }
        val threePoints = parseStrokeEvent(events.first { it.startsWith("strokes 1 ") })
        val expectedThree = ArrayList<Triple<Float, Float, Int>>().apply {
            for (step in 0..98 step 2) add(Triple(step.toFloat(), 10f, step))
            add(Triple(99f, 10f, 99))
            add(Triple(0f, 20f, 0))
            add(Triple(10f, 20f, 10))
            for (step in 0..150 step 2) add(Triple(step.toFloat(), 30f, step))
            add(Triple(152f, 30f, 152))
            for (step in 153..159) add(Triple(step.toFloat(), 30f, step))
        }
        same(expectedThree, threePoints, "three strokes thinning must match engine exactly")
    },
)
