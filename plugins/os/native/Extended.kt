// `drip android` wrote this file from Android's own classes. A change here is lost.
@file:Suppress("DEPRECATION", "OVERRIDE_DEPRECATION", "RedundantNullableReturnType", "UNCHECKED_CAST", "USELESS_CAST", "NewApi", "UNUSED_PARAMETER", "PLATFORM_CLASS_MAPPED_TO_KOTLIN")

package plugin.os

/** Android makes an interface from a script, but not a class. These pass on what Android calls. */
internal object Extended {
    fun make(name: String, to: Listening, v: Array<Any?>): Any? = when (name) {
        "android.animation.AnimatorListenerAdapter" -> ExtendedAnimatorListenerAdapter(to)
        "android.bluetooth.BluetoothGattCallback" -> ExtendedBluetoothGattCallback(to)
        "android.bluetooth.le.ScanCallback" -> ExtendedScanCallback(to)
        "android.content.BroadcastReceiver" -> ExtendedBroadcastReceiver(to)
        "android.database.ContentObserver" -> ExtendedContentObserver(to)
        "android.hardware.biometrics.BiometricPrompt\$AuthenticationCallback" -> ExtendedAuthenticationCallback(to)
        "android.hardware.camera2.CameraDevice\$StateCallback" -> ExtendedStateCallback(to)
        "android.media.AudioDeviceCallback" -> ExtendedAudioDeviceCallback(to)
        "android.media.projection.MediaProjection\$Callback" -> ExtendedCallback(to)
        "android.media.session.MediaSession\$Callback" -> ExtendedCallback_(to)
        "android.net.ConnectivityManager\$NetworkCallback" -> ExtendedNetworkCallback(to)
        "android.print.PrintDocumentAdapter" -> ExtendedPrintDocumentAdapter(to)
        "android.speech.tts.UtteranceProgressListener" -> ExtendedUtteranceProgressListener(to)
        "android.view.GestureDetector\$SimpleOnGestureListener" -> ExtendedSimpleOnGestureListener(to)
        "android.view.ViewOutlineProvider" -> ExtendedViewOutlineProvider(to)
        "android.webkit.ServiceWorkerClient" -> ExtendedServiceWorkerClient(to)
        "android.webkit.WebChromeClient" -> ExtendedWebChromeClient(to)
        "android.webkit.WebMessagePort\$WebMessageCallback" -> ExtendedWebMessageCallback(to)
        "android.webkit.WebViewClient" -> ExtendedWebViewClient(to)
        "android.webkit.WebViewRenderProcessClient" -> ExtendedWebViewRenderProcessClient(to)
        else -> null
    }
}

private class ExtendedAnimatorListenerAdapter : android.animation.AnimatorListenerAdapter {
    private val to: Listening?
    constructor(to: Listening) : super() { this.to = to }
    override fun onAnimationCancel(v0: android.animation.Animator) {
        to.called("onAnimationCancel(android.animation.Animator)", arrayOf(v0), Void.TYPE) { super.onAnimationCancel(v0) }
    }
    override fun onAnimationEnd(v0: android.animation.Animator) {
        to.called("onAnimationEnd(android.animation.Animator)", arrayOf(v0), Void.TYPE) { super.onAnimationEnd(v0) }
    }
    override fun onAnimationPause(v0: android.animation.Animator) {
        to.called("onAnimationPause(android.animation.Animator)", arrayOf(v0), Void.TYPE) { super.onAnimationPause(v0) }
    }
    override fun onAnimationRepeat(v0: android.animation.Animator) {
        to.called("onAnimationRepeat(android.animation.Animator)", arrayOf(v0), Void.TYPE) { super.onAnimationRepeat(v0) }
    }
    override fun onAnimationResume(v0: android.animation.Animator) {
        to.called("onAnimationResume(android.animation.Animator)", arrayOf(v0), Void.TYPE) { super.onAnimationResume(v0) }
    }
    override fun onAnimationStart(v0: android.animation.Animator) {
        to.called("onAnimationStart(android.animation.Animator)", arrayOf(v0), Void.TYPE) { super.onAnimationStart(v0) }
    }
    override fun onAnimationEnd(v0: android.animation.Animator, v1: Boolean) {
        to.called("onAnimationEnd(android.animation.Animator,boolean)", arrayOf(v0, v1), Void.TYPE) { super.onAnimationEnd(v0, v1) }
    }
    override fun onAnimationStart(v0: android.animation.Animator, v1: Boolean) {
        to.called("onAnimationStart(android.animation.Animator,boolean)", arrayOf(v0, v1), Void.TYPE) { super.onAnimationStart(v0, v1) }
    }
}

private class ExtendedBluetoothGattCallback : android.bluetooth.BluetoothGattCallback {
    private val to: Listening?
    constructor(to: Listening) : super() { this.to = to }
    override fun onCharacteristicChanged(v0: android.bluetooth.BluetoothGatt?, v1: android.bluetooth.BluetoothGattCharacteristic?) {
        to.called("onCharacteristicChanged(android.bluetooth.BluetoothGatt,android.bluetooth.BluetoothGattCharacteristic)", arrayOf(v0, v1), Void.TYPE) { super.onCharacteristicChanged(v0, v1) }
    }
    override fun onCharacteristicChanged(v0: android.bluetooth.BluetoothGatt, v1: android.bluetooth.BluetoothGattCharacteristic, v2: ByteArray) {
        to.called("onCharacteristicChanged(android.bluetooth.BluetoothGatt,android.bluetooth.BluetoothGattCharacteristic,byte[])", arrayOf(v0, v1, v2), Void.TYPE) { super.onCharacteristicChanged(v0, v1, v2) }
    }
    override fun onCharacteristicRead(v0: android.bluetooth.BluetoothGatt, v1: android.bluetooth.BluetoothGattCharacteristic, v2: ByteArray, v3: Int) {
        to.called("onCharacteristicRead(android.bluetooth.BluetoothGatt,android.bluetooth.BluetoothGattCharacteristic,byte[],int)", arrayOf(v0, v1, v2, v3), Void.TYPE) { super.onCharacteristicRead(v0, v1, v2, v3) }
    }
    override fun onCharacteristicRead(v0: android.bluetooth.BluetoothGatt?, v1: android.bluetooth.BluetoothGattCharacteristic?, v2: Int) {
        to.called("onCharacteristicRead(android.bluetooth.BluetoothGatt,android.bluetooth.BluetoothGattCharacteristic,int)", arrayOf(v0, v1, v2), Void.TYPE) { super.onCharacteristicRead(v0, v1, v2) }
    }
    override fun onCharacteristicWrite(v0: android.bluetooth.BluetoothGatt?, v1: android.bluetooth.BluetoothGattCharacteristic?, v2: Int) {
        to.called("onCharacteristicWrite(android.bluetooth.BluetoothGatt,android.bluetooth.BluetoothGattCharacteristic,int)", arrayOf(v0, v1, v2), Void.TYPE) { super.onCharacteristicWrite(v0, v1, v2) }
    }
    override fun onConnectionStateChange(v0: android.bluetooth.BluetoothGatt?, v1: Int, v2: Int) {
        to.called("onConnectionStateChange(android.bluetooth.BluetoothGatt,int,int)", arrayOf(v0, v1, v2), Void.TYPE) { super.onConnectionStateChange(v0, v1, v2) }
    }
    override fun onDescriptorRead(v0: android.bluetooth.BluetoothGatt?, v1: android.bluetooth.BluetoothGattDescriptor?, v2: Int) {
        to.called("onDescriptorRead(android.bluetooth.BluetoothGatt,android.bluetooth.BluetoothGattDescriptor,int)", arrayOf(v0, v1, v2), Void.TYPE) { super.onDescriptorRead(v0, v1, v2) }
    }
    override fun onDescriptorRead(v0: android.bluetooth.BluetoothGatt, v1: android.bluetooth.BluetoothGattDescriptor, v2: Int, v3: ByteArray) {
        to.called("onDescriptorRead(android.bluetooth.BluetoothGatt,android.bluetooth.BluetoothGattDescriptor,int,byte[])", arrayOf(v0, v1, v2, v3), Void.TYPE) { super.onDescriptorRead(v0, v1, v2, v3) }
    }
    override fun onDescriptorWrite(v0: android.bluetooth.BluetoothGatt?, v1: android.bluetooth.BluetoothGattDescriptor?, v2: Int) {
        to.called("onDescriptorWrite(android.bluetooth.BluetoothGatt,android.bluetooth.BluetoothGattDescriptor,int)", arrayOf(v0, v1, v2), Void.TYPE) { super.onDescriptorWrite(v0, v1, v2) }
    }
    override fun onMtuChanged(v0: android.bluetooth.BluetoothGatt?, v1: Int, v2: Int) {
        to.called("onMtuChanged(android.bluetooth.BluetoothGatt,int,int)", arrayOf(v0, v1, v2), Void.TYPE) { super.onMtuChanged(v0, v1, v2) }
    }
    override fun onPhyRead(v0: android.bluetooth.BluetoothGatt?, v1: Int, v2: Int, v3: Int) {
        to.called("onPhyRead(android.bluetooth.BluetoothGatt,int,int,int)", arrayOf(v0, v1, v2, v3), Void.TYPE) { super.onPhyRead(v0, v1, v2, v3) }
    }
    override fun onPhyUpdate(v0: android.bluetooth.BluetoothGatt?, v1: Int, v2: Int, v3: Int) {
        to.called("onPhyUpdate(android.bluetooth.BluetoothGatt,int,int,int)", arrayOf(v0, v1, v2, v3), Void.TYPE) { super.onPhyUpdate(v0, v1, v2, v3) }
    }
    override fun onReadRemoteRssi(v0: android.bluetooth.BluetoothGatt?, v1: Int, v2: Int) {
        to.called("onReadRemoteRssi(android.bluetooth.BluetoothGatt,int,int)", arrayOf(v0, v1, v2), Void.TYPE) { super.onReadRemoteRssi(v0, v1, v2) }
    }
    override fun onReliableWriteCompleted(v0: android.bluetooth.BluetoothGatt?, v1: Int) {
        to.called("onReliableWriteCompleted(android.bluetooth.BluetoothGatt,int)", arrayOf(v0, v1), Void.TYPE) { super.onReliableWriteCompleted(v0, v1) }
    }
    override fun onServiceChanged(v0: android.bluetooth.BluetoothGatt) {
        to.called("onServiceChanged(android.bluetooth.BluetoothGatt)", arrayOf(v0), Void.TYPE) { super.onServiceChanged(v0) }
    }
    override fun onServicesDiscovered(v0: android.bluetooth.BluetoothGatt?, v1: Int) {
        to.called("onServicesDiscovered(android.bluetooth.BluetoothGatt,int)", arrayOf(v0, v1), Void.TYPE) { super.onServicesDiscovered(v0, v1) }
    }
}

private class ExtendedScanCallback : android.bluetooth.le.ScanCallback {
    private val to: Listening?
    constructor(to: Listening) : super() { this.to = to }
    override fun onBatchScanResults(v0: MutableList<android.bluetooth.le.ScanResult>?) {
        to.called("onBatchScanResults(java.util.List)", arrayOf(v0), Void.TYPE) { super.onBatchScanResults(v0) }
    }
    override fun onScanFailed(v0: Int) {
        to.called("onScanFailed(int)", arrayOf(v0), Void.TYPE) { super.onScanFailed(v0) }
    }
    override fun onScanResult(v0: Int, v1: android.bluetooth.le.ScanResult?) {
        to.called("onScanResult(int,android.bluetooth.le.ScanResult)", arrayOf(v0, v1), Void.TYPE) { super.onScanResult(v0, v1) }
    }
}

private class ExtendedBroadcastReceiver : android.content.BroadcastReceiver {
    private val to: Listening?
    constructor(to: Listening) : super() { this.to = to }
    override fun getSentFromPackage(): String? =
        to.called("getSentFromPackage()", emptyArray(), String::class.java) { super.getSentFromPackage() } as String?
    override fun getSentFromUid(): Int =
        to.called("getSentFromUid()", emptyArray(), Int::class.java) { super.getSentFromUid() } as Int
    override fun onReceive(v0: android.content.Context?, v1: android.content.Intent?) {
        to.called("onReceive(android.content.Context,android.content.Intent)", arrayOf(v0, v1), Void.TYPE) {  }
    }
    override fun peekService(v0: android.content.Context?, v1: android.content.Intent?): android.os.IBinder? =
        to.called("peekService(android.content.Context,android.content.Intent)", arrayOf(v0, v1), android.os.IBinder::class.java) { super.peekService(v0, v1) } as android.os.IBinder?
}

private class ExtendedContentObserver : android.database.ContentObserver {
    private val to: Listening?
    constructor(to: Listening) : super(android.os.Handler(android.os.Looper.getMainLooper())) { this.to = to }
    override fun deliverSelfNotifications(): Boolean =
        to.called("deliverSelfNotifications()", emptyArray(), Boolean::class.java) { super.deliverSelfNotifications() } as Boolean
    override fun onChange(v0: Boolean) {
        to.called("onChange(boolean)", arrayOf(v0), Void.TYPE) { super.onChange(v0) }
    }
    override fun onChange(v0: Boolean, v1: android.net.Uri?) {
        to.called("onChange(boolean,android.net.Uri)", arrayOf(v0, v1), Void.TYPE) { super.onChange(v0, v1) }
    }
    override fun onChange(v0: Boolean, v1: android.net.Uri?, v2: Int) {
        to.called("onChange(boolean,android.net.Uri,int)", arrayOf(v0, v1, v2), Void.TYPE) { super.onChange(v0, v1, v2) }
    }
    override fun onChange(v0: Boolean, v1: MutableCollection<android.net.Uri>, v2: Int) {
        to.called("onChange(boolean,java.util.Collection,int)", arrayOf(v0, v1, v2), Void.TYPE) { super.onChange(v0, v1, v2) }
    }
}

private class ExtendedAuthenticationCallback : android.hardware.biometrics.BiometricPrompt.AuthenticationCallback {
    private val to: Listening?
    constructor(to: Listening) : super() { this.to = to }
    override fun onAuthenticationError(v0: Int, v1: CharSequence?) {
        to.called("onAuthenticationError(int,java.lang.CharSequence)", arrayOf(v0, v1), Void.TYPE) { super.onAuthenticationError(v0, v1) }
    }
    override fun onAuthenticationFailed() {
        to.called("onAuthenticationFailed()", emptyArray(), Void.TYPE) { super.onAuthenticationFailed() }
    }
    override fun onAuthenticationHelp(v0: Int, v1: CharSequence?) {
        to.called("onAuthenticationHelp(int,java.lang.CharSequence)", arrayOf(v0, v1), Void.TYPE) { super.onAuthenticationHelp(v0, v1) }
    }
    override fun onAuthenticationSucceeded(v0: android.hardware.biometrics.BiometricPrompt.AuthenticationResult?) {
        to.called("onAuthenticationSucceeded(android.hardware.biometrics.BiometricPrompt\$AuthenticationResult)", arrayOf(v0), Void.TYPE) { super.onAuthenticationSucceeded(v0) }
    }
}

private class ExtendedStateCallback : android.hardware.camera2.CameraDevice.StateCallback {
    private val to: Listening?
    constructor(to: Listening) : super() { this.to = to }
    override fun onClosed(v0: android.hardware.camera2.CameraDevice) {
        to.called("onClosed(android.hardware.camera2.CameraDevice)", arrayOf(v0), Void.TYPE) { super.onClosed(v0) }
    }
    override fun onDisconnected(v0: android.hardware.camera2.CameraDevice) {
        to.called("onDisconnected(android.hardware.camera2.CameraDevice)", arrayOf(v0), Void.TYPE) {  }
    }
    override fun onError(v0: android.hardware.camera2.CameraDevice, v1: Int) {
        to.called("onError(android.hardware.camera2.CameraDevice,int)", arrayOf(v0, v1), Void.TYPE) {  }
    }
    override fun onOpened(v0: android.hardware.camera2.CameraDevice) {
        to.called("onOpened(android.hardware.camera2.CameraDevice)", arrayOf(v0), Void.TYPE) {  }
    }
}

private class ExtendedAudioDeviceCallback : android.media.AudioDeviceCallback {
    private val to: Listening?
    constructor(to: Listening) : super() { this.to = to }
    override fun onAudioDevicesAdded(v0: Array<android.media.AudioDeviceInfo>?) {
        to.called("onAudioDevicesAdded(android.media.AudioDeviceInfo[])", arrayOf(v0), Void.TYPE) { super.onAudioDevicesAdded(v0) }
    }
    override fun onAudioDevicesRemoved(v0: Array<android.media.AudioDeviceInfo>?) {
        to.called("onAudioDevicesRemoved(android.media.AudioDeviceInfo[])", arrayOf(v0), Void.TYPE) { super.onAudioDevicesRemoved(v0) }
    }
}

private class ExtendedCallback : android.media.projection.MediaProjection.Callback {
    private val to: Listening?
    constructor(to: Listening) : super() { this.to = to }
    override fun onCapturedContentResize(v0: Int, v1: Int) {
        to.called("onCapturedContentResize(int,int)", arrayOf(v0, v1), Void.TYPE) { super.onCapturedContentResize(v0, v1) }
    }
    override fun onCapturedContentVisibilityChanged(v0: Boolean) {
        to.called("onCapturedContentVisibilityChanged(boolean)", arrayOf(v0), Void.TYPE) { super.onCapturedContentVisibilityChanged(v0) }
    }
    override fun onStop() {
        to.called("onStop()", emptyArray(), Void.TYPE) { super.onStop() }
    }
}

private class ExtendedCallback_ : android.media.session.MediaSession.Callback {
    private val to: Listening?
    constructor(to: Listening) : super() { this.to = to }
    override fun onCommand(v0: String, v1: android.os.Bundle?, v2: android.os.ResultReceiver?) {
        to.called("onCommand(java.lang.String,android.os.Bundle,android.os.ResultReceiver)", arrayOf(v0, v1, v2), Void.TYPE) { super.onCommand(v0, v1, v2) }
    }
    override fun onCustomAction(v0: String, v1: android.os.Bundle?) {
        to.called("onCustomAction(java.lang.String,android.os.Bundle)", arrayOf(v0, v1), Void.TYPE) { super.onCustomAction(v0, v1) }
    }
    override fun onFastForward() {
        to.called("onFastForward()", emptyArray(), Void.TYPE) { super.onFastForward() }
    }
    override fun onMediaButtonEvent(v0: android.content.Intent): Boolean =
        to.called("onMediaButtonEvent(android.content.Intent)", arrayOf(v0), Boolean::class.java) { super.onMediaButtonEvent(v0) } as Boolean
    override fun onPause() {
        to.called("onPause()", emptyArray(), Void.TYPE) { super.onPause() }
    }
    override fun onPlay() {
        to.called("onPlay()", emptyArray(), Void.TYPE) { super.onPlay() }
    }
    override fun onPlayFromMediaId(v0: String?, v1: android.os.Bundle?) {
        to.called("onPlayFromMediaId(java.lang.String,android.os.Bundle)", arrayOf(v0, v1), Void.TYPE) { super.onPlayFromMediaId(v0, v1) }
    }
    override fun onPlayFromSearch(v0: String?, v1: android.os.Bundle?) {
        to.called("onPlayFromSearch(java.lang.String,android.os.Bundle)", arrayOf(v0, v1), Void.TYPE) { super.onPlayFromSearch(v0, v1) }
    }
    override fun onPlayFromUri(v0: android.net.Uri?, v1: android.os.Bundle?) {
        to.called("onPlayFromUri(android.net.Uri,android.os.Bundle)", arrayOf(v0, v1), Void.TYPE) { super.onPlayFromUri(v0, v1) }
    }
    override fun onPrepare() {
        to.called("onPrepare()", emptyArray(), Void.TYPE) { super.onPrepare() }
    }
    override fun onPrepareFromMediaId(v0: String?, v1: android.os.Bundle?) {
        to.called("onPrepareFromMediaId(java.lang.String,android.os.Bundle)", arrayOf(v0, v1), Void.TYPE) { super.onPrepareFromMediaId(v0, v1) }
    }
    override fun onPrepareFromSearch(v0: String?, v1: android.os.Bundle?) {
        to.called("onPrepareFromSearch(java.lang.String,android.os.Bundle)", arrayOf(v0, v1), Void.TYPE) { super.onPrepareFromSearch(v0, v1) }
    }
    override fun onPrepareFromUri(v0: android.net.Uri?, v1: android.os.Bundle?) {
        to.called("onPrepareFromUri(android.net.Uri,android.os.Bundle)", arrayOf(v0, v1), Void.TYPE) { super.onPrepareFromUri(v0, v1) }
    }
    override fun onRewind() {
        to.called("onRewind()", emptyArray(), Void.TYPE) { super.onRewind() }
    }
    override fun onSeekTo(v0: Long) {
        to.called("onSeekTo(long)", arrayOf(v0), Void.TYPE) { super.onSeekTo(v0) }
    }
    override fun onSetPlaybackSpeed(v0: Float) {
        to.called("onSetPlaybackSpeed(float)", arrayOf(v0), Void.TYPE) { super.onSetPlaybackSpeed(v0) }
    }
    override fun onSetRating(v0: android.media.Rating) {
        to.called("onSetRating(android.media.Rating)", arrayOf(v0), Void.TYPE) { super.onSetRating(v0) }
    }
    override fun onSkipToNext() {
        to.called("onSkipToNext()", emptyArray(), Void.TYPE) { super.onSkipToNext() }
    }
    override fun onSkipToPrevious() {
        to.called("onSkipToPrevious()", emptyArray(), Void.TYPE) { super.onSkipToPrevious() }
    }
    override fun onSkipToQueueItem(v0: Long) {
        to.called("onSkipToQueueItem(long)", arrayOf(v0), Void.TYPE) { super.onSkipToQueueItem(v0) }
    }
    override fun onStop() {
        to.called("onStop()", emptyArray(), Void.TYPE) { super.onStop() }
    }
}

private class ExtendedNetworkCallback : android.net.ConnectivityManager.NetworkCallback {
    private val to: Listening?
    constructor(to: Listening) : super() { this.to = to }
    override fun onAvailable(v0: android.net.Network) {
        to.called("onAvailable(android.net.Network)", arrayOf(v0), Void.TYPE) { super.onAvailable(v0) }
    }
    override fun onBlockedStatusChanged(v0: android.net.Network, v1: Boolean) {
        to.called("onBlockedStatusChanged(android.net.Network,boolean)", arrayOf(v0, v1), Void.TYPE) { super.onBlockedStatusChanged(v0, v1) }
    }
    override fun onCapabilitiesChanged(v0: android.net.Network, v1: android.net.NetworkCapabilities) {
        to.called("onCapabilitiesChanged(android.net.Network,android.net.NetworkCapabilities)", arrayOf(v0, v1), Void.TYPE) { super.onCapabilitiesChanged(v0, v1) }
    }
    override fun onLinkPropertiesChanged(v0: android.net.Network, v1: android.net.LinkProperties) {
        to.called("onLinkPropertiesChanged(android.net.Network,android.net.LinkProperties)", arrayOf(v0, v1), Void.TYPE) { super.onLinkPropertiesChanged(v0, v1) }
    }
    override fun onLosing(v0: android.net.Network, v1: Int) {
        to.called("onLosing(android.net.Network,int)", arrayOf(v0, v1), Void.TYPE) { super.onLosing(v0, v1) }
    }
    override fun onLost(v0: android.net.Network) {
        to.called("onLost(android.net.Network)", arrayOf(v0), Void.TYPE) { super.onLost(v0) }
    }
    override fun onReserved(v0: android.net.NetworkCapabilities) {
        to.called("onReserved(android.net.NetworkCapabilities)", arrayOf(v0), Void.TYPE) { super.onReserved(v0) }
    }
    override fun onUnavailable() {
        to.called("onUnavailable()", emptyArray(), Void.TYPE) { super.onUnavailable() }
    }
}

private class ExtendedPrintDocumentAdapter : android.print.PrintDocumentAdapter {
    private val to: Listening?
    constructor(to: Listening) : super() { this.to = to }
    override fun onFinish() {
        to.called("onFinish()", emptyArray(), Void.TYPE) { super.onFinish() }
    }
    override fun onLayout(v0: android.print.PrintAttributes?, v1: android.print.PrintAttributes?, v2: android.os.CancellationSignal?, v3: android.print.PrintDocumentAdapter.LayoutResultCallback?, v4: android.os.Bundle?) {
        to.called("onLayout(android.print.PrintAttributes,android.print.PrintAttributes,android.os.CancellationSignal,android.print.PrintDocumentAdapter\$LayoutResultCallback,android.os.Bundle)", arrayOf(v0, v1, v2, v3, v4), Void.TYPE) {  }
    }
    override fun onStart() {
        to.called("onStart()", emptyArray(), Void.TYPE) { super.onStart() }
    }
    override fun onWrite(v0: Array<android.print.PageRange>?, v1: android.os.ParcelFileDescriptor?, v2: android.os.CancellationSignal?, v3: android.print.PrintDocumentAdapter.WriteResultCallback?) {
        to.called("onWrite(android.print.PageRange[],android.os.ParcelFileDescriptor,android.os.CancellationSignal,android.print.PrintDocumentAdapter\$WriteResultCallback)", arrayOf(v0, v1, v2, v3), Void.TYPE) {  }
    }
}

private class ExtendedUtteranceProgressListener : android.speech.tts.UtteranceProgressListener {
    private val to: Listening?
    constructor(to: Listening) : super() { this.to = to }
    override fun onAudioAvailable(v0: String?, v1: ByteArray?) {
        to.called("onAudioAvailable(java.lang.String,byte[])", arrayOf(v0, v1), Void.TYPE) { super.onAudioAvailable(v0, v1) }
    }
    override fun onBeginSynthesis(v0: String?, v1: Int, v2: Int, v3: Int) {
        to.called("onBeginSynthesis(java.lang.String,int,int,int)", arrayOf(v0, v1, v2, v3), Void.TYPE) { super.onBeginSynthesis(v0, v1, v2, v3) }
    }
    override fun onDone(v0: String?) {
        to.called("onDone(java.lang.String)", arrayOf(v0), Void.TYPE) {  }
    }
    override fun onError(v0: String?) {
        to.called("onError(java.lang.String)", arrayOf(v0), Void.TYPE) {  }
    }
    override fun onError(v0: String?, v1: Int) {
        to.called("onError(java.lang.String,int)", arrayOf(v0, v1), Void.TYPE) { super.onError(v0, v1) }
    }
    override fun onRangeStart(v0: String?, v1: Int, v2: Int, v3: Int) {
        to.called("onRangeStart(java.lang.String,int,int,int)", arrayOf(v0, v1, v2, v3), Void.TYPE) { super.onRangeStart(v0, v1, v2, v3) }
    }
    override fun onStart(v0: String?) {
        to.called("onStart(java.lang.String)", arrayOf(v0), Void.TYPE) {  }
    }
    override fun onStop(v0: String?, v1: Boolean) {
        to.called("onStop(java.lang.String,boolean)", arrayOf(v0, v1), Void.TYPE) { super.onStop(v0, v1) }
    }
}

private class ExtendedSimpleOnGestureListener : android.view.GestureDetector.SimpleOnGestureListener {
    private val to: Listening?
    constructor(to: Listening) : super() { this.to = to }
    override fun onContextClick(v0: android.view.MotionEvent): Boolean =
        to.called("onContextClick(android.view.MotionEvent)", arrayOf(v0), Boolean::class.java) { super.onContextClick(v0) } as Boolean
    override fun onDoubleTap(v0: android.view.MotionEvent): Boolean =
        to.called("onDoubleTap(android.view.MotionEvent)", arrayOf(v0), Boolean::class.java) { super.onDoubleTap(v0) } as Boolean
    override fun onDoubleTapEvent(v0: android.view.MotionEvent): Boolean =
        to.called("onDoubleTapEvent(android.view.MotionEvent)", arrayOf(v0), Boolean::class.java) { super.onDoubleTapEvent(v0) } as Boolean
    override fun onDown(v0: android.view.MotionEvent): Boolean =
        to.called("onDown(android.view.MotionEvent)", arrayOf(v0), Boolean::class.java) { super.onDown(v0) } as Boolean
    override fun onFling(v0: android.view.MotionEvent?, v1: android.view.MotionEvent, v2: Float, v3: Float): Boolean =
        to.called("onFling(android.view.MotionEvent,android.view.MotionEvent,float,float)", arrayOf(v0, v1, v2, v3), Boolean::class.java) { super.onFling(v0, v1, v2, v3) } as Boolean
    override fun onLongPress(v0: android.view.MotionEvent) {
        to.called("onLongPress(android.view.MotionEvent)", arrayOf(v0), Void.TYPE) { super.onLongPress(v0) }
    }
    override fun onScroll(v0: android.view.MotionEvent?, v1: android.view.MotionEvent, v2: Float, v3: Float): Boolean =
        to.called("onScroll(android.view.MotionEvent,android.view.MotionEvent,float,float)", arrayOf(v0, v1, v2, v3), Boolean::class.java) { super.onScroll(v0, v1, v2, v3) } as Boolean
    override fun onShowPress(v0: android.view.MotionEvent) {
        to.called("onShowPress(android.view.MotionEvent)", arrayOf(v0), Void.TYPE) { super.onShowPress(v0) }
    }
    override fun onSingleTapConfirmed(v0: android.view.MotionEvent): Boolean =
        to.called("onSingleTapConfirmed(android.view.MotionEvent)", arrayOf(v0), Boolean::class.java) { super.onSingleTapConfirmed(v0) } as Boolean
    override fun onSingleTapUp(v0: android.view.MotionEvent): Boolean =
        to.called("onSingleTapUp(android.view.MotionEvent)", arrayOf(v0), Boolean::class.java) { super.onSingleTapUp(v0) } as Boolean
}

private class ExtendedViewOutlineProvider : android.view.ViewOutlineProvider {
    private val to: Listening?
    constructor(to: Listening) : super() { this.to = to }
    override fun getOutline(v0: android.view.View?, v1: android.graphics.Outline?) {
        to.called("getOutline(android.view.View,android.graphics.Outline)", arrayOf(v0, v1), Void.TYPE) {  }
    }
}

private class ExtendedServiceWorkerClient : android.webkit.ServiceWorkerClient {
    private val to: Listening?
    constructor(to: Listening) : super() { this.to = to }
    override fun shouldInterceptRequest(v0: android.webkit.WebResourceRequest?): android.webkit.WebResourceResponse? =
        to.called("shouldInterceptRequest(android.webkit.WebResourceRequest)", arrayOf(v0), android.webkit.WebResourceResponse::class.java) { super.shouldInterceptRequest(v0) } as android.webkit.WebResourceResponse?
}

private class ExtendedWebChromeClient : android.webkit.WebChromeClient {
    private val to: Listening?
    constructor(to: Listening) : super() { this.to = to }
    override fun getDefaultVideoPoster(): android.graphics.Bitmap? =
        to.called("getDefaultVideoPoster()", emptyArray(), android.graphics.Bitmap::class.java) { super.getDefaultVideoPoster() } as android.graphics.Bitmap?
    override fun getVideoLoadingProgressView(): android.view.View? =
        to.called("getVideoLoadingProgressView()", emptyArray(), android.view.View::class.java) { super.getVideoLoadingProgressView() } as android.view.View?
    override fun getVisitedHistory(v0: android.webkit.ValueCallback<Array<String>>?) {
        to.called("getVisitedHistory(android.webkit.ValueCallback)", arrayOf(v0), Void.TYPE) { super.getVisitedHistory(v0) }
    }
    override fun onCloseWindow(v0: android.webkit.WebView?) {
        to.called("onCloseWindow(android.webkit.WebView)", arrayOf(v0), Void.TYPE) { super.onCloseWindow(v0) }
    }
    override fun onConsoleMessage(v0: android.webkit.ConsoleMessage?): Boolean =
        to.called("onConsoleMessage(android.webkit.ConsoleMessage)", arrayOf(v0), Boolean::class.java) { super.onConsoleMessage(v0) } as Boolean
    override fun onConsoleMessage(v0: String?, v1: Int, v2: String?) {
        to.called("onConsoleMessage(java.lang.String,int,java.lang.String)", arrayOf(v0, v1, v2), Void.TYPE) { super.onConsoleMessage(v0, v1, v2) }
    }
    override fun onCreateWindow(v0: android.webkit.WebView?, v1: Boolean, v2: Boolean, v3: android.os.Message?): Boolean =
        to.called("onCreateWindow(android.webkit.WebView,boolean,boolean,android.os.Message)", arrayOf(v0, v1, v2, v3), Boolean::class.java) { super.onCreateWindow(v0, v1, v2, v3) } as Boolean
    override fun onExceededDatabaseQuota(v0: String?, v1: String?, v2: Long, v3: Long, v4: Long, v5: android.webkit.WebStorage.QuotaUpdater?) {
        to.called("onExceededDatabaseQuota(java.lang.String,java.lang.String,long,long,long,android.webkit.WebStorage\$QuotaUpdater)", arrayOf(v0, v1, v2, v3, v4, v5), Void.TYPE) { super.onExceededDatabaseQuota(v0, v1, v2, v3, v4, v5) }
    }
    override fun onGeolocationPermissionsHidePrompt() {
        to.called("onGeolocationPermissionsHidePrompt()", emptyArray(), Void.TYPE) { super.onGeolocationPermissionsHidePrompt() }
    }
    override fun onGeolocationPermissionsShowPrompt(v0: String?, v1: android.webkit.GeolocationPermissions.Callback?) {
        to.called("onGeolocationPermissionsShowPrompt(java.lang.String,android.webkit.GeolocationPermissions\$Callback)", arrayOf(v0, v1), Void.TYPE) { super.onGeolocationPermissionsShowPrompt(v0, v1) }
    }
    override fun onHideCustomView() {
        to.called("onHideCustomView()", emptyArray(), Void.TYPE) { super.onHideCustomView() }
    }
    override fun onJsAlert(v0: android.webkit.WebView?, v1: String?, v2: String?, v3: android.webkit.JsResult?): Boolean =
        to.called("onJsAlert(android.webkit.WebView,java.lang.String,java.lang.String,android.webkit.JsResult)", arrayOf(v0, v1, v2, v3), Boolean::class.java) { super.onJsAlert(v0, v1, v2, v3) } as Boolean
    override fun onJsBeforeUnload(v0: android.webkit.WebView?, v1: String?, v2: String?, v3: android.webkit.JsResult?): Boolean =
        to.called("onJsBeforeUnload(android.webkit.WebView,java.lang.String,java.lang.String,android.webkit.JsResult)", arrayOf(v0, v1, v2, v3), Boolean::class.java) { super.onJsBeforeUnload(v0, v1, v2, v3) } as Boolean
    override fun onJsConfirm(v0: android.webkit.WebView?, v1: String?, v2: String?, v3: android.webkit.JsResult?): Boolean =
        to.called("onJsConfirm(android.webkit.WebView,java.lang.String,java.lang.String,android.webkit.JsResult)", arrayOf(v0, v1, v2, v3), Boolean::class.java) { super.onJsConfirm(v0, v1, v2, v3) } as Boolean
    override fun onJsPrompt(v0: android.webkit.WebView?, v1: String?, v2: String?, v3: String?, v4: android.webkit.JsPromptResult?): Boolean =
        to.called("onJsPrompt(android.webkit.WebView,java.lang.String,java.lang.String,java.lang.String,android.webkit.JsPromptResult)", arrayOf(v0, v1, v2, v3, v4), Boolean::class.java) { super.onJsPrompt(v0, v1, v2, v3, v4) } as Boolean
    override fun onJsTimeout(): Boolean =
        to.called("onJsTimeout()", emptyArray(), Boolean::class.java) { super.onJsTimeout() } as Boolean
    override fun onPermissionRequest(v0: android.webkit.PermissionRequest?) {
        to.called("onPermissionRequest(android.webkit.PermissionRequest)", arrayOf(v0), Void.TYPE) { super.onPermissionRequest(v0) }
    }
    override fun onPermissionRequestCanceled(v0: android.webkit.PermissionRequest?) {
        to.called("onPermissionRequestCanceled(android.webkit.PermissionRequest)", arrayOf(v0), Void.TYPE) { super.onPermissionRequestCanceled(v0) }
    }
    override fun onProgressChanged(v0: android.webkit.WebView?, v1: Int) {
        to.called("onProgressChanged(android.webkit.WebView,int)", arrayOf(v0, v1), Void.TYPE) { super.onProgressChanged(v0, v1) }
    }
    override fun onReceivedIcon(v0: android.webkit.WebView?, v1: android.graphics.Bitmap?) {
        to.called("onReceivedIcon(android.webkit.WebView,android.graphics.Bitmap)", arrayOf(v0, v1), Void.TYPE) { super.onReceivedIcon(v0, v1) }
    }
    override fun onReceivedTitle(v0: android.webkit.WebView?, v1: String?) {
        to.called("onReceivedTitle(android.webkit.WebView,java.lang.String)", arrayOf(v0, v1), Void.TYPE) { super.onReceivedTitle(v0, v1) }
    }
    override fun onReceivedTouchIconUrl(v0: android.webkit.WebView?, v1: String?, v2: Boolean) {
        to.called("onReceivedTouchIconUrl(android.webkit.WebView,java.lang.String,boolean)", arrayOf(v0, v1, v2), Void.TYPE) { super.onReceivedTouchIconUrl(v0, v1, v2) }
    }
    override fun onRequestFocus(v0: android.webkit.WebView?) {
        to.called("onRequestFocus(android.webkit.WebView)", arrayOf(v0), Void.TYPE) { super.onRequestFocus(v0) }
    }
    override fun onShowCustomView(v0: android.view.View?, v1: android.webkit.WebChromeClient.CustomViewCallback?) {
        to.called("onShowCustomView(android.view.View,android.webkit.WebChromeClient\$CustomViewCallback)", arrayOf(v0, v1), Void.TYPE) { super.onShowCustomView(v0, v1) }
    }
    override fun onShowCustomView(v0: android.view.View?, v1: Int, v2: android.webkit.WebChromeClient.CustomViewCallback?) {
        to.called("onShowCustomView(android.view.View,int,android.webkit.WebChromeClient\$CustomViewCallback)", arrayOf(v0, v1, v2), Void.TYPE) { super.onShowCustomView(v0, v1, v2) }
    }
    override fun onShowFileChooser(v0: android.webkit.WebView?, v1: android.webkit.ValueCallback<Array<android.net.Uri>>?, v2: android.webkit.WebChromeClient.FileChooserParams?): Boolean =
        to.called("onShowFileChooser(android.webkit.WebView,android.webkit.ValueCallback,android.webkit.WebChromeClient\$FileChooserParams)", arrayOf(v0, v1, v2), Boolean::class.java) { super.onShowFileChooser(v0, v1, v2) } as Boolean
}

private class ExtendedWebMessageCallback : android.webkit.WebMessagePort.WebMessageCallback {
    private val to: Listening?
    constructor(to: Listening) : super() { this.to = to }
    override fun onMessage(v0: android.webkit.WebMessagePort?, v1: android.webkit.WebMessage?) {
        to.called("onMessage(android.webkit.WebMessagePort,android.webkit.WebMessage)", arrayOf(v0, v1), Void.TYPE) { super.onMessage(v0, v1) }
    }
}

private class ExtendedWebViewClient : android.webkit.WebViewClient {
    private val to: Listening?
    constructor(to: Listening) : super() { this.to = to }
    override fun doUpdateVisitedHistory(v0: android.webkit.WebView?, v1: String?, v2: Boolean) {
        to.called("doUpdateVisitedHistory(android.webkit.WebView,java.lang.String,boolean)", arrayOf(v0, v1, v2), Void.TYPE) { super.doUpdateVisitedHistory(v0, v1, v2) }
    }
    override fun onFormResubmission(v0: android.webkit.WebView?, v1: android.os.Message?, v2: android.os.Message?) {
        to.called("onFormResubmission(android.webkit.WebView,android.os.Message,android.os.Message)", arrayOf(v0, v1, v2), Void.TYPE) { super.onFormResubmission(v0, v1, v2) }
    }
    override fun onLoadResource(v0: android.webkit.WebView?, v1: String?) {
        to.called("onLoadResource(android.webkit.WebView,java.lang.String)", arrayOf(v0, v1), Void.TYPE) { super.onLoadResource(v0, v1) }
    }
    override fun onPageCommitVisible(v0: android.webkit.WebView?, v1: String?) {
        to.called("onPageCommitVisible(android.webkit.WebView,java.lang.String)", arrayOf(v0, v1), Void.TYPE) { super.onPageCommitVisible(v0, v1) }
    }
    override fun onPageFinished(v0: android.webkit.WebView?, v1: String?) {
        to.called("onPageFinished(android.webkit.WebView,java.lang.String)", arrayOf(v0, v1), Void.TYPE) { super.onPageFinished(v0, v1) }
    }
    override fun onPageStarted(v0: android.webkit.WebView?, v1: String?, v2: android.graphics.Bitmap?) {
        to.called("onPageStarted(android.webkit.WebView,java.lang.String,android.graphics.Bitmap)", arrayOf(v0, v1, v2), Void.TYPE) { super.onPageStarted(v0, v1, v2) }
    }
    override fun onReceivedClientCertRequest(v0: android.webkit.WebView?, v1: android.webkit.ClientCertRequest?) {
        to.called("onReceivedClientCertRequest(android.webkit.WebView,android.webkit.ClientCertRequest)", arrayOf(v0, v1), Void.TYPE) { super.onReceivedClientCertRequest(v0, v1) }
    }
    override fun onReceivedError(v0: android.webkit.WebView?, v1: android.webkit.WebResourceRequest?, v2: android.webkit.WebResourceError?) {
        to.called("onReceivedError(android.webkit.WebView,android.webkit.WebResourceRequest,android.webkit.WebResourceError)", arrayOf(v0, v1, v2), Void.TYPE) { super.onReceivedError(v0, v1, v2) }
    }
    override fun onReceivedError(v0: android.webkit.WebView?, v1: Int, v2: String?, v3: String?) {
        to.called("onReceivedError(android.webkit.WebView,int,java.lang.String,java.lang.String)", arrayOf(v0, v1, v2, v3), Void.TYPE) { super.onReceivedError(v0, v1, v2, v3) }
    }
    override fun onReceivedHttpAuthRequest(v0: android.webkit.WebView?, v1: android.webkit.HttpAuthHandler?, v2: String?, v3: String?) {
        to.called("onReceivedHttpAuthRequest(android.webkit.WebView,android.webkit.HttpAuthHandler,java.lang.String,java.lang.String)", arrayOf(v0, v1, v2, v3), Void.TYPE) { super.onReceivedHttpAuthRequest(v0, v1, v2, v3) }
    }
    override fun onReceivedHttpError(v0: android.webkit.WebView?, v1: android.webkit.WebResourceRequest?, v2: android.webkit.WebResourceResponse?) {
        to.called("onReceivedHttpError(android.webkit.WebView,android.webkit.WebResourceRequest,android.webkit.WebResourceResponse)", arrayOf(v0, v1, v2), Void.TYPE) { super.onReceivedHttpError(v0, v1, v2) }
    }
    override fun onReceivedLoginRequest(v0: android.webkit.WebView?, v1: String?, v2: String?, v3: String?) {
        to.called("onReceivedLoginRequest(android.webkit.WebView,java.lang.String,java.lang.String,java.lang.String)", arrayOf(v0, v1, v2, v3), Void.TYPE) { super.onReceivedLoginRequest(v0, v1, v2, v3) }
    }
    override fun onReceivedSslError(v0: android.webkit.WebView?, v1: android.webkit.SslErrorHandler?, v2: android.net.http.SslError?) {
        to.called("onReceivedSslError(android.webkit.WebView,android.webkit.SslErrorHandler,android.net.http.SslError)", arrayOf(v0, v1, v2), Void.TYPE) { super.onReceivedSslError(v0, v1, v2) }
    }
    override fun onRenderProcessGone(v0: android.webkit.WebView?, v1: android.webkit.RenderProcessGoneDetail?): Boolean =
        to.called("onRenderProcessGone(android.webkit.WebView,android.webkit.RenderProcessGoneDetail)", arrayOf(v0, v1), Boolean::class.java) { super.onRenderProcessGone(v0, v1) } as Boolean
    override fun onSafeBrowsingHit(v0: android.webkit.WebView?, v1: android.webkit.WebResourceRequest?, v2: Int, v3: android.webkit.SafeBrowsingResponse?) {
        to.called("onSafeBrowsingHit(android.webkit.WebView,android.webkit.WebResourceRequest,int,android.webkit.SafeBrowsingResponse)", arrayOf(v0, v1, v2, v3), Void.TYPE) { super.onSafeBrowsingHit(v0, v1, v2, v3) }
    }
    override fun onScaleChanged(v0: android.webkit.WebView?, v1: Float, v2: Float) {
        to.called("onScaleChanged(android.webkit.WebView,float,float)", arrayOf(v0, v1, v2), Void.TYPE) { super.onScaleChanged(v0, v1, v2) }
    }
    override fun onTooManyRedirects(v0: android.webkit.WebView?, v1: android.os.Message?, v2: android.os.Message?) {
        to.called("onTooManyRedirects(android.webkit.WebView,android.os.Message,android.os.Message)", arrayOf(v0, v1, v2), Void.TYPE) { super.onTooManyRedirects(v0, v1, v2) }
    }
    override fun onUnhandledKeyEvent(v0: android.webkit.WebView?, v1: android.view.KeyEvent?) {
        to.called("onUnhandledKeyEvent(android.webkit.WebView,android.view.KeyEvent)", arrayOf(v0, v1), Void.TYPE) { super.onUnhandledKeyEvent(v0, v1) }
    }
    override fun shouldInterceptRequest(v0: android.webkit.WebView?, v1: android.webkit.WebResourceRequest?): android.webkit.WebResourceResponse? =
        to.called("shouldInterceptRequest(android.webkit.WebView,android.webkit.WebResourceRequest)", arrayOf(v0, v1), android.webkit.WebResourceResponse::class.java) { super.shouldInterceptRequest(v0, v1) } as android.webkit.WebResourceResponse?
    override fun shouldInterceptRequest(v0: android.webkit.WebView?, v1: String?): android.webkit.WebResourceResponse? =
        to.called("shouldInterceptRequest(android.webkit.WebView,java.lang.String)", arrayOf(v0, v1), android.webkit.WebResourceResponse::class.java) { super.shouldInterceptRequest(v0, v1) } as android.webkit.WebResourceResponse?
    override fun shouldOverrideKeyEvent(v0: android.webkit.WebView?, v1: android.view.KeyEvent?): Boolean =
        to.called("shouldOverrideKeyEvent(android.webkit.WebView,android.view.KeyEvent)", arrayOf(v0, v1), Boolean::class.java) { super.shouldOverrideKeyEvent(v0, v1) } as Boolean
    override fun shouldOverrideUrlLoading(v0: android.webkit.WebView?, v1: android.webkit.WebResourceRequest?): Boolean =
        to.called("shouldOverrideUrlLoading(android.webkit.WebView,android.webkit.WebResourceRequest)", arrayOf(v0, v1), Boolean::class.java) { super.shouldOverrideUrlLoading(v0, v1) } as Boolean
    override fun shouldOverrideUrlLoading(v0: android.webkit.WebView?, v1: String?): Boolean =
        to.called("shouldOverrideUrlLoading(android.webkit.WebView,java.lang.String)", arrayOf(v0, v1), Boolean::class.java) { super.shouldOverrideUrlLoading(v0, v1) } as Boolean
}

private class ExtendedWebViewRenderProcessClient : android.webkit.WebViewRenderProcessClient {
    private val to: Listening?
    constructor(to: Listening) : super() { this.to = to }
    override fun onRenderProcessResponsive(v0: android.webkit.WebView, v1: android.webkit.WebViewRenderProcess?) {
        to.called("onRenderProcessResponsive(android.webkit.WebView,android.webkit.WebViewRenderProcess)", arrayOf(v0, v1), Void.TYPE) {  }
    }
    override fun onRenderProcessUnresponsive(v0: android.webkit.WebView, v1: android.webkit.WebViewRenderProcess?) {
        to.called("onRenderProcessUnresponsive(android.webkit.WebView,android.webkit.WebViewRenderProcess)", arrayOf(v0, v1), Void.TYPE) {  }
    }
}
