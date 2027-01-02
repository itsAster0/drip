package plugin.os

import android.content.Context
import android.os.Build
import android.webkit.WebSettings
import android.webkit.WebView
import drip.plugin.App
import java.lang.reflect.Array as Arrays
import java.lang.reflect.InvocationHandler
import java.util.WeakHashMap
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicLong

/** What all rooms of an app share. */
internal class Rooms private constructor(val app: App) {
    /** Which room has kept something under a name. The newest one counts. */
    val names = ConcurrentHashMap<String, Room>()
    /** Every room currently keeping at least one object alive. */
    val active: MutableSet<Room> = ConcurrentHashMap.newKeySet()
    private val asked = ConcurrentHashMap<Long, ArrayBlockingQueue<Value>>()
    private val number = AtomicLong()
    private val roomIds = AtomicLong()

    fun nextOwner(kind: String) = "$kind:${roomIds.incrementAndGet()}"

    /** What an event of the script keeps. It stays until `drop`, or until the engine ends. */
    val events = Room(this, null, app.context, "app") { OsEvents(app).heard(it) }

    fun kept(): List<Kept> {
        val all = LinkedHashSet<Room>(active.size + 1)
        all += events
        all += active
        val out = ArrayList<Kept>()
        for (room in all) {
            for ((name, value) in room.kept) {
                out += Kept(name, value.javaClass.name, room.owner)
            }
        }
        out.sortWith(compareBy<Kept> { it.owner }.thenBy { it.name })
        return out
    }

    fun reply(number: Long, value: Value) {
        asked[number]?.offer(value)
    }

    /** What the app doesn't allow is refused here, whatever a script says. */
    fun may(type: String) {
        if (app.names?.may(type) != true) throw Wrong("the app doesn't allow `$type`")
    }

    /** Waits on this thread for the answer of the script. */
    fun ask(most: Long, tell: (Long) -> Unit): Value? {
        val mine = number.incrementAndGet()
        val answer = ArrayBlockingQueue<Value>(1)
        asked[mine] = answer
        try {
            tell(mine)
            return answer.poll(most, TimeUnit.MILLISECONDS)
        } finally {
            asked -= mine
        }
    }

    companion object {
        private val all = WeakHashMap<App, Rooms>()
        fun of(app: App): Rooms = synchronized(all) { all.getOrPut(app) { Rooms(app) } }
    }
}

/** Does steps, and keeps what they keep: for one view, or for the events of the app when [context] is null. */
internal class Room(
    val rooms: Rooms,
    private val context: Context?,
    private val base: Context,
    val owner: String = "app",
    @Volatile var heard: (Heard) -> Unit,
) {
    val kept = ConcurrentHashMap<String, Any>()
    private val app get() = rooms.app

    /** Does one, and tells the developer what went wrong. */
    fun step(step: Value) {
        try {
            work(step)
        } catch (error: Exception) {
            app.trouble(why(error))
        } catch (error: LinkageError) {
            app.trouble(why(error))
        }
    }

    /** No value may be in it, and the message of an exception of Android can hold one. */
    fun why(error: Throwable) = if (error is Step) "`os` can't do `${error.name}`: ${inside(error.why)}" else "`os` can't do a step: ${inside(error)}"

    private fun inside(error: Throwable) = if (error is Wrong) error.message!! else error.javaClass.name

    fun work(it: Value, inputs: Array<Any?>? = null): Any? = when (it) {
        Value.Nothing, Value.Thing -> null
        is Value.Yes -> it.value
        is Value.Whole -> it.value
        is Value.Part -> it.value
        is Value.Words -> it.value
        is Value.Secret -> it.value
        is Value.Many -> Listed(it.value.map { one -> work(one, inputs) })
        is Value.Pairs -> Paired(it.value.mapValues { (_, one) -> work(one, inputs) })
        Value.App -> app.context.applicationContext
        Value.Here -> context ?: app.activity ?: base
        Value.Screen -> app.activity ?: throw Step("Screen", SecurityException())
        is Value.Input -> (inputs ?: throw Wrong("an input outside of a listener")).getOrElse(it.value.toInt()) { throw Wrong("a function without that input") }
        is Value.Type -> {
            rooms.may(it.value)
            Names.type(it.value)
        }
        is Value.Call -> call(it.value, inputs)
        is Value.Kept -> keep(it.value, inputs)
        is Value.Hears -> Listening(this, it.value, inputs).made
    }

    private fun keep(it: Keep, inputs: Array<Any?>?): Any? {
        if (!it.anew) {
            kept[it.name]?.let { return it }
            // An event finds what a view has. Another view only does when it doesn't say how to make one itself.
            if (it.make == Value.Nothing || context == null) rooms.names[it.name]?.kept?.get(it.name)?.let { return it }
        }
        val made = work(it.make, inputs)
        if (made == null) {
            // What was there before is no answer to a new question.
            if (it.anew && kept.remove(it.name) != null) {
                rooms.names.remove(it.name, this)
                if (kept.isEmpty()) rooms.active -= this
            }
            return null
        }
        if (made === TooNew) return made
        kept[it.name] = made
        rooms.active += this
        rooms.names[it.name] = this
        return made
    }

    private fun drop(name: String) {
        val room = rooms.names.remove(name) ?: return
        room.kept -= name
        if (room.kept.isEmpty()) rooms.active -= room
    }

    /** Forgets everything. */
    fun empty() {
        for (name in kept.keys) rooms.names.remove(name, this)
        kept.clear()
        rooms.active -= this
        heard = {}
    }

    private fun call(it: Do, inputs: Array<Any?>?): Any? {
        if ('.' !in it.name) return own(it, inputs)
        val name = it.name.substringBefore('@')
        if (name.length < it.name.length && Build.VERSION.SDK_INT < it.name.substring(name.length + 1).toInt()) return TooNew
        // First everything inside, so that a failure there keeps its own name.
        val on = work(it.on, inputs)
        if (on === TooNew) return on
        val given = Array(it.inputs.size) { at -> work(it.inputs[at], inputs) }
        try {
            rooms.may(Names.owner(name))
            val member = Names.member(name)
            if (given.size != member.takes.size) throw Wrong("it takes ${member.takes.size} inputs, and got ${given.size}")
            for (at in given.indices) given[at] = fit(given[at], member.takes[at])
            // Reflection says this with an exception that looks like one of Android.
            if (on == null && it.on != Value.Nothing) throw Wrong("there is nothing to call it on")
            return member.use(plain(on), given)
        } catch (error: Exception) {
            throw Step(it.name, error)
        } catch (error: LinkageError) {
            throw Step(it.name, error)
        }
    }

    /** What the bridge can do by itself, for what Android gets back at once. */
    private fun own(it: Do, inputs: Array<Any?>?): Any? {
        fun one(at: Int) = work(it.inputs[at], inputs)
        fun yes(at: Int) = one(at) as? Boolean ?: throw Step(it.name, Wrong("it needs a `bool`"))
        return when (it.name) {
            "pick" -> if (yes(0)) one(1) else one(2)
            "isnt" -> !yes(0)
            "same" -> same(one(0), one(1))
            "among" -> {
                val all = one(0)
                val each: Iterable<Any?> = when {
                    all is Collection<*> -> all
                    all != null && all.javaClass.isArray -> List(Arrays.getLength(all)) { at -> Arrays.get(all, at) }
                    else -> throw Step(it.name, Wrong("it needs a list"))
                }
                val wanted = one(1)
                each.any { same(it, wanted) }
            }
            "item" -> {
                val at = (one(1) as Long).toInt()
                when (val all = one(0)) {
                    is List<*> -> all.getOrNull(at)
                    null -> null
                    else -> if (!all.javaClass.isArray) throw Step(it.name, Wrong("it needs a list")) else if (at in 0 until Arrays.getLength(all)) Arrays.get(all, at) else null
                }
            }
            "each" -> {
                val each = { one: Any? -> work(it.inputs[1], arrayOf(one)) }
                when (val all = one(0)) {
                    null -> null
                    is List<*> -> Listed(all.map(each))
                    else -> if (!all.javaClass.isArray) throw Step(it.name, Wrong("it needs a list")) else Listed(List(Arrays.getLength(all)) { at -> each(Arrays.get(all, at)) })
                }
            }
            "hide" -> Hidden(one(0))
            "drop" -> drop(one(0) as String)
            "web_requested_with" -> {
                rooms.may("android.webkit.WebSettings")
                val settings = one(0) as? WebSettings ?: throw Step(it.name, Wrong("it needs a `WebSettings`"))
                val origins = (one(1) as? Collection<*>)?.mapTo(LinkedHashSet()) { it.toString() }
                    ?: throw Step(it.name, Wrong("it needs a list"))
                From28.requestedWith(settings, origins)
            }
            else -> throw Step(it.name, Wrong("the bridge has no such word"))
        }
    }
}

/** Calls Chromium WebView's boundary interface directly on Android 9+ so apps need no `androidx.webkit` dependency. */
private object From28 {
    fun requestedWith(settings: WebSettings, origins: Set<String>): Boolean {
        if (Build.VERSION.SDK_INT < 28) return false
        return try {
            val loader = WebView.getWebViewClassLoader()
            fun ask(whom: Any?, type: String, name: String, vararg inputs: Any): Any? {
                val method = loader.loadClass("org.chromium.support_lib_boundary.${type}BoundaryInterface")
                    .methods.first { it.name == name }
                return (whom as InvocationHandler).invoke(whom, method, inputs)
            }
            val factory = loader.loadClass("org.chromium.support_lib_glue.SupportLibReflectionUtil")
                .getDeclaredMethod("createWebViewProviderFactory").invoke(null)
            val features = ask(factory, "WebViewProviderFactory", "getSupportedFeatures") as? Array<*>
            if (features == null || "REQUESTED_WITH_HEADER_ALLOW_LIST" !in features) return false
            val converter = ask(factory, "WebViewProviderFactory", "getWebkitToCompatConverter")
            val more = ask(converter, "WebkitToCompatConverter", "convertSettings", settings)
            ask(more, "WebSettings", "setRequestedWithHeaderOriginAllowList", origins)
            true
        } catch (_: Exception) {
            false
        } catch (_: LinkageError) {
            false
        }
    }
}

/** Things of Android all look alike to a script, so the bridge asks them. Everything else is compared as the script would get it. */
private fun same(a: Any?, b: Any?): Boolean {
    val value = told(a)
    return if (value == Value.Thing) a == b else value == told(b)
}

/** What this phone is too old for. Nothing is done with it either. */
internal object TooNew

/** Which call went wrong. */
internal class Step(val name: String, val why: Throwable) : Exception(why)
