package drip.test

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Intent
import android.net.Uri
import android.os.Parcel
import android.os.SystemClock
import android.view.View
import android.view.ViewConfiguration
import drip.renderer.Access
import drip.renderer.BoxPart
import java.io.File

private fun World.carryBoxNamed(label: String): BoxPart = main {
    renderer.view.parts().filterIsInstance<BoxPart>().last {
        it.parts().any { child -> (child as? drip.renderer.TextPart)?.lines?.words?.toString() == label }
    }
}

private fun World.carryCenterOf(box: BoxPart): Pair<Int, Int> = main {
    val place = IntArray(2).also(box::getLocationOnScreen)
    place[0] + box.width / 2 to place[1] + box.height / 2
}

private fun emptyPlainTextClip(): ClipData {
    val parcel = Parcel.obtain()
    try {
        ClipDescription("", arrayOf(ClipDescription.MIMETYPE_TEXT_PLAIN)).writeToParcel(parcel, 0)
        parcel.writeInt(0) // no icon
        parcel.writeInt(0) // 0 items
        parcel.setDataPosition(0)
        return ClipData.CREATOR.createFromParcel(parcel)
    } finally {
        parcel.recycle()
    }
}

/** Dragging text out with `carry`, dropping text onto `takes`, security checks on clips, disabled drop targets, and screen reader Copy. */
internal val carryDropTests = listOf<Pair<String, World.() -> Unit>>(
    "carry_drop: long press drags text, refuses URIs, Intents, empty and long clips, accepts text beside URI, ignores disabled, offers Copy" to {
        val carryBox = carryBoxNamed("Carry")
        val dropBox = carryBoxNamed("Drop")
        val lockBox = carryBoxNamed("Lock")
        val (carryX, carryY) = carryCenterOf(carryBox)
        val (dropX, dropY) = carryCenterOf(dropBox)
        val (lockX, lockY) = carryCenterOf(lockBox)

        fun dragClip(clip: ClipData) {
            down(carryX, carryY)
            main {
                carryBox.startDragAndDrop(clip, View.DragShadowBuilder(carryBox), null, 0)
            }
            SystemClock.sleep(60)
            move(carryX, carryY, dropX, dropY, steps = 10, rest = false)
            up(dropX, dropY)
            settle()
        }

        // 1. Real long press on Carry starts system drag-and-drop and drops plain text onto Drop.
        down(carryX, carryY)
        SystemClock.sleep(ViewConfiguration.getLongPressTimeout().toLong() + 250)
        move(carryX, carryY, dropX, dropY, steps = 15, rest = false)
        up(dropX, dropY)
        until("the dropped text") { "got=hello from drip count=1" in renderer.view.words() }

        // 2. An item with only a file:// URI pointing to an app file (even with MIMETYPE_TEXT_PLAIN) must never be opened or accepted.
        val secretFile = File(activity.filesDir, "drop-secret.txt").apply { writeText("top secret file content") }
        val fileUri = Uri.fromFile(secretFile)
        val uriOnlyClip = ClipData(ClipDescription("", arrayOf(ClipDescription.MIMETYPE_TEXT_PLAIN)), ClipData.Item(fileUri))
        same(null, BoxPart.dropText(uriOnlyClip), "URI-only item must be refused without reading the file")
        dragClip(uriOnlyClip)
        same(true, main { "got=hello from drip count=1" in renderer.view.words() }, "URI-only drop must be ignored")

        // 3. An item with only a content:// URI pointing to a provider must never be opened or accepted.
        val contentUri = Uri.parse("content://drip.demo.blocked/secret")
        val contentClip = ClipData(ClipDescription("", arrayOf(ClipDescription.MIMETYPE_TEXT_PLAIN)), ClipData.Item(contentUri))
        same(null, BoxPart.dropText(contentClip), "content:// URI-only item must be refused")
        dragClip(contentClip)
        same(true, main { "got=hello from drip count=1" in renderer.view.words() }, "content:// URI drop must be ignored")

        // 4. An item with only an Intent must be refused.
        val intentClip = ClipData(
            ClipDescription("", arrayOf(ClipDescription.MIMETYPE_TEXT_PLAIN)),
            ClipData.Item(Intent("android.intent.action.VIEW", fileUri)),
        )
        same(null, BoxPart.dropText(intentClip), "Intent-only item must be refused")
        dragClip(intentClip)
        same(true, main { "got=hello from drip count=1" in renderer.view.words() }, "Intent-only drop must be ignored")

        // 5. A clip without items and a clip with empty text must be refused.
        val emptyClip = emptyPlainTextClip()
        same(0, emptyClip.itemCount, "empty clip should have 0 items")
        same(null, BoxPart.dropText(emptyClip), "clip without items must be refused")
        dragClip(ClipData.newPlainText("", ""))
        same(true, main { "got=hello from drip count=1" in renderer.view.words() }, "empty text drop must be ignored")

        // 6. A non-plain-text MIME (HTML) is refused.
        dragClip(ClipData(ClipDescription("", arrayOf("text/html")), ClipData.Item("<b>no</b>")))
        same(true, main { "got=hello from drip count=1" in renderer.view.words() }, "non-text MIME must be ignored")

        // 7. Text longer than 100,000 UTF-16 code units is refused.
        val hugeClip = ClipData.newPlainText("", "x".repeat(100_001))
        same(null, BoxPart.dropText(hugeClip), "text over 100,000 code units must be refused")
        dragClip(hugeClip)
        same(true, main { "got=hello from drip count=1" in renderer.view.words() }, "long text drop must be ignored")

        // 8. An item with both text and a URI delivers only the text and never reads the URI.
        val textAndUri = ClipData(
            ClipDescription("", arrayOf(ClipDescription.MIMETYPE_TEXT_PLAIN)),
            ClipData.Item("only the text", null, fileUri),
        )
        same("only the text", BoxPart.dropText(textAndUri), "text + URI item should yield only the text")
        dragClip(textAndUri)
        until("text from text+URI item delivered") { "got=only the text count=2" in renderer.view.words() }
        secretFile.delete()

        // 9. Screen reader gets a Copy action on Carry that writes its text to the clipboard.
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
            board?.primaryClip?.getItemAt(0)?.text?.toString()
        }
        same("hello from drip", copied, "Copy action should place carried text on clipboard")

        // 10. When disabled, Drop ignores incoming drops.
        tap(lockX, lockY)
        settle()
        down(carryX, carryY)
        SystemClock.sleep(ViewConfiguration.getLongPressTimeout().toLong() + 250)
        move(carryX, carryY, dropX, dropY, steps = 15, rest = false)
        up(dropX, dropY)
        settle()
        same(true, main { "got=only the text count=2" in renderer.view.words() }, "disabled takes must ignore drops")
    },
)
