package drip.test

import android.app.Activity
import android.app.Instrumentation
import android.content.Intent
import android.os.Bundle
import android.util.Log

class Wrong(message: String) : Exception(message)

fun check(good: Boolean, message: () -> String) {
    if (!good) throw Wrong(message())
}

fun same(expected: Any?, found: Any?, what: String = "") = check(expected == found) { "$what: expected $expected, found $found" }

/** Runs every test in an activity of its own and says how many failed. `-e only name` runs those with that in their name. */
class Runner : Instrumentation() {
    private var only = ""

    override fun onCreate(arguments: Bundle) {
        super.onCreate(arguments)
        only = arguments.getString("only") ?: ""
        start()
    }

    override fun onStart() {
        super.onStart()
        var failed = 0
        val report = StringBuilder()
        val chosen = (tests + libraryTests).filter { only in it.first }
        for ((name, test) in chosen) {
            var world: World? = null
            val result = try {
                world = World(this, library = name.startsWith("library"))
                world.test()
                "ok"
            } catch (error: Throwable) {
                failed++
                Log.e("drip", name, error)
                "FAILED: $error at " + error.stackTrace.filter { "drip" in it.className }.take(4).joinToString { "${it.fileName}:${it.lineNumber}" }
            } finally {
                world?.close()
            }
            sendStatus(0, Bundle().apply { putString("stream", "$name: $result\n") })
        }
        report.append("${chosen.size} tests, $failed failed")
        finish(if (failed == 0) Activity.RESULT_OK else Activity.RESULT_CANCELED, Bundle().apply { putString("stream", report.toString()) })
    }

    fun open(library: Boolean): Activity = startActivitySync(
        Intent().setClassName("drip.demo", "drip.demo.DemoActivity").apply { if (!library) putExtra("empty", true) }
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK),
    )
}
