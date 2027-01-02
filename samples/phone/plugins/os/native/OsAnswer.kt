package plugin.os

import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import drip.plugin.App
import drip.plugin.Call
import drip.plugin.Error
import drip.plugin.Home
import drip.plugin.Tries
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

class OsAnswer(private val app: App) : Os {
    private val rooms = Rooms.of(app)

    override fun run(call: Tries<List<Value>>, steps: List<Value>, apart: Boolean) =
        does(call, apart) { call.done(steps.map { told(rooms.events.work(it)) }) }

    override fun hear(call: Tries<List<Value>>, steps: List<Value>, apart: Boolean, over: List<Value>) {
        // A room of its own, so what a listener in it hears is the answer. Only the first one counts.
        val room = Room(rooms, null, app.context, rooms.nextOwner("hear")) {}
        val ended = AtomicBoolean()
        var began = false
        fun close() = synchronized(room) {
            if (began) for (step in over) room.step(step)
            room.empty()
        }
        fun end(then: () -> Unit) {
            if (!ended.compareAndSet(false, true)) return
            // Never in the middle of the steps, although one of them can make Android answer at once.
            val last = { close(); then() }
            if (apart) call.work(last) else call.main(last)
        }
        room.heard = { end { call.done(it.values) } }
        call.onCancel { end {} }
        does(call, apart) {
            synchronized(room) {
                // Nobody waits any more, so nothing of it may begin.
                if (ended.get()) return@synchronized
                began = true
                try {
                    for (step in steps) room.work(step)
                } catch (error: Throwable) {
                    // Android may have answered before that, and then its answer counts.
                    if (!ended.compareAndSet(false, true)) return@synchronized app.trouble(room.why(error))
                    close()
                    throw error
                }
            }
        }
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

    /** On the main thread only. */
    private var deaf: (() -> Unit)? = null

    override fun in_front(steps: List<Value>, over: List<Value>) = app.main {
        app.whileVisible {
            for (step in steps) rooms.events.step(step)
            val stop = { for (step in over) rooms.events.step(step) }
            stop
        }
    }

    override fun listening(event: String, yes: Boolean) {
        if (event == "Os.reached") app.main {
            deaf?.invoke()
            deaf = if (yes) app.hearServers { OsEvents(app).reached(it) } else null
        }
        if (yes && event == "Os.woken" && app.context.applicationContext !is Home) app.trouble("nothing can wake the app, because its `Application` isn't a `Home`")
    }

    override fun reply(number: Long, give: Value) = rooms.reply(number, give)

    override fun kept(call: Call<List<Kept>>) = call.main { call.done(rooms.kept()) }

    private val line by lazy {
        // fixed: only how long an idle thread stays, which nobody notices
        ThreadPoolExecutor(1, 1, 10, TimeUnit.SECONDS, LinkedBlockingQueue()) { run ->
            Thread(run, "os").apply { isDaemon = true }
        }.apply { allowCoreThreadTimeOut(true) }
    }
}
