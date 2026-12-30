package drip.test

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.os.SystemClock
import android.view.View
import android.view.ViewConfiguration
import drip.renderer.Access
import drip.renderer.BoxPart

private fun World.carryBoxNamed(label: String): BoxPart = main {
    renderer.view.parts().filterIsInstance<BoxPart>().last {
        it.parts().any { child -> (child as? drip.renderer.TextPart)?.lines?.words?.toString() == label }
    }
}

private fun World.carryCenterOf(box: BoxPart): Pair<Int, Int> = main {
    val place = IntArray(2).also(box::getLocationOnScreen)
    place[0] + box.width / 2 to place[1] + box.height / 2
}

/** Dragging text out with `carry`, dropping text onto `takes`, disabled drop targets, limits and screen reader Copy. */
internal val carryDropTests = listOf<Pair<String, World.() -> Unit>>(
    "carry_drop: long press drags text into takes, rejects non-text and long drops, ignores when disabled, and offers Copy" to {
        val carryBox = carryBoxNamed("Carry")
        val dropBox = carryBoxNamed("Drop")
        val lockBox = carryBoxNamed("Lock")
        val (carryX, carryY) = carryCenterOf(carryBox)
        val (dropX, dropY) = carryCenterOf(dropBox)
        val (lockX, lockY) = carryCenterOf(lockBox)

        // Real long press on Carry starts system drag-and-drop and drops plain text onto Drop.
        down(carryX, carryY)
        SystemClock.sleep(ViewConfiguration.getLongPressTimeout().toLong() + 250)
        move(carryX, carryY, dropX, dropY, steps = 15, rest = false)
        up(dropX, dropY)
        until("the dropped text") { "got=hello from drip count=1" in renderer.view.words() }

        // A non-plain-text drag (HTML MIME) is refused.
        down(carryX, carryY)
        main {
            val html = ClipData(ClipDescription("", arrayOf("text/html")), ClipData.Item("<b>no</b>"))
            carryBox.startDragAndDrop(html, View.DragShadowBuilder(carryBox), null, 0)
        }
        SystemClock.sleep(60)
        move(carryX, carryY, dropX, dropY, steps = 10, rest = false)
        up(dropX, dropY)
        settle()
        same(true, main { "got=hello from drip count=1" in renderer.view.words() }, "non-text MIME must be ignored")

        // Text longer than 100,000 UTF-16 code units is refused.
        down(carryX, carryY)
        main {
            val huge = ClipData.newPlainText("", "x".repeat(100_001))
            carryBox.startDragAndDrop(huge, View.DragShadowBuilder(carryBox), null, 0)
        }
        SystemClock.sleep(60)
        move(carryX, carryY, dropX, dropY, steps = 10, rest = false)
        up(dropX, dropY)
        settle()
        same(true, main { "got=hello from drip count=1" in renderer.view.words() }, "text over 100,000 code units must be ignored")

        // Screen reader gets a Copy action on Carry that writes its text to the clipboard.
        val hasCopy = main {
            val info = carryBox.createAccessibilityNodeInfo()
            info.actionList.any { it.id == Access.COPY_CARRY && it.label?.toString() == "Copy" }
        }
        same(true, hasCopy, "screen reader should see Copy action on carry box")
        main {
            val board = activity.getSystemService(ClipboardManager::class.java)
            board?.setPrimaryClip(ClipData.newPlainText("", ""))
            carryBox.performAccessibilityAction(Access.COPY_CARRY, null)
        }
        val copied = main {
            val board = activity.getSystemService(ClipboardManager::class.java)
            board?.primaryClip?.getItemAt(0)?.coerceToText(activity)?.toString()
        }
        same("hello from drip", copied, "Copy action should place carried text on clipboard")

        // When disabled, Drop ignores incoming drops.
        tap(lockX, lockY)
        settle()
        down(carryX, carryY)
        SystemClock.sleep(ViewConfiguration.getLongPressTimeout().toLong() + 250)
        move(carryX, carryY, dropX, dropY, steps = 15, rest = false)
        up(dropX, dropY)
        settle()
        same(true, main { "got=hello from drip count=1" in renderer.view.words() }, "disabled takes must ignore drops")
    },
)
