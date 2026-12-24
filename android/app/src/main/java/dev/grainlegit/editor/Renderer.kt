package dev.grainlegit.editor

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.Rect
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.os.PerformanceHintManager
import android.os.Process
import android.os.SystemClock
import android.os.Trace
import android.util.Log
import android.view.Surface
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.unit.IntSize
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import java.nio.ByteBuffer
import java.util.concurrent.CountDownLatch
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.atomic.AtomicReference

internal object NativeRenderer {
    init {
        System.loadLibrary("grainlegit_renderer")
    }

    @JvmStatic external fun mount(handle: Long, surface: Surface?): Long
    @JvmStatic external fun resize(handle: Long, width: Int, height: Int)
    @JvmStatic external fun setSource(handle: Long, tile: SourceTile?, width: Int, height: Int, seed: Long)
    @JvmStatic external fun setDetail(handle: Long, tile: SourceTile, x: Int, y: Int)
    @JvmStatic external fun draw(
        handle: Long, edit: FloatArray?, compare: Boolean, x: Float, y: Float, scale: Float, useDetail: Boolean,
        previewToSource: FloatArray?, live: Boolean,
    ): Int
    /** Stops a refining draw at its next stage, or clears that request. Safe from any thread. */
    @JvmStatic external fun interrupt(stop: Boolean)
    /** Lets the GPU clock drop after live draws that no exact draw followed. */
    @JvmStatic external fun relax(handle: Long)
    @JvmStatic external fun padding(edit: FloatArray, width: Int, height: Int): Int
    @JvmStatic external fun filmStocks(): String
    @JvmStatic external fun autoGrainSize(edit: FloatArray, width: Int, height: Int): Float
    @JvmStatic external fun fitPreview(handle: Long, tile: SourceTile, seed: Long, edit: FloatArray): ByteArray
    @JvmStatic external fun prepareExportLens(handle: Long, tile: SourceTile?, edit: FloatArray?)
    @JvmStatic external fun exportTile(
        handle: Long, tile: SourceTile, x: Int, y: Int, left: Int, top: Int,
        width: Int, height: Int, frameWidth: Int, frameHeight: Int, seed: Long, edit: FloatArray, grainResidual: Boolean,
    ): ByteArray
    @JvmStatic external fun readSource(handle: Long, tile: SourceTile, target: ByteBuffer?): IntArray?
    @JvmStatic external fun refine(
        context: ByteBuffer, fill: IntArray, hole: BooleanArray, alpha: FloatArray,
        bounds: IntArray, n: Int, unit: Float, seed: Int,
    ): NativeRefinement
    @JvmStatic external fun sampleBalance(handle: Long, tile: SourceTile): FloatArray
    @JvmStatic external fun encodeJpeg(
        raw: String, output: String, width: Int, height: Int, cancelled: AtomicBoolean,
    )
    @JvmStatic external fun close(handle: Long)
}

internal class NativeRefinement(val detail: IntArray?, val grain: FloatArray?)

internal data class Frame(
    val generation: Long,
    val center: Offset,
    val scale: Float,
    val edit: NativeEdit,
    val compare: Boolean,
    val useDetail: Boolean,
    val previewToSource: FloatArray?,
)

internal class Renderer(context: Context, private val reportError: (String?) -> Unit) : AutoCloseable {
    private data class Source(val generation: Long, val size: IntSize, val seed: Long, val tile: SourceTile)

    private val thread = HandlerThread("Grainlegit renderer", Process.THREAD_PRIORITY_DISPLAY).apply { start() }
    private val worker = Handler(thread.looper)
    // Drawing for a slider comes in short bursts, which the CPU governor would run at a low clock.
    private val performanceHints = context.getSystemService(PerformanceHintManager::class.java)
        ?.createHintSession(intArrayOf(thread.threadId), LIVE_TARGET_NANOS)
    private val main = Handler(Looper.getMainLooper())
    private val generation = AtomicLong()
    private val detailGeneration = AtomicLong()
    private val mounted = AtomicBoolean()
    private val closed = AtomicBoolean()
    private val scheduled = AtomicBoolean()
    private val latest = AtomicReference<Frame>()
    private var handle = 0L
    private var surfaceActive = false
    private var source: Source? = null
    private var uploadedGeneration = 0L
    private var lastFrame: Frame? = null
    private var lastExact = false
    private var lastError: String? = null

    /** The last source whose exact render reached the screen. */
    var settled by mutableLongStateOf(0L)
        private set
    // A changed edit first draws from the grain already on screen, so it follows the finger. Once
    // requests pause, this replaces it with the exact render, which the next request can stop.
    private val refine = Runnable {
        NativeRenderer.interrupt(false)
        // A request made before the line above has already replaced this frame, unless it asked for the same one.
        val frame = latest.get()
        if (frame == lastFrame) guarded { draw(frame, live = false) }
        if (!scheduled.get() && handle != 0L) guarded { NativeRenderer.relax(handle) }
    }

    fun surfaceCreated(surface: Surface) {
        mounted.set(true)
        worker.post {
            if (mounted.get() && !closed.get()) guarded {
                handle = NativeRenderer.mount(handle, surface)
                surfaceActive = true
                uploadSource()
                report(null)
            }
        }
    }

    fun surfaceChanged(width: Int, height: Int) {
        worker.post {
            if (surfaceActive && mounted.get() && !closed.get()) guarded {
                NativeRenderer.resize(handle, width, height)
                drawLatest()
            }
        }
    }

    fun surfaceDestroyed() {
        mounted.set(false)
        if (closed.get()) return
        // SurfaceHolder requires that native drawing has stopped before this callback returns.
        finishOnWorker {
            if (surfaceActive) NativeRenderer.mount(handle, null)
            surfaceActive = false
            lastFrame = null
        }
    }

    fun beginSource(clear: Boolean = true): Long {
        val requested = generation.incrementAndGet()
        worker.post {
            if (requested == generation.get()) guarded {
                source?.tile?.release()
                source = null
                uploadedGeneration = 0
                if (clear && handle != 0L) {
                    NativeRenderer.setSource(handle, null, 0, 0, 0)
                    if (surfaceActive && mounted.get() && !closed.get()) {
                        NativeRenderer.draw(handle, null, false, 0f, 0f, 1f, false, null, true)
                    }
                }
            }
        }
        return requested
    }

    fun setSource(requested: Long, size: IntSize, tile: SourceTile, seed: Long) {
        if (!worker.post {
            if (requested == generation.get() && !closed.get()) guarded {
                source?.tile?.release()
                source = Source(requested, size, seed, tile)
                uploadSource()
                drawLatest()
            } else {
                tile.release()
            }
        }) tile.release()
    }

    fun requestDetail(): Long = detailGeneration.incrementAndGet()

    fun setDetail(requested: Long, version: Long, tile: SourceTile, x: Int, y: Int) {
        if (!worker.post {
            try {
                if (requested == uploadedGeneration && requested == generation.get() &&
                    version == detailGeneration.get() && handle != 0L && !closed.get()
                ) guarded {
                    NativeRenderer.setDetail(handle, tile, x, y)
                    Log.d("Grainlegit", "100% crop uploaded ${tile.size.width}×${tile.size.height} at ($x, $y)")
                    drawLatest()
                }
            } finally {
                tile.release()
            }
        }) tile.release()
    }

    suspend fun prepareExportLens(tile: SourceTile, edit: NativeEdit) = withTile(tile) {
        NativeRenderer.prepareExportLens(handle, tile, edit.packed)
    }

    /** Renders a whole-photo [tile] off screen, exactly as the settled preview shows it. */
    suspend fun fitPreview(tile: SourceTile, seed: Long, edit: Edit): Bitmap {
        val rgb = withTile(tile) { NativeRenderer.fitPreview(handle, tile, seed, edit.nativeSettings().packed) }
        return withContext(Dispatchers.Default) { rgbBitmap(rgb, tile.size.width, tile.size.height) }
    }

    fun clearExportLens() {
        worker.post {
            if (handle != 0L && !closed.get()) guarded { NativeRenderer.prepareExportLens(handle, null, null) }
        }
    }

    suspend fun exportTile(
        tile: SourceTile, outer: Rect, inner: Rect, frame: IntSize, seed: Long, edit: NativeEdit, grainResidual: Boolean = false,
    ): ByteArray = withTile(tile) {
        NativeRenderer.exportTile(
            handle, tile, outer.left, outer.top, inner.left - outer.left, inner.top - outer.top,
            inner.width(), inner.height(), frame.width, frame.height, seed, edit.packed, grainResidual,
        )
    }

    suspend fun readSource(tile: SourceTile): IntArray = withTile(tile) {
        checkNotNull(NativeRenderer.readSource(handle, tile, null))
    }

    suspend fun readRefinementContext(tile: SourceTile): ByteBuffer = withTile(tile) {
        val context = ByteBuffer.allocateDirect(tile.size.width * tile.size.height * Int.SIZE_BYTES)
        NativeRenderer.readSource(handle, tile, context)
        context
    }

    suspend fun sampleBalance(tile: SourceTile): FloatArray = withTile(tile) { NativeRenderer.sampleBalance(handle, tile) }

    private suspend fun <T> withTile(tile: SourceTile, render: () -> T): T = suspendCancellableCoroutine { continuation ->
        if (!worker.post {
            try {
                if (continuation.isActive) {
                    check(handle != 0L && !closed.get()) { "The Vulkan renderer is unavailable" }
                    continuation.resume(render())
                }
            } catch (error: Exception) {
                continuation.resumeWithException(error)
            } finally {
                tile.release()
            }
        }) {
            tile.release()
            continuation.resumeWithException(IllegalStateException("The renderer has stopped"))
        }
    }

    fun request(frame: Frame) {
        if (closed.get() || latest.getAndSet(frame) == frame) return
        NativeRenderer.interrupt(true)
        schedule()
    }

    private fun schedule() {
        if (!scheduled.compareAndSet(false, true)) return
        worker.post {
            val frame = latest.get()
            try {
                guarded { draw(frame) }
            } finally {
                scheduled.set(false)
                if (latest.get() != frame && !closed.get()) schedule()
            }
        }
    }

    private fun uploadSource() {
        val pending = source ?: return
        if (handle != 0L && pending.generation == generation.get()) {
            source = null
            try {
                NativeRenderer.setSource(handle, pending.tile, pending.size.width, pending.size.height, pending.seed)
                uploadedGeneration = pending.generation
            } finally {
                pending.tile.release()
            }
        }
    }

    private fun drawLatest() = draw(latest.get())

    private fun draw(frame: Frame?, live: Boolean = true) {
        if (frame == null || frame.generation != generation.get() || !surfaceActive ||
            !mounted.get() || closed.get() || (frame.generation != 0L && uploadedGeneration != frame.generation)
        ) return

        worker.removeCallbacks(refine)
        val start = SystemClock.elapsedRealtimeNanos()
        Trace.beginSection("Grainlegit preview")
        val result = try {
            NativeRenderer.draw(
                handle, frame.edit.packed, frame.compare, frame.center.x, frame.center.y, frame.scale, frame.useDetail,
                frame.previewToSource, live,
            )
        } finally {
            Trace.endSection()
        }
        val elapsed = SystemClock.elapsedRealtimeNanos() - start
        if (result == LIVE) performanceHints?.reportActualWorkDuration(elapsed)
        val elapsedMs = elapsed / 1_000_000.0
        if (result != EXACT) worker.postDelayed(refine, REFINE_DELAY_MS)
        if (!live || lastFrame == null || lastFrame != frame) {
            Log.d("Grainlegit", "Preview GPU completion ${elapsedMs.toInt()} ms zoomed=${frame.useDetail} " +
                "original=${frame.compare} crop=${frame.previewToSource != null} " +
                "grain=${when (result) { LIVE -> "live"; STOPPED -> "stopped"; else -> "exact" }}")
        }
        if (result == EXACT && lastFrame?.takeIf { it.generation == frame.generation && lastExact } == null) {
            main.post { settled = frame.generation }
        }
        lastExact = result == EXACT
        lastFrame = frame
        report(null)
    }

    private fun report(message: String?) {
        if (message == lastError) return
        lastError = message
        main.post { if (!closed.get()) reportError(message) }
    }

    private fun guarded(action: () -> Unit) {
        try {
            action()
        } catch (error: IllegalStateException) {
            Log.e("Grainlegit", "Renderer failed", error)
            report(error.message ?: "Could not render the preview")
        } catch (error: LinkageError) {
            Log.e("Grainlegit", "Native renderer unavailable", error)
            report("Could not load the native renderer")
        }
    }

    private fun finishOnWorker(action: () -> Unit) {
        val done = CountDownLatch(1)
        worker.post {
            try {
                guarded(action)
            } finally {
                done.countDown()
            }
        }
        done.await()
    }

    override fun close() {
        if (!closed.compareAndSet(false, true)) return
        mounted.set(false)
        finishOnWorker {
            source?.tile?.release()
            source = null
            NativeRenderer.close(handle)
            handle = 0
        }
        performanceHints?.close()
        thread.quitSafely()
    }

    private companion object {
        // Results of NativeRenderer.draw.
        const val EXACT = 0
        const val LIVE = 1
        const val STOPPED = 2
        const val REFINE_DELAY_MS = 120L
        const val LIVE_TARGET_NANOS = 6_000_000L // Within one frame at 120 Hz.
    }
}

internal fun rgbBitmap(rgb: ByteArray, width: Int, height: Int): Bitmap {
    val pixels = IntArray(width * height) { i ->
        val offset = i * 3
        Color.rgb(rgb[offset].toInt() and 255, rgb[offset + 1].toInt() and 255, rgb[offset + 2].toInt() and 255)
    }
    return Bitmap.createBitmap(pixels, width, height, Bitmap.Config.ARGB_8888)
}
