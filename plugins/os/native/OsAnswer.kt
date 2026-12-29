package plugin.os

import drip.plugin.App
import drip.plugin.Error
import drip.plugin.Tries

class OsAnswer(private val app: App) : Os {
    private val rooms = Rooms.of(app)

    override fun run(call: Tries<List<Value>>, steps: List<Value>, apart: Boolean) {
        val work = {
            try {
                call.done(steps.map { told(rooms.events.work(it)) })
            } catch (error: Exception) {
                app.trouble(rooms.events.why(error))
                call.fail(if ((error as? Step)?.why is SecurityException) Error.Denied else Error.Failed("This phone can't do that"))
            } catch (error: LinkageError) {
                app.trouble(rooms.events.why(error))
                call.fail(Error.Failed("This phone can't do that"))
            }
        }
        if (apart) call.work(work) else call.main(work)
    }

    override fun tell(steps: List<Value>, apart: Boolean) {
        val work = { for (step in steps) rooms.events.step(step) }
        // One after the other, as the script has told them.
        if (apart) line.execute(work) else app.main(work)
    }

    override fun reply(number: Long, give: Value) = rooms.reply(number, give)

    private val line by lazy {
        java.util.concurrent.ThreadPoolExecutor(1, 1, 10, java.util.concurrent.TimeUnit.SECONDS, java.util.concurrent.LinkedBlockingQueue()) { run ->
            Thread(run, "os").apply { isDaemon = true }
        }.apply { allowCoreThreadTimeOut(true) }
    }
}
