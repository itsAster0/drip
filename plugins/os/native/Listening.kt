package plugin.os

import java.lang.invoke.MethodHandles
import java.lang.reflect.Method
import java.lang.reflect.Proxy

/** Something of Android that the app fills in: what Android calls, and what a script wants done then. */
internal class Listening(private val room: Room, private val listener: Listener, inputs: Array<Any?>? = null) {
    private val calls = listener.calls.groupBy { it.to }

    val made: Any = run {
        val types = (listOf(listener.type.substringBefore('(')) + listener.also).map {
            room.rooms.may(it)
            Names.type(it)
        }
        if (types[0].isInterface) through(types) else {
            val name = (listOf(listener.type) + listener.also.toSortedSet()).joinToString(" + ")
            val takes = Names.takes(listener.type)
            if (takes.size != listener.with.size) throw Wrong("`${listener.type}` takes ${takes.size} inputs, and got ${listener.with.size}")
            val given = Array(takes.size) { fit(room.work(listener.with[it], inputs), takes[it]) }
            Extended.make(name, this, given) ?: More.make(name, this, given)
                ?: throw Wrong("this app has no class that extends `$name`. `drip native` writes one into the next APK, when Android lets it")
        }
    }

    private fun through(types: List<Class<*>>) = Proxy.newProxyInstance(javaClass.classLoader, types.toTypedArray()) { self, method, inputs ->
        val all: Array<Any?> = inputs ?: emptyArray()
        // An interface can name these three again, as `Comparator` does.
        when (val name = Names.of(method.name, method.parameterTypes)) {
            "equals(java.lang.Object)" -> self === all[0]
            "hashCode()" -> System.identityHashCode(self)
            "toString()" -> "a listener of `os` for ${types[0].name}"
            else -> called(name, all, method.returnType) { if (method.isDefault) own(method, self, all) else zero(method.returnType) }
        }
    }

    /** What the interface itself does. A plain call would come back here. Android lets one that is accessible through from any class. */
    private fun own(method: Method, self: Any, inputs: Array<Any?>): Any? {
        method.isAccessible = true
        return MethodHandles.lookup().unreflectSpecial(method, method.declaringClass).bindTo(self).invokeWithArguments(*inputs)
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

/** For the classes that `drip` writes. Android can call one while it's still being made, and then nobody is there to hear it. */
internal fun Listening?.called(name: String, inputs: Array<Any?>, type: Class<*>, above: () -> Any?): Any? =
    if (this == null) above() else called(name, inputs, type, above)
