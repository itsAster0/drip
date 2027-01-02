package plugin.camera

import android.Manifest
import android.app.Activity
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.BitmapFactory
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraManager
import android.provider.MediaStore
import drip.plugin.App
import drip.plugin.Call
import drip.plugin.Error
import drip.plugin.Image
import drip.plugin.Photos
import drip.plugin.Tries
import java.io.File
import java.io.IOException
import java.util.concurrent.atomic.AtomicBoolean

class CameraAnswer(private val app: App) : Camera {
    override fun allow(call: Tries<Unit>) {
        if (hasCameraPermission(app.context)) {
            call.done(Unit)
        } else {
            call.fail(Error.Denied)
        }
    }

    override fun has_torch(call: Call<Boolean>, facing: Facing) {
        call.done(queryHasTorch(app.context, facing))
    }

    override fun zoom_range(call: Call<Zoom>, facing: Facing) {
        call.done(queryZoom(app.context, facing))
    }

    override fun exposure_range(call: Call<Exposure>, facing: Facing) {
        call.done(queryExposure(app.context, facing))
    }

    override fun allow_audio(call: Tries<Unit>) {
        if (hasAudioPermission(app.context)) {
            call.done(Unit)
        } else {
            call.fail(Error.Denied)
        }
    }

    override fun photo(call: Tries<Photo?>, facing: Facing, max_side: Long, max_size: Long, limits: Limits) {
        val (bytes, reserve, cache, parallel) = limits
        if (bytes <= 0 || reserve < 0 || bytes > Long.MAX_VALUE - reserve) return call.fail(Error.Full)
        Photos.checkLimits(max_side, max_size)?.let {
            call.fail(it)
            return
        }
        if (!hasCameraPermission(app.context)) {
            call.fail(Error.Denied)
            return
        }
        val appContext = app.context.applicationContext
        val temp: File
        try {
            temp = CameraFiles.shelf.begin(appContext.cacheDir, bytes, reserve, parallel)
        } catch (problem: CameraProblem) {
            call.fail(problem.why)
            return
        } catch (_: Exception) {
            call.fail(Error.Full)
            return
        }

        val (token, uri) = CameraFiles.register(appContext, temp)
        val cleaned = AtomicBoolean(false)
        val cancelled = AtomicBoolean(false)
        fun cleanup() {
            cancelled.set(true)
            if (cleaned.compareAndSet(false, true)) {
                CameraFiles.unregister(token)
                CameraFiles.shelf.abort(temp)
            }
        }

        val intent = Intent(MediaStore.ACTION_IMAGE_CAPTURE).apply {
            putExtra(MediaStore.EXTRA_OUTPUT, uri)
            clipData = ClipData.newRawUri("photo", uri)
            addFlags(Intent.FLAG_GRANT_WRITE_URI_PERMISSION or Intent.FLAG_GRANT_READ_URI_PERMISSION)
            val lens = if (facing is Facing.Front) 1 else 0
            putExtra("android.intent.extras.CAMERA_FACING", lens)
            putExtra("android.intent.extras.LENS_FACING_FRONT", if (facing is Facing.Front) 1 else 0)
            putExtra("android.intent.extra.USE_FRONT_CAMERA", facing is Facing.Front)
        }

        call.onCancel { cleanup() }
        call.launch(intent) { status, _ ->
            if (status == Activity.RESULT_CANCELED) {
                cleanup()
                call.done(null)
                return@launch
            }
            if (status != Activity.RESULT_OK) {
                cleanup()
                call.fail(Error.Failed("No photo was taken"))
                return@launch
            }
            call.work {
                if (!cleaned.compareAndSet(false, true)) return@work
                CameraFiles.unregister(token)
                var resized: File? = null
                try {
                    val length = temp.length()
                    if (length <= 0L) {
                        CameraFiles.shelf.abort(temp)
                        call.fail(Error.Failed("No photo was saved"))
                        return@work
                    }
                    if (length > bytes) {
                        CameraFiles.shelf.abort(temp)
                        call.fail(Error.Failed("Photo is larger than $bytes bytes"))
                        return@work
                    }
                    if (max_side > 0L || max_size > 0L) {
                        val out = File(temp.parentFile, "${temp.nameWithoutExtension}-resized.jpg")
                        resized = out
                        val problem = Photos.shrink(
                            raw = temp,
                            out = out,
                            maxSide = max_side.toInt(),
                            maxSize = max_size,
                            reserve = reserve,
                            cancelled = { cancelled.get() },
                        )
                        if (problem != null) {
                            out.delete()
                            CameraFiles.shelf.abort(temp)
                            call.fail(problem)
                            return@work
                        }
                        val stored = CameraFiles.shelf.commit(appContext.cacheDir, temp, out.length(), cache, source = out)
                        call.done(Photo("photo.jpg", "image/jpeg", stored.length(), Image(stored)))
                        return@work
                    }
                    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
                    BitmapFactory.decodeFile(temp.path, bounds)
                    if (bounds.outWidth <= 0 || bounds.outHeight <= 0) {
                        CameraFiles.shelf.abort(temp)
                        call.fail(Error.Failed("This isn't a readable photo"))
                        return@work
                    }
                    val mime = bounds.outMimeType?.takeIf { it.startsWith("image/") } ?: "image/jpeg"
                    val ext = when (mime) {
                        "image/png" -> "png"
                        "image/webp" -> "webp"
                        "image/heic" -> "heic"
                        "image/heif" -> "heif"
                        else -> "jpg"
                    }
                    val stored = CameraFiles.shelf.commit(appContext.cacheDir, temp, length, cache)
                    call.done(Photo("photo.$ext", mime, stored.length(), Image(stored)))
                } catch (_: IOException) {
                    resized?.delete()
                    CameraFiles.shelf.abort(temp)
                    if (!cancelled.get()) call.fail(Error.Failed("This photo can't be saved"))
                } catch (problem: CameraProblem) {
                    resized?.delete()
                    CameraFiles.shelf.abort(temp)
                    call.fail(problem.why)
                } catch (_: Exception) {
                    resized?.delete()
                    CameraFiles.shelf.abort(temp)
                    call.fail(Error.Failed("This photo can't be saved"))
                }
            }
        }
    }
}

internal fun hasCameraPermission(context: Context): Boolean =
    context.checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED

internal fun queryHasTorch(context: Context, facing: Facing): Boolean {
    val manager = context.getSystemService(Context.CAMERA_SERVICE) as? CameraManager ?: return false
    val wanted = if (facing is Facing.Front) {
        CameraCharacteristics.LENS_FACING_FRONT
    } else {
        CameraCharacteristics.LENS_FACING_BACK
    }
    return try {
        manager.cameraIdList.any { id ->
            val chars = manager.getCameraCharacteristics(id)
            chars.get(CameraCharacteristics.LENS_FACING) == wanted &&
                chars.get(CameraCharacteristics.FLASH_INFO_AVAILABLE) == true
        }
    } catch (_: Exception) {
        false
    }
}
