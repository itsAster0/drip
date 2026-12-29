package plugin.camera

import android.app.Activity
import android.app.Application
import android.content.Context
import android.graphics.Color
import android.graphics.ImageFormat
import android.graphics.Matrix
import android.graphics.SurfaceTexture
import android.hardware.camera2.CameraAccessException
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CaptureRequest
import android.hardware.camera2.params.OutputConfiguration
import android.hardware.camera2.params.SessionConfiguration
import android.hardware.display.DisplayManager
import android.media.ImageReader
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.os.SystemClock
import android.util.Size
import android.view.Surface
import android.view.TextureView
import android.view.ViewGroup
import android.view.WindowManager
import android.widget.FrameLayout
import drip.plugin.App
import java.util.concurrent.Executor
import kotlin.math.abs
import kotlin.math.max

/**
 * 3-slot newest-frame luminance handoff between the camera callback thread and the decode worker.
 *
 * Guarantees:
 * - Never overwrites the buffer currently held by the decode worker ([inUse]) or the pending slot
 *   ([latest]): with 3 buffers there is always a free write buffer.
 * - Blocks with no timeout while idle/paused, so the worker wakes 0 times while the camera is
 *   paused or closed.
 */
internal class FrameSlot {
    internal class LumaFrame(val data: ByteArray, val width: Int, val height: Int)

    private val lock = Object()
    private val pool = arrayOfNulls<ByteArray>(3) // fixed: one buffer each for writing, waiting and decoding
    private var latest: LumaFrame? = null
    private var inUse: ByteArray? = null
    private var running = false

    @Volatile
    internal var wakeCount = 0
        private set

    fun start(): Boolean = synchronized(lock) {
        if (running) return false
        running = true
        true
    }

    fun stop() {
        synchronized(lock) {
            running = false
            latest = null
            lock.notifyAll()
        }
    }

    fun clearPending() {
        synchronized(lock) {
            latest = null
        }
    }

    /** Returns a buffer not currently held by the worker or parked as [latest]. */
    fun acquireWriteBuffer(needed: Int): ByteArray = synchronized(lock) {
        val pendingData = latest?.data
        for (i in pool.indices) {
            val candidate = pool[i]
            if (candidate !== inUse && candidate !== pendingData) {
                val buf = if (candidate != null && candidate.size >= needed) candidate else ByteArray(needed)
                pool[i] = buf
                return buf
            }
        }
        // Unreachable with 3 slots (at most 1 inUse + 1 pendingData), kept as defensive fallback.
        ByteArray(needed)
    }

    fun publish(data: ByteArray, width: Int, height: Int) {
        synchronized(lock) {
            if (!running) return
            latest = LumaFrame(data, width, height)
            lock.notify()
        }
    }

    /** Blocks without timeout until a frame is published or [stop] is called. */
    fun takeForDecode(): LumaFrame? = synchronized(lock) {
        while (running && latest == null) {
            runCatching { lock.wait() }
            wakeCount++
        }
        if (!running) return null
        val frame = latest ?: return null
        latest = null
        inUse = frame.data
        frame
    }

    fun releaseAfterDecode(data: ByteArray) {
        synchronized(lock) {
            if (inUse === data) inUse = null
        }
    }
}

/**
 * Live `camera2` preview and code scanner view for Android 8-16.
 * Uses `TextureView` so Drip rounded corners (`clipPath`) and overlays work cleanly,
 * copies only the luminance (Y) plane into a 3-buffer newest-frame slot (never a queue)
 * decoded on one dedicated daemon thread at the requested interval, and releases the camera immediately
 * on detach, pause, background, or preemption.
 */
class CameraPreview(private val app: App) : CameraPreviewView {
    private val appContext = app.context.applicationContext
    private val manager = appContext.getSystemService(Context.CAMERA_SERVICE) as? CameraManager
    private val displayManager = appContext.getSystemService(Context.DISPLAY_SERVICE) as? DisplayManager

    private val texture = TextureView(app.context)
    override val view: FrameLayout = object : FrameLayout(app.context) {
        override fun onAttachedToWindow() {
            super.onAttachedToWindow()
            lastReportedState = null
            synchronized(stateLock) {
                attached = true
                surfaceReady = texture.isAvailable
            }
            registerSystemHooks()
            reconcile()
        }

        override fun onDetachedFromWindow() {
            synchronized(stateLock) {
                attached = false
            }
            cancelBusyRetry(reset = true)
            unregisterSystemHooks()
            stopCamera(notifyPaused = false)
            stopWorker()
            super.onDetachedFromWindow()
        }

        override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
            super.onSizeChanged(w, h, oldw, oldh)
            applyTransform()
        }
    }.apply {
        setBackgroundColor(Color.BLACK)
        addView(
            texture,
            ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT),
        )
    }

    // Current props from Drip `show(...)` (main thread; lifecycle flags also read under `stateLock`).
    private var facing: Facing = Facing.Back
    private var torch = false
    @Volatile
    private var kinds: Set<Kind> = setOf(Kind.Qr)
    @Volatile
    private var onCode: (Code) -> Unit = {}
    @Volatile
    private var onState: (State) -> Unit = {}
    private var lastReportedState: State? = null
    private var hooksRegistered = false
    private var visibleHookRegistered = false

    // Camera2 & lifecycle state guarded by `stateLock`.
    private val stateLock = Any()
    private var attached = false
    private var foreground = true
    private var paused = false
    private var surfaceReady = false
    private var generation = 0
    private var inFlightOpening = false
    private var inFlightGen = 0
    private var cameraThread: HandlerThread? = null
    private var cameraHandler: Handler? = null
    private var cameraId: String? = null
    private var cameraDevice: CameraDevice? = null
    private var session: CameraCaptureSession? = null
    private var previewSurface: Surface? = null
    private var imageReader: ImageReader? = null
    private var previewSize: Size? = null
    private var sensorOrientation = 90 // fixed: fallback quarter turn when Android gives no orientation
    private var hasFlash = false
    private var hasContinuousAf = false
    private var activeTorch = false

    @Volatile private lateinit var options: Reading
    private var busyRetry = BusyRetry(0, 0)
    private val mainHandler = Handler(appContext.mainLooper)
    private var pendingBusyRetry: Runnable? = null

    // 3-buffer newest-frame slot + dedicated decoder thread + analysis throttle.
    private val frameSlot = FrameSlot()
    private var workerThread: Thread? = null
    @Volatile private lateinit var scanner: CodeScanner
    private var lastAcceptedFrameMs = 0L

    // Diagnostics for emulator/benchmark measurements (zero overhead in normal runs).
    @Volatile
    internal var framesAnalyzed = 0
        private set
    @Volatile
    internal var lastDecodeNanos = 0L
        private set
    @Volatile
    internal var maxDecodeNanos = 0L
        private set
    @Volatile
    internal var totalDecodeNanos = 0L
        private set
    @Volatile
    internal var framesReceived = 0
        private set
    @Volatile
    internal var currentTransform: Matrix = Matrix()
        private set
    @Volatile
    internal var activePreviewSize: Size? = null
        private set
    @Volatile
    internal var activeAnalysisSize: Size? = null
        private set
    @Volatile
    internal var lastFrameMeanLuma = -1
        private set
    internal val isCameraOpen: Boolean
        get() = synchronized(stateLock) { cameraDevice != null || inFlightOpening }
    internal val hasCameraThread: Boolean
        get() = synchronized(stateLock) { cameraThread != null }
    internal val workerWakeCount: Int
        get() = frameSlot.wakeCount

    init {
        texture.surfaceTextureListener = object : TextureView.SurfaceTextureListener {
            override fun onSurfaceTextureAvailable(surface: SurfaceTexture, width: Int, height: Int) {
                synchronized(stateLock) { surfaceReady = true }
                applyTransform()
                reconcile()
            }

            override fun onSurfaceTextureSizeChanged(surface: SurfaceTexture, width: Int, height: Int) {
                applyTransform()
            }

            override fun onSurfaceTextureDestroyed(surface: SurfaceTexture): Boolean {
                synchronized(stateLock) { surfaceReady = false }
                stopCamera(notifyPaused = false)
                return true
            }

            override fun onSurfaceTextureUpdated(surface: SurfaceTexture) = Unit
        }
    }

    override fun gone() {
        synchronized(stateLock) {
            attached = false
        }
        cancelBusyRetry(reset = true)
        unregisterSystemHooks()
        stopCamera(notifyPaused = false)
        stopWorker()
    }

    override fun show(
        facing: Facing,
        torch: Boolean,
        paused: Boolean,
        kinds: List<Kind>,
        reading: Reading,
        on_state: (State) -> Unit,
        on_code: (Code) -> Unit,
    ) {
        val changed = !::options.isInitialized || reading != options
        if (changed) {
            options = reading
            scanner = CodeScanner(reading.cooldown, reading.confirm, reading.remember.toInt())
            busyRetry = BusyRetry(reading.retries, reading.retry)
        }
        val facingChanged = this.facing != facing || changed
        val pauseChanged = synchronized(stateLock) { this.paused != paused }
        val newKinds = kinds.toSet()
        val kindsChanged = this.kinds != newKinds

        this.facing = facing
        this.torch = torch
        synchronized(stateLock) { this.paused = paused }
        this.kinds = newKinds
        this.onState = on_state
        this.onCode = on_code

        if (facingChanged || pauseChanged || kindsChanged) {
            scanner.reset()
        }
        if (facingChanged) {
            cancelBusyRetry(reset = true)
            stopCamera(notifyPaused = false)
            reconcile()
        } else if (pauseChanged) {
            cancelBusyRetry(reset = !paused)
            reconcile()
        } else {
            updateTorch()
        }
    }

    /** A test sets this while it injects frames. The slot only keeps the newest one, so a live frame would take its place. */
    @Volatile
    internal var onlyInjected = false

    /** Injects a grayscale frame directly into the newest-frame worker (for deterministic tests). */
    internal fun injectFrame(luma: ByteArray, width: Int, height: Int) {
        startWorker()
        val dst = frameSlot.acquireWriteBuffer(luma.size)
        System.arraycopy(luma, 0, dst, 0, luma.size)
        frameSlot.publish(dst, width, height)
    }

    /** Fires the current `on_code` callback directly (used by tests to verify re-entrant safety). */
    internal fun emitCodeForTest(code: Code) {
        onCode(code)
    }

    /** Simulates a `CameraDevice.StateCallback` error/disconnect for a given generation (tests). */
    internal fun currentGenerationForTest(): Int = synchronized(stateLock) { generation }

    internal fun simulateCallbackForTest(gen: Int, isDisconnect: Boolean, errorCode: Int = 0) {
        handleDeviceFailure(device = null, gen = gen, isDisconnect = isDisconnect, errorCode = errorCode)
    }

    private fun reportState(state: State, expectedGen: Int? = null) {
        app.main {
            val ok = synchronized(stateLock) {
                attached && (expectedGen == null || generation == expectedGen)
            }
            if (!ok) return@main
            if (lastReportedState != state) {
                lastReportedState = state
                onState(state)
            }
        }
    }

    private val lifecycleCallbacks = object : Application.ActivityLifecycleCallbacks {
        override fun onActivityPaused(activity: Activity) {
            if (activity === app.activity) {
                synchronized(stateLock) { foreground = false }
                stopCamera(notifyPaused = true)
            }
        }

        override fun onActivityResumed(activity: Activity) {
            if (activity === app.activity) {
                synchronized(stateLock) { foreground = true }
                cancelBusyRetry(reset = true)
                reconcile()
            }
        }

        override fun onActivityCreated(a: Activity, s: Bundle?) = Unit
        override fun onActivityStarted(a: Activity) = Unit
        override fun onActivityStopped(a: Activity) = Unit
        override fun onActivitySaveInstanceState(a: Activity, s: Bundle) = Unit
        override fun onActivityDestroyed(a: Activity) {
            if (a === app.activity) {
                synchronized(stateLock) { foreground = false }
                stopCamera(notifyPaused = false)
            }
        }
    }

    private val displayListener = object : DisplayManager.DisplayListener {
        override fun onDisplayAdded(displayId: Int) = Unit
        override fun onDisplayRemoved(displayId: Int) = Unit
        override fun onDisplayChanged(displayId: Int) {
            app.main { applyTransform() }
        }
    }

    private val availabilityCallback = object : CameraManager.AvailabilityCallback() {
        override fun onCameraAvailable(id: String) {
            app.main {
                val targetId = synchronized(stateLock) { cameraId }
                if (targetId != null && id != targetId) return@main
                val want = synchronized(stateLock) { attached && foreground && !paused }
                if (want && busyRetry.consumeAttempt()) {
                    cancelBusyRetry(reset = false)
                    reconcile()
                }
            }
        }
    }

    private fun scheduleBusyRetry(expectedGen: Int) {
        app.main {
            val active = synchronized(stateLock) {
                generation == expectedGen && attached && foreground && !paused
            }
            if (!active) return@main
            val delay = busyRetry.onBusy() ?: return@main
            cancelBusyRetry(reset = false)
            val task = Runnable {
                pendingBusyRetry = null
                val stillActive = synchronized(stateLock) {
                    generation == expectedGen && attached && foreground && !paused
                }
                if (stillActive && busyRetry.consumeAttempt()) {
                    reconcile()
                }
            }
            pendingBusyRetry = task
            mainHandler.postDelayed(task, delay)
        }
    }

    private fun cancelBusyRetry(reset: Boolean) {
        pendingBusyRetry?.let { mainHandler.removeCallbacks(it) }
        pendingBusyRetry = null
        if (reset) busyRetry.reset()
    }

    private fun registerSystemHooks() {
        if (hooksRegistered) return
        hooksRegistered = true
        (appContext as? Application)?.registerActivityLifecycleCallbacks(lifecycleCallbacks)
        displayManager?.registerDisplayListener(displayListener, Handler(appContext.mainLooper))
        runCatching { manager?.registerAvailabilityCallback(availabilityCallback, Handler(appContext.mainLooper)) }
    }

    private fun unregisterSystemHooks() {
        if (!hooksRegistered) return
        hooksRegistered = false
        (appContext as? Application)?.unregisterActivityLifecycleCallbacks(lifecycleCallbacks)
        runCatching { displayManager?.unregisterDisplayListener(displayListener) }
        runCatching { manager?.unregisterAvailabilityCallback(availabilityCallback) }
    }

    private fun wantOpenLocked(): Boolean = attached && foreground && !paused && surfaceReady

    private fun maybeQuitCameraThreadLocked() {
        // Never quit the handler thread while an openCamera() callback is still in flight,
        // or its onOpened() would be dropped on a dead looper and leak the CameraDevice.
        if (!attached && cameraDevice == null && !inFlightOpening) {
            cameraThread?.quitSafely()
            cameraThread = null
            cameraHandler = null
        }
    }

    private fun reconcile() {
        val (isAttached, isPaused, isForeground, isSurfaceReady) = synchronized(stateLock) {
            intArrayOf(
                if (attached) 1 else 0,
                if (paused) 1 else 0,
                if (foreground) 1 else 0,
                if (surfaceReady) 1 else 0,
            )
        }
        if (isAttached == 0) return
        if (isPaused != 0 || isForeground == 0) {
            stopCamera(notifyPaused = true)
            return
        }
        if (!hasCameraPermission(appContext)) {
            stopCamera(notifyPaused = false)
            reportState(State.Denied)
            return
        }
        if (isSurfaceReady == 0) return
        synchronized(stateLock) {
            // Never start a second open while one is still in flight; when the in-flight open
            // finishes, its callback will close any stale device and call reconcile() if wanted.
            if (inFlightOpening) return
            if (cameraDevice != null) {
                updateTorchLocked()
                return
            }
        }
        openCamera()
    }

    private fun ensureCameraHandlerLocked(): Handler {
        cameraHandler?.let { return it }
        val thread = HandlerThread("camera-control").apply { isDaemon = true; start() }
        val handler = Handler(thread.looper)
        cameraThread = thread
        cameraHandler = handler
        return handler
    }

    private fun openCamera() {
        val mgr = manager
        if (mgr == null) {
            reportState(State.Missing)
            return
        }
        val selected = selectCamera(mgr, facing)
        if (selected == null) {
            reportState(State.Missing)
            return
        }
        val gen: Int
        val handler: Handler
        synchronized(stateLock) {
            if (inFlightOpening || cameraDevice != null || !wantOpenLocked()) return
            gen = ++generation
            inFlightOpening = true
            inFlightGen = gen
            cameraId = selected.id
            sensorOrientation = selected.sensorOrientation
            hasFlash = selected.hasFlash
            hasContinuousAf = selected.hasContinuousAf
            previewSize = selected.previewSize
            activePreviewSize = selected.previewSize
            activeAnalysisSize = selected.analysisSize
            handler = ensureCameraHandlerLocked()
        }
        reportState(State.Starting, gen)
        applyTransform()
        startWorker()
        if (!visibleHookRegistered) {
            app.whileVisible {
                visibleHookRegistered = true
                {
                    visibleHookRegistered = false
                    val isAttached = synchronized(stateLock) {
                        if (attached) foreground = false
                        attached
                    }
                    if (isAttached) stopCamera(notifyPaused = true)
                }
            }
        }

        handler.post {
            val staleBeforeOpen = synchronized(stateLock) {
                if (generation != gen || !wantOpenLocked()) {
                    if (inFlightGen == gen) inFlightOpening = false
                    maybeQuitCameraThreadLocked()
                    true
                } else {
                    false
                }
            }
            if (staleBeforeOpen) {
                if (synchronized(stateLock) { wantOpenLocked() && cameraDevice == null && !inFlightOpening }) {
                    app.main { reconcile() }
                }
                return@post
            }
            try {
                mgr.openCamera(
                    selected.id,
                    object : CameraDevice.StateCallback() {
                        override fun onOpened(device: CameraDevice) {
                            val keep = synchronized(stateLock) {
                                val valid = generation == gen && wantOpenLocked()
                                if (valid) {
                                    if (inFlightGen == gen) inFlightOpening = false
                                    cameraDevice = device
                                    true
                                } else {
                                    false
                                }
                            }
                            if (!keep) {
                                runCatching { device.close() }
                                val shouldReopen = synchronized(stateLock) {
                                    if (inFlightGen == gen) inFlightOpening = false
                                    maybeQuitCameraThreadLocked()
                                    wantOpenLocked() && cameraDevice == null && !inFlightOpening
                                }
                                if (shouldReopen) app.main { reconcile() }
                                return
                            }
                            createSession(device, selected, gen, handler)
                        }

                        override fun onDisconnected(device: CameraDevice) {
                            handleDeviceFailure(device, gen, isDisconnect = true)
                        }

                        override fun onError(device: CameraDevice, error: Int) {
                            handleDeviceFailure(device, gen, isDisconnect = false, errorCode = error)
                        }
                    },
                    handler,
                )
            } catch (_: SecurityException) {
                finishSyncOpenFailure(gen, State.Denied, retryBusy = false)
            } catch (e: CameraAccessException) {
                val busy = e.reason == CameraAccessException.CAMERA_IN_USE ||
                    e.reason == CameraAccessException.MAX_CAMERAS_IN_USE
                val mapped = when {
                    busy -> State.Busy
                    e.reason == CameraAccessException.CAMERA_DISABLED -> State.Disabled
                    else -> State.Failed
                }
                finishSyncOpenFailure(gen, mapped, retryBusy = busy)
            } catch (_: Exception) {
                finishSyncOpenFailure(gen, State.Failed, retryBusy = false)
            }
        }
    }

    private fun finishSyncOpenFailure(gen: Int, state: State, retryBusy: Boolean) {
        val (isCurrent, shouldReopen) = synchronized(stateLock) {
            if (inFlightGen == gen) inFlightOpening = false
            val current = generation == gen
            maybeQuitCameraThreadLocked()
            val reopen = !current && wantOpenLocked() && cameraDevice == null && !inFlightOpening
            current to reopen
        }
        if (isCurrent) {
            if (retryBusy) scheduleBusyRetry(gen)
            reportState(state, gen)
        } else if (shouldReopen) {
            app.main { reconcile() }
        }
    }

    private fun handleDeviceFailure(
        device: CameraDevice?,
        gen: Int,
        isDisconnect: Boolean,
        errorCode: Int = 0,
    ) {
        val sesToClose: CameraCaptureSession?
        val readerToClose: ImageReader?
        val surfaceToRelease: Surface?
        val isCurrent: Boolean
        val shouldReopen: Boolean
        synchronized(stateLock) {
            if (device != null && cameraDevice === device) {
                cameraDevice = null
                sesToClose = session
                readerToClose = imageReader
                surfaceToRelease = previewSurface
                session = null
                imageReader = null
                previewSurface = null
                activeTorch = false
            } else {
                sesToClose = null
                readerToClose = null
                surfaceToRelease = null
            }
            isCurrent = generation == gen
        }
        runCatching { sesToClose?.close() }
        runCatching { device?.close() }
        runCatching { readerToClose?.close() }
        runCatching { surfaceToRelease?.release() }
        synchronized(stateLock) {
            if (inFlightGen == gen) inFlightOpening = false
            maybeQuitCameraThreadLocked()
            shouldReopen = !isCurrent && wantOpenLocked() && cameraDevice == null && !inFlightOpening
        }

        if (!isCurrent) {
            if (shouldReopen) app.main { reconcile() }
            return
        }
        if (isDisconnect) {
            reportState(State.Busy, gen)
            scheduleBusyRetry(gen)
        } else {
            val mapped = when (errorCode) {
                CameraDevice.StateCallback.ERROR_CAMERA_IN_USE,
                CameraDevice.StateCallback.ERROR_MAX_CAMERAS_IN_USE,
                -> {
                    scheduleBusyRetry(gen)
                    State.Busy
                }
                CameraDevice.StateCallback.ERROR_CAMERA_DISABLED -> State.Disabled
                else -> State.Failed
            }
            reportState(mapped, gen)
        }
    }

    private fun createSession(device: CameraDevice, selected: SelectedCamera, gen: Int, handler: Handler) {
        val st = texture.surfaceTexture
        val stale = synchronized(stateLock) { generation != gen || cameraDevice !== device }
        if (st == null || stale) {
            if (!stale) stopCamera(notifyPaused = false)
            return
        }
        st.setDefaultBufferSize(selected.previewSize.width, selected.previewSize.height)
        val pSurface = Surface(st)
        val reader = ImageReader.newInstance(
            selected.analysisSize.width,
            selected.analysisSize.height,
            ImageFormat.YUV_420_888,
            2,
        )
        reader.setOnImageAvailableListener({ r -> onImageAvailable(r) }, handler)
        val oldSurface: Surface?
        val oldReader: ImageReader?
        val becameStale = synchronized(stateLock) {
            if (generation != gen || cameraDevice !== device) {
                oldSurface = null
                oldReader = null
                true
            } else {
                oldSurface = previewSurface
                oldReader = imageReader
                previewSurface = pSurface
                imageReader = reader
                false
            }
        }
        if (becameStale) {
            runCatching { reader.close() }
            runCatching { pSurface.release() }
            return
        }
        runCatching { oldReader?.close() }
        runCatching { oldSurface?.release() }

        val callback = object : CameraCaptureSession.StateCallback() {
            override fun onConfigured(captureSession: CameraCaptureSession) {
                val ok = synchronized(stateLock) {
                    if (generation != gen || cameraDevice !== device) {
                        false
                    } else {
                        session = captureSession
                        true
                    }
                }
                if (!ok) {
                    runCatching { captureSession.close() }
                    return
                }
                app.main { cancelBusyRetry(reset = true) }
                if (startRepeating(device, captureSession, pSurface, reader.surface, gen, handler)) {
                    reportState(State.Ready, gen)
                }
            }

            override fun onConfigureFailed(captureSession: CameraCaptureSession) {
                runCatching { captureSession.close() }
                val current = synchronized(stateLock) { generation == gen }
                if (current) {
                    stopCamera(notifyPaused = false)
                    reportState(State.Failed)
                }
            }
        }

        try {
            if (Build.VERSION.SDK_INT >= 28) {
                From28.createSession(device, listOf(pSurface, reader.surface), callback, handler)
            } else {
                @Suppress("DEPRECATION")
                device.createCaptureSession(listOf(pSurface, reader.surface), callback, handler)
            }
        } catch (_: Exception) {
            val current = synchronized(stateLock) { generation == gen }
            if (current) {
                stopCamera(notifyPaused = false)
                reportState(State.Failed)
            }
        }
    }

    private fun startRepeating(
        device: CameraDevice,
        captureSession: CameraCaptureSession,
        pSurface: Surface,
        aSurface: Surface,
        gen: Int,
        handler: Handler,
    ): Boolean {
        return try {
            val builder = device.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW).apply {
                addTarget(pSurface)
                addTarget(aSurface)
                set(CaptureRequest.CONTROL_MODE, CaptureRequest.CONTROL_MODE_AUTO)
                if (hasContinuousAf) {
                    set(CaptureRequest.CONTROL_AF_MODE, CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE)
                }
                set(CaptureRequest.CONTROL_AE_MODE, CaptureRequest.CONTROL_AE_MODE_ON)
                val wantTorch = torch && hasFlash
                activeTorch = wantTorch
                set(
                    CaptureRequest.FLASH_MODE,
                    if (wantTorch) CaptureRequest.FLASH_MODE_TORCH else CaptureRequest.FLASH_MODE_OFF,
                )
            }
            captureSession.setRepeatingRequest(builder.build(), null, handler)
            true
        } catch (_: Exception) {
            val current = synchronized(stateLock) { generation == gen }
            if (current) {
                stopCamera(notifyPaused = false)
                reportState(State.Failed)
            }
            false
        }
    }

    private fun updateTorch() {
        synchronized(stateLock) { updateTorchLocked() }
    }

    private fun updateTorchLocked() {
        val wantTorch = torch && hasFlash
        if (wantTorch == activeTorch) return
        val device = cameraDevice ?: return
        val captureSession = session ?: return
        val pSurface = previewSurface ?: return
        val aSurface = imageReader?.surface ?: return
        val handler = cameraHandler ?: return
        val gen = generation
        handler.post {
            val valid = synchronized(stateLock) {
                generation == gen && cameraDevice === device && session === captureSession
            }
            if (valid) startRepeating(device, captureSession, pSurface, aSurface, gen, handler)
        }
    }

    private fun stopCamera(notifyPaused: Boolean) {
        val dev: CameraDevice?
        val ses: CameraCaptureSession?
        val surf: Surface?
        val reader: ImageReader?
        val handler: Handler?
        val isPausedOrBg: Boolean
        synchronized(stateLock) {
            generation++
            dev = cameraDevice
            ses = session
            surf = previewSurface
            reader = imageReader
            cameraDevice = null
            session = null
            previewSurface = null
            imageReader = null
            activeTorch = false
            handler = cameraHandler
            isPausedOrBg = paused || !foreground
            // Do NOT clear `inFlightOpening` here: an in-flight `openCamera()` callback will still
            // be delivered on `cameraHandler` and must find it alive so it can close its device.
        }
        val closeWork = {
            runCatching { ses?.stopRepeating() }
            runCatching { ses?.close() }
            runCatching { dev?.close() }
            runCatching { reader?.close() }
            runCatching { surf?.release() }
        }
        if (handler != null) {
            handler.post {
                closeWork()
                synchronized(stateLock) { maybeQuitCameraThreadLocked() }
            }
        } else {
            closeWork()
        }
        frameSlot.clearPending()
        if (notifyPaused && isPausedOrBg) {
            reportState(State.Paused)
        }
    }

    /** Extracts ONLY the Y (luminance) plane at the requested interval into the 3-buffer newest-frame slot. */
    private fun onImageAvailable(reader: ImageReader) {
        val image = try {
            reader.acquireLatestImage()
        } catch (_: Exception) {
            null
        } ?: return
        try {
            framesReceived++
            val active = synchronized(stateLock) { !paused && foreground }
            if (!active || kinds.isEmpty()) return
            val nowMs = SystemClock.elapsedRealtime()
            if (nowMs - lastAcceptedFrameMs < options.interval) return
            lastAcceptedFrameMs = nowMs

            val plane = image.planes[0]
            val w = image.width
            val h = image.height
            val rowStride = plane.rowStride
            val pixelStride = plane.pixelStride
            val buf = plane.buffer
            val needed = w * h
            if (onlyInjected) return
            val dst = frameSlot.acquireWriteBuffer(needed)
            if (pixelStride == 1 && rowStride == w) {
                buf.get(dst, 0, needed)
            } else if (pixelStride == 1) {
                for (y in 0 until h) {
                    buf.position(y * rowStride)
                    buf.get(dst, y * w, w)
                }
            } else {
                for (y in 0 until h) {
                    val rowBase = y * rowStride
                    val outBase = y * w
                    for (x in 0 until w) {
                        dst[outBase + x] = buf.get(rowBase + x * pixelStride)
                    }
                }
            }
            // Sample 16 pixels to track whether the feed is non-black (for sensor-privacy tests).
            var lumaSum = 0
            val step = (needed / 16).coerceAtLeast(1) // fixed: diagnostic luminance samples for privacy tests
            var sCount = 0
            var idx = 0
            while (idx < needed && sCount < 16) { // fixed: diagnostic luminance samples for privacy tests
                lumaSum += dst[idx].toInt() and 0xFF
                idx += step
                sCount++
            }
            if (sCount > 0) lastFrameMeanLuma = lumaSum / sCount
            frameSlot.publish(dst, w, h)
        } catch (_: Exception) {
            // Drop malformed frame without interrupting preview.
        } finally {
            image.close()
        }
    }

    private fun startWorker() {
        if (!frameSlot.start()) return
        workerThread = Thread(
            {
                while (true) {
                    val f = frameSlot.takeForDecode() ?: break
                    try {
                        val activeKinds = kinds
                        if (activeKinds.isEmpty()) continue
                        val startNs = System.nanoTime()
                        val found = try {
                            scanner.scan(f.data, f.width, f.height, activeKinds, SystemClock.elapsedRealtime())
                        } catch (_: Exception) {
                            null
                        }
                        val elapsedNs = System.nanoTime() - startNs
                        framesAnalyzed++
                        lastDecodeNanos = elapsedNs
                        totalDecodeNanos += elapsedNs
                        if (elapsedNs > maxDecodeNanos) maxDecodeNanos = elapsedNs
                        if (found != null) {
                            app.main {
                                val deliver = synchronized(stateLock) { attached && !paused && foreground }
                                if (deliver) onCode(found)
                            }
                        }
                    } finally {
                        frameSlot.releaseAfterDecode(f.data)
                    }
                }
            },
            "camera-decode",
        ).apply {
            isDaemon = true
            priority = Thread.NORM_PRIORITY - 1
            start()
        }
    }

    private fun stopWorker() {
        frameSlot.stop()
        workerThread = null
    }

    /** Applies rotation + center-crop Matrix so the preview is upright and never stretched. */
    internal fun applyTransform() {
        val viewW = view.width.toFloat()
        val viewH = view.height.toFloat()
        val buf = synchronized(stateLock) { previewSize } ?: return
        if (viewW <= 0f || viewH <= 0f) return

        val displayRot = displayRotation()
        val matrix = computeTransform(viewW, viewH, buf.width, buf.height, sensorOrientation, displayRot)
        currentTransform = matrix
        texture.setTransform(matrix)
    }

    private fun displayRotation(): Int {
        val rot = if (Build.VERSION.SDK_INT >= 30) {
            From30.displayRotation(view.context)
        } else {
            @Suppress("DEPRECATION")
            (appContext.getSystemService(Context.WINDOW_SERVICE) as? WindowManager)?.defaultDisplay?.rotation ?: Surface.ROTATION_0
        }
        return when (rot) {
            Surface.ROTATION_90 -> 90 // fixed: display rotation in degrees
            Surface.ROTATION_180 -> 180 // fixed: display rotation in degrees
            Surface.ROTATION_270 -> 270 // fixed: display rotation in degrees
            else -> 0
        }
    }

    private class SelectedCamera(
        val id: String,
        val sensorOrientation: Int,
        val hasFlash: Boolean,
        val hasContinuousAf: Boolean,
        val previewSize: Size,
        val analysisSize: Size,
    )

    private fun selectCamera(mgr: CameraManager, wanted: Facing): SelectedCamera? {
        val targetLens = if (wanted is Facing.Front) {
            CameraCharacteristics.LENS_FACING_FRONT
        } else {
            CameraCharacteristics.LENS_FACING_BACK
        }
        val ids = runCatching { mgr.cameraIdList }.getOrNull() ?: return null
        for (id in ids) {
            val chars = runCatching { mgr.getCameraCharacteristics(id) }.getOrNull() ?: continue
            if (chars.get(CameraCharacteristics.LENS_FACING) != targetLens) continue
            val map = chars.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP) ?: continue
            val previewChoices = map.getOutputSizes(SurfaceTexture::class.java)?.toList().orEmpty()
            val yuvChoices = map.getOutputSizes(ImageFormat.YUV_420_888)?.toList().orEmpty()
            if (previewChoices.isEmpty() || yuvChoices.isEmpty()) continue
            val pSize = pickSize(previewChoices, options)
            // Prefer a stream with the same aspect ratio as the preview so what the user sees is what is read.
            val aSize = pickSizeMatching(yuvChoices, pSize, options)
            val afModes = chars.get(CameraCharacteristics.CONTROL_AF_AVAILABLE_MODES) ?: IntArray(0)
            return SelectedCamera(
                id = id,
                sensorOrientation = chars.get(CameraCharacteristics.SENSOR_ORIENTATION) ?: 90, // fixed: fallback quarter turn when Android gives no orientation
                hasFlash = chars.get(CameraCharacteristics.FLASH_INFO_AVAILABLE) == true,
                hasContinuousAf = CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE in afModes,
                previewSize = pSize,
                analysisSize = aSize,
            )
        }
        return null
    }

    companion object {

        /** Picks the closest size to target, preferring aspect ratio matching [ref]. */
        private fun pickSizeMatching(choices: List<Size>, ref: Size, options: Reading): Size {
            val refRatio = ref.width.toDouble() / ref.height.coerceAtLeast(1)
            val sameAspect = choices.filter { s ->
                abs(s.width.toDouble() / s.height.coerceAtLeast(1) - refRatio) < 0.08 // fixed: match common camera aspect ratios despite rounding
            }
            return pickSize(sameAspect.ifEmpty { choices }, options)
        }

        /** Picks the closest size to target. */
        private fun pickSize(choices: List<Size>, options: Reading): Size {
            val targetArea = options.frame_width * options.frame_height
            val capped = choices.filter { it.width <= options.max_width && it.height <= options.max_height }.ifEmpty { choices }
            return capped.minByOrNull { s ->
                val area = s.width.toLong() * s.height
                val penalty = if (area < targetArea / 2) 10L else 1L // fixed: ranking weight for undersized streams
                abs(area - targetArea) * penalty
            } ?: choices.first()
        }

        /**
         * Computes a center-crop + display-rotation Matrix for `TextureView` so the live image is
         * upright in every phone rotation (0/90/180/270) and never stretched in any view size.
         */
        internal fun computeTransform(
            viewW: Float,
            viewH: Float,
            bufW: Int,
            bufH: Int,
            sensorOrientation: Int,
            displayDeg: Int,
        ): Matrix {
            val matrix = Matrix()
            val cx = viewW / 2f
            val cy = viewH / 2f
            val rotatedDisplay = displayDeg == 90 || displayDeg == 270 // fixed: display rotation in degrees
            val sensorVertical = sensorOrientation == 90 || sensorOrientation == 270 // fixed: display rotation in degrees
            val uprightW = (if (rotatedDisplay xor sensorVertical) bufH else bufW).toFloat()
            val uprightH = (if (rotatedDisplay xor sensorVertical) bufW else bufH).toFloat()
            val scale = max(viewW / uprightW, viewH / uprightH)

            if (rotatedDisplay) {
                val sx = (uprightH * scale) / viewW
                val sy = (uprightW * scale) / viewH
                matrix.setScale(sx, sy, cx, cy)
                matrix.postRotate(if (displayDeg == 90) -90f else 90f, cx, cy) // fixed: display rotation in degrees
            } else {
                val sx = (uprightW * scale) / viewW
                val sy = (uprightH * scale) / viewH
                matrix.setScale(sx, sy, cx, cy)
                if (displayDeg == 180) matrix.postRotate(180f, cx, cy) // fixed: display rotation in degrees
            }
            return matrix
        }
    }
}

private object From28 {
    fun createSession(
        device: CameraDevice,
        surfaces: List<Surface>,
        callback: CameraCaptureSession.StateCallback,
        handler: Handler,
    ) {
        val configs = surfaces.map { OutputConfiguration(it) }
        val executor = Executor { r -> handler.post(r) }
        device.createCaptureSession(SessionConfiguration(SessionConfiguration.SESSION_REGULAR, configs, executor, callback))
    }
}

private object From30 {
    fun displayRotation(context: Context): Int =
        runCatching { context.display?.rotation ?: Surface.ROTATION_0 }.getOrDefault(Surface.ROTATION_0)
}

/**
 * Bounded retry state machine for `.Busy` (preempted / in-use) camera recovery.
 * Allows at most [maxAttempts] automatic reopen attempts (shared between `onCameraAvailable`
 * and fallback backoff timers) so a phone where `onCameraAvailable` never
 * arrives — or fires while the camera is still busy — never enters a retry loop.
 */
internal class BusyRetry(
    val maxAttempts: Long,
    val initialDelay: Long,
) {
    var attempts: Int = 0
        private set
    var waiting: Boolean = false
        private set

    /** Records a `.Busy` failure and returns the next fallback delay in ms, or null once capped. */
    fun onBusy(): Long? {
        if (attempts >= maxAttempts) {
            waiting = false
            return null
        }
        waiting = true
        return initialDelay shl attempts
    }

    /** Consumes one reopen attempt (from `onCameraAvailable` or timer). Returns false if capped. */
    fun consumeAttempt(): Boolean {
        if (!waiting || attempts >= maxAttempts) {
            waiting = false
            return false
        }
        waiting = false
        attempts++
        return true
    }

    /** Resets retry budget after `.Ready`, pause/resume, facing change, or returning to foreground. */
    fun reset() {
        attempts = 0
        waiting = false
    }
}
