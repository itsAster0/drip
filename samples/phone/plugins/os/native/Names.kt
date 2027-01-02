package plugin.os

import android.os.BaseBundle
import java.lang.reflect.Array as Arrays
import java.lang.reflect.InvocationTargetException
import java.util.concurrent.ConcurrentHashMap

/** A step that can't be done. The message has only names of classes and functions, and never a value. */
internal class Wrong(message: String) : Exception(message)

/** What a name such as `android.webkit.WebView.loadUrl(java.lang.String)` stands for. */
internal class Member(val takes: Array<Class<*>>, val use: (on: Any?, inputs: Array<Any?>) -> Any?)

/** Finds classes and functions by their names, each only once. */
internal object Names {
    /** Android's own classes, and then those of the app. [Rooms.may] says which of them a script gets. */
    private val android = Names::class.java.classLoader
    private val types = ConcurrentHashMap<String, Class<*>>()
    private val members = ConcurrentHashMap<String, Member>()

    init {
        for (type in listOf(
            Boolean::class.java, Byte::class.java, Char::class.java, Short::class.java, Int::class.java, Long::class.java, Float::class.java,
            Double::class.java,
        )) types[type.name] = type
    }

    fun type(name: String): Class<*> = types[name] ?: run {
        val found = if (name.endsWith("[]")) Arrays.newInstance(type(name.dropLast(2)), 0).javaClass else try {
            Class.forName(name, false, android)
        } catch (_: ClassNotFoundException) {
            throw Wrong("this phone has no class `$name`")
        }
        types[name] = found
        found
    }

    fun member(name: String): Member = members[name] ?: find(name).also { members[name] = it }

    /** The class in a name. */
    fun owner(name: String) = name.substringBefore('(').substringBeforeLast('.', "")

    /** The types in the `( )` of a name. */
    fun takes(name: String): Array<Class<*>> {
        val inside = name.substringAfter('(', "").removeSuffix(")")
        return if (inside.isEmpty()) NOTHING else inside.split(',').map(::type).toTypedArray()
    }

    /** As [member] writes it, for what Android calls. */
    fun of(name: String, takes: Array<Class<*>>) = takes.joinToString(",", "$name(", ")") { it.typeName }

    private fun find(name: String): Member {
        val path = name.substringBefore('(').removeSuffix("=")
        val owner = type(owner(name))
        val last = path.substringAfterLast('.')
        try {
            if ('(' !in name) {
                val field = owner.getField(last)
                return if (name.endsWith('=')) Member(arrayOf(field.type)) { on, inputs -> field.set(on, inputs[0]) } else Member(NOTHING) { on, _ -> field.get(on) }
            }
            val takes = takes(name)
            if (last == "new") return owner.getConstructor(*takes).let { made -> Member(takes) { _, inputs -> open { made.newInstance(*inputs) } } }
            val method = owner.getMethod(last, *takes)
            return Member(takes) { on, inputs -> open { method.invoke(on, *inputs) } }
        } catch (_: NoSuchMethodException) {
            throw Wrong("this phone has no `$name`")
        } catch (_: NoSuchFieldException) {
            throw Wrong("this phone has no `$name`")
        }
    }

    /** With the exception of Android itself, and not the one that is around it. */
    private inline fun open(run: () -> Any?): Any? = try {
        run()
    } catch (error: InvocationTargetException) {
        throw error.targetException
    }

    private val NOTHING = emptyArray<Class<*>>()
}

/** Makes a value of a script fit an input of Android. */
internal fun fit(value: Any?, type: Class<*>): Any? = when {
    value == null || value === TooNew -> if (type.isPrimitive && type != Void.TYPE) throw Wrong("nothing, for a `${type.name}`") else null
    value is Hidden -> fit(value.value, type)
    value is Long -> when (type) {
        Long::class.java, Long::class.javaObjectType -> value
        Float::class.java, Float::class.javaObjectType -> value.toFloat()
        Double::class.java, Double::class.javaObjectType -> value.toDouble()
        // A colour such as 0xFF000000 is one too.
        Int::class.java -> if (value in Int.MIN_VALUE..0xFFFF_FFFFL) value.toInt() else throw Wrong("a number that is too large for an `int`")
        Short::class.java -> if (value in Short.MIN_VALUE..Short.MAX_VALUE) value.toShort() else throw Wrong("a number that is too large for a `short`")
        Byte::class.java -> if (value in Byte.MIN_VALUE..0xFF) value.toByte() else throw Wrong("a number that is too large for a `byte`")
        Char::class.java -> if (value in 0..0xFFFF) value.toInt().toChar() else throw Wrong("a number that is too large for a `char`")
        else -> plain(value).takeIf(type::isInstance) ?: unfit("an `int`", type)
    }
    value is Double -> when (type) {
        Double::class.java -> value
        Float::class.java, Float::class.javaObjectType -> value.toFloat()
        else -> if (type.isInstance(value)) value else unfit("a `num`", type)
    }
    value is Boolean -> if (type == Boolean::class.java || type.isInstance(value)) value else unfit("a `bool`", type)
    value is String -> when {
        type.isInstance(value) -> value
        type == ByteArray::class.java -> value.encodeToByteArray()
        else -> unfit("a `text`", type)
    }
    value is Listed -> when {
        type.isArray -> Arrays.newInstance(type.componentType!!, value.size).also { all ->
            value.forEachIndexed { at, one -> Arrays.set(all, at, fit(one, type.componentType!!)) }
        }
        type.isAssignableFrom(ArrayList::class.java) -> plain(value)
        type.isAssignableFrom(LinkedHashSet::class.java) -> value.mapTo(LinkedHashSet(), ::plain)
        else -> unfit("a list", type)
    }
    value is Paired -> if (type.isAssignableFrom(LinkedHashMap::class.java)) plain(value) else unfit("a map", type)
    type.isInstance(value) || type.isPrimitive -> value
    else -> unfit("a `${value.javaClass.name}`", type)
}

private fun unfit(what: String, type: Class<*>): Nothing = throw Wrong("$what, for a `${type.typeName}`")

/** A list and a map of a script, before anybody knows what Android wants. They are classes of their own, because Android has lists too. */
internal class Listed(all: List<Any?>) : ArrayList<Any?>(all)
internal class Paired(all: Map<String, Any?>) : LinkedHashMap<String, Any?>(all)

/** Something that goes to the script as `.Secret`. */
internal class Hidden(val value: Any?)

/** For an input that takes anything: a small number is an `Integer`, as Android's own code would have it. */
internal fun plain(value: Any?): Any? = when (value) {
    is Hidden -> plain(value.value)
    is Long -> if (value in Int.MIN_VALUE..Int.MAX_VALUE) value.toInt() else value
    is Listed -> value.mapTo(ArrayList(), ::plain)
    is Paired -> value.entries.associateTo(LinkedHashMap()) { (key, one) -> key to plain(one) }
    else -> value
}

/** What Android gave, for the script. An object of Android stays here. */
internal fun told(value: Any?): Value = when (value) {
    null, Unit, TooNew -> Value.Nothing
    is Hidden -> when (val it = told(value.value)) {
        is Value.Words -> Value.Secret(it.value)
        is Value.Nothing, is Value.Secret -> it
        else -> throw Wrong("only a text can be hidden")
    }
    is Boolean -> Value.Yes(value)
    is Float, is Double -> Value.Part((value as Number).toDouble())
    is Number -> Value.Whole(value.toLong())
    is Char -> Value.Whole(value.code.toLong())
    is CharSequence -> Value.Words(value.toString())
    is Enum<*> -> Value.Words(value.name)
    is Collection<*> -> Value.Many(value.map(::told))
    is BaseBundle -> Value.Pairs(value.keySet().associateWith { @Suppress("DEPRECATION") told(value.get(it)) })
    is Map<*, *> -> Value.Pairs(value.entries.associate { (key, one) -> key.toString() to told(one) })
    else -> if (value.javaClass.isArray) Value.Many(List(Arrays.getLength(value)) { told(Arrays.get(value, it)) }) else Value.Thing
}
