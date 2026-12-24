package plugin.lens

import android.Manifest
import android.content.pm.PackageManager
import drip.plugin.App
import drip.plugin.Error
import drip.plugin.Tries

class LensAnswer(private val app: App) : Lens {
    override fun look(call: Tries<String>) {
        val allowed = app.context.checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED
        if (allowed) call.done("I can see") else call.fail(Error.Failed("Nobody asked the user"))
    }
}
