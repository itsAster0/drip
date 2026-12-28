package plugin.stand_in

import drip.plugin.App
import drip.plugin.Call

/** No file of a recording may have this in it. */
const val SECRET = "s3cr3t"

class DeskAnswer(private val app: App) : Desk {
    override fun label(call: Call<String>, room: String, copies: Long) {
        call.done("$room x$copies")
    }

    override fun cards(call: Call<Map<String, String>>) {
        call.done(mapOf("card-$SECRET" to "the library", "door-$SECRET" to "the lab"))
        DeskEvents(app).used("used-$SECRET")
    }
}
