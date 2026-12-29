package plugin.os

import java.lang.reflect.Proxy

/** Something of Android that the app fills in: what Android calls, and what a script wants done then. */
internal class Listening(private val room: Room, private val listener: Listener) {
    private val calls = listener.calls.groupBy { it.to }

    val made: Any = Names.type(listener.type.also(room.rooms::may)).let { type ->
        if (type.isInterface) through(type) else Extended.all[listener.type]?.invoke(this)
            ?: throw Wrong("this app has no class that extends `${listener.type}`")
    }

    private fun through(type: Class<*>) = Proxy.newProxyInstance(javaClass.classLoader, arrayOf(type)) { self, method, inputs ->
        val all: Array<Any?> = inputs ?: emptyArray()
        when {
            method.declaringClass != Any::class.java -> called(Names.of(method.name, method.parameterTypes), all, method.returnType) { zero(method.returnType) }
            method.name == "equals" -> self === all[0]
            method.name == "hashCode" -> System.identityHashCode(self)
            else -> "a listener of `os` for ${type.name}"
        }
    }

    /** Android calls a function. [above] does what Android does without us. */
    fun called(name: String, inputs: Array<Any?>, type: Class<*>, above: () -> Any?): Any? {
        val reply = calls[name]?.firstOrNull { fits(it, inputs) } ?: return above()
        // One that only hears doesn't change what happens.
        val only = reply.then.isEmpty() && reply.give == null && reply.ask == 0L
        val usual = if (only) above() else null
        for (step in reply.then) guard { room.work(step, inputs) }
        val answer = guard {
            if (reply.ask > 0) room.rooms.ask(reply.ask) { say(reply, inputs, it) } else {
                if (reply.hear != null) say(reply, inputs, 0)
                null
            }
        }
        if (only) return usual
        return guard {
            val back = answer?.takeIf { it != Value.Nothing } ?: reply.give
            if (back == null || type == Void.TYPE) zero(type) else fit(room.work(back, inputs), type)
        } ?: zero(type)
    }

    private fun fits(reply: Reply, inputs: Array<Any?>): Boolean {
        val test = reply.only_if ?: return true
        return guard { room.work(test, inputs) } == true
    }

    private fun say(reply: Reply, inputs: Array<Any?>, number: Long) =
        room.heard(Heard(listener.name, reply.to, reply.hear.orEmpty().map { told(room.work(it, inputs)) }, number))

    /** Nothing may go wrong inside of Android because of a script. */
    private fun <T> guard(run: () -> T): T? = try {
        run()
    } catch (error: Exception) {
        room.rooms.app.trouble(room.why(error))
        null
    } catch (error: LinkageError) {
        room.rooms.app.trouble(room.why(error))
        null
    }

    companion object {
        fun zero(type: Class<*>): Any? = when (type) {
            Boolean::class.java -> false
            Int::class.java -> 0
            Long::class.java -> 0L
            Float::class.java -> 0f
            Double::class.java -> 0.0
            Short::class.java -> 0.toShort()
            Byte::class.java -> 0.toByte()
            Char::class.java -> '\u0000'
            else -> null
        }
    }
}
