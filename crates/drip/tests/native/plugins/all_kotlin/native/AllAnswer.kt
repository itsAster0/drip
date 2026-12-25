package plugin.all_kotlin

import drip.plugin.App
import drip.plugin.Call
import drip.plugin.Error
import drip.plugin.Image
import drip.plugin.Tries
import plugin.all.All
import plugin.all.AllEvents
import plugin.all.Mark
import plugin.all.Session
import plugin.all.Shape
import plugin.all.Tag
import plugin.all.Tree
import plugin.all.Way
import plugin.all.Slots
import plugin.all.Wide
import java.util.concurrent.CopyOnWriteArrayList

class AllAnswer(private val app: App) : All {
    private val log = CopyOnWriteArrayList<String>()
    private val events = AllEvents(app)

    // From another thread, and after this function is over.
    override fun plain(call: Call<List<String>>, a: Long, b: Double, c: Boolean, d: String) = call.work {
        Thread.sleep(20)
        call.done(listOf("$a", "$b", "$c", d))
    }

    override fun tag(call: Call<Tag>, tag: Tag) = call.done(tag)

    override fun maybe(call: Call<Long?>, a: Long?, b: String?, c: Tag?, d: Long?) =
        call.done(listOfNotNull(a, b?.length?.toLong(), c?.name?.length?.toLong(), d).takeIf { it.isNotEmpty() }?.sum())

    override fun tree(call: Tries<Tree>, tree: Tree) = call.done(tree)
    override fun way(call: Tries<Way>, way: Way, many: List<Way>) = if (many.all { it == way }) call.done(way) else call.fail(Error.Full)

    override fun shape(call: Tries<Shape>, shape: Shape) {
        events.shaped(shape)
        call.done(shape)
    }

    override fun shapes(call: Call<List<Shape>>, shapes: List<Shape>) = call.done(shapes)
    override fun slots(call: Tries<Slots>, slots: Slots) = call.done(slots)
    override fun wide(call: Tries<Wide>, wide: Wide) = call.done(wide)
    override fun marks(call: Call<Map<Mark, Long>>, marks: Map<Mark, Long>, names: Map<String, Shape>) = call.done(marks.mapValues { it.value + names.size })
    override fun names(call: Tries<Map<String, Shape>>, names: Map<String, Shape>) = call.done(names)
    override fun picture(call: Tries<Image>, image: Image, small: Image?) = call.done(small ?: image)
    override fun secret(call: Call<String>, of: String) = call.done(of)
    override fun fails(call: Tries<Unit>, why: Error) = call.fail(why)
    override fun fails_wide(call: Tries<Shape>, why: Error) = call.fail(why)
    override fun breaks(call: Tries<Long>) = call.work { throw IllegalStateException("the password is 1234") }

    override fun open(call: Tries<Unit>, name: String) {
        if (name.isEmpty()) return call.fail(Error.Denied)
        log += "open $name"
        call.onCancel { log += "close $name" }
        call.done(Unit)
    }

    override fun use(call: Tries<String>, session: Session, for_: String) = call.done("$for_ ${session.number > 0}")

    override fun told(text: String) {
        log += "told $text"
        events.heard(text)
        events.done()
    }

    override fun log(call: Call<List<String>>) = call.done(log.toList())
    override fun never(call: Tries<Unit>) = call.onCancel { log += "cancel" }
}
