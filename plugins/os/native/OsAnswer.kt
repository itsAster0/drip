package plugin.os

import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import drip.plugin.App
import drip.plugin.Error
import drip.plugin.Home
import drip.plugin.Tries
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit

class OsAnswer(private val app: App) : Os {
    private val rooms = Rooms.of(app)

    override fun run(call: Tries<List<Value>>, steps: List<Value>, apart: Boolean) =
        does(call, apart) { call.done(steps.map { told(rooms.events.work(it)) }) }

    override fun hear(call: Tries<List<Value>>, steps: List<Value>, apart: Boolean) = does(call, apart) {
        // A room of its own, so what a listener in it hears is the answer. Only the first one counts.
        val room = Room(rooms, null, app.context) { call.done(it.values) }
        for (step in steps) room.work(step)
    }

    override fun open(call: Tries<List<Value>>, intent: Value, then: List<Value>) = does(call, false) {
        val opens = rooms.events.work(intent) as? Intent ?: throw Wrong("this isn't an `Intent`")
        call.launch(opens) { result, data ->
            val inputs = arrayOf<Any?>(result, data?.takeUnless(::isOwn))
            tried(call) { call.done(then.map { told(rooms.events.work(it, inputs)) }) }
        }
    }

    /** Whoever answers can write any address, and this app may read files that nobody else can. */
    private fun isOwn(data: Intent): Boolean {
        val more = data.clipData
        val all = listOf(data.data) + (0 until (more?.itemCount ?: 0)).map { more!!.getItemAt(it).uri }
        return all.any { it != null && isOwn(it) }
    }

    private fun isOwn(address: Uri) = when (address.scheme?.lowercase()) {
        "content" -> address.authority.orEmpty().substringAfter('@').startsWith(app.context.packageName)
        "file" -> true
        else -> false
    }

    private fun does(call: Tries<List<Value>>, apart: Boolean, run: () -> Unit) =
        if (apart) call.work { tried(call, run) } else call.main { tried(call, run) }

    private fun tried(call: Tries<List<Value>>, run: () -> Unit) {
        val error = try {
            return run()
        } catch (error: Exception) {
            error
        } catch (error: LinkageError) {
            error
        }
        app.trouble(rooms.events.why(error))
        call.fail(when ((error as? Step)?.why) {
            is SecurityException -> Error.Denied
            is ActivityNotFoundException -> Error.Failed("No app on this phone can do that")
            else -> Error.Failed("This phone can't do that")
        })
    }

    override fun tell(steps: List<Value>, apart: Boolean) {
        val work = { for (step in steps) rooms.events.step(step) }
        // One after the other, as the script has told them.
        if (apart) line.execute(work) else app.main(work)
    }

    override fun listening(event: String, yes: Boolean) {
        if (yes && event == "Os.woken" && app.context.applicationContext !is Home) app.trouble("nothing can wake the app, because its `Application` isn't a `Home`")
    }

    override fun reply(number: Long, give: Value) = rooms.reply(number, give)

    private val line by lazy {
        // fixed: only how long an idle thread stays, which nobody notices
        ThreadPoolExecutor(1, 1, 10, TimeUnit.SECONDS, LinkedBlockingQueue()) { run ->
            Thread(run, "os").apply { isDaemon = true }
        }.apply { allowCoreThreadTimeOut(true) }
    }
}
