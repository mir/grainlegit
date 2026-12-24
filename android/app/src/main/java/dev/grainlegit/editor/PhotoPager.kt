package dev.grainlegit.editor

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.spring
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculateCentroidSize
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.input.pointer.PointerInputScope
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.input.pointer.positionChanged
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import kotlin.math.abs

private const val PAGE_EDGE = 1280
private val pageGap = 16.dp

/** Slides the open photo sideways to its neighbours. [neighbour] finds the photo 1 after or -1 before the open one. */
internal class PhotoPager(
    private val scope: CoroutineScope, private val neighbour: (Int) -> String?, private val open: (String) -> Unit,
) {
    private val slide = Animatable(0f)
    // The photo a finished swipe is still gliding to.
    private var landing: String? = null
    val offset get() = slide.value

    /** Opens the photo of a finished swipe right away, without waiting for the glide. */
    fun land() {
        val target = landing ?: return
        landing = null
        open(target)
        scope.launch { slide.snapTo(0f) }
    }

    fun drag(distance: Float) {
        val held = if (neighbour(if (distance < 0) 1 else -1) == null) distance * 0.25f else distance
        scope.launch { slide.snapTo(held) }
    }

    /** Ends a swipe of [distance]: glides to the neighbour after [page] pixels, or back. */
    fun release(distance: Float, velocity: Float, page: Float, flick: Float) {
        val flicked = abs(velocity) > flick
        val turns = if (flicked) velocity * distance > 0 else abs(distance) > page / 3
        val target = if (turns) neighbour(if (distance < 0) 1 else -1) else null
        landing = target
        scope.launch {
            val end = if (target == null) 0f else if (distance < 0) -page else page
            slide.animateTo(end, spring(1f, 900f, 1f), velocity)
            land()
        }
    }
}

/** Pinch and pan the photo, or swipe sideways to turn the page when [canSwipe]. */
internal suspend fun PointerInputScope.photoGestures(
    pager: PhotoPager, canSwipe: () -> Boolean, transform: (centroid: Offset, pan: Offset, factor: Float) -> Unit,
) = awaitEachGesture {
    val down = awaitFirstDown(requireUnconsumed = false)
    pager.land()
    var swipeable = !down.isConsumed && canSwipe()
    val slop = viewConfiguration.touchSlop
    val tracker = VelocityTracker()
    tracker.addPosition(down.uptimeMillis, down.position)
    var swiping = false
    var transforming = false
    var distance = 0f
    var velocity = 0f
    var pan = Offset.Zero
    var factor = 1f
    try {
        while (true) {
            val event = awaitPointerEvent()
            if (event.changes.any { it.isConsumed }) break
            if (swiping) {
                val change = event.changes.firstOrNull { it.id == down.id } ?: break
                tracker.addPosition(change.uptimeMillis, change.position)
                if (!change.pressed) {
                    velocity = tracker.calculateVelocity().x
                    break
                }
                distance += change.positionChange().x
                pager.drag(distance)
                event.changes.forEach { it.consume() }
                continue
            }
            if (event.changes.none { it.pressed }) break
            event.changes.firstOrNull { it.id == down.id }?.let { tracker.addPosition(it.uptimeMillis, it.position) }
            if (event.changes.count { it.pressed } > 1) swipeable = false
            val panChange = event.calculatePan()
            val zoomChange = event.calculateZoom()
            if (!transforming) {
                pan += panChange
                factor *= zoomChange
                val pinch = abs(1 - factor) * event.calculateCentroidSize(useCurrent = false)
                if (pinch <= slop && pan.getDistance() <= slop) continue
                if (swipeable && abs(pan.x) > abs(pan.y)) {
                    swiping = true
                    event.changes.forEach { it.consume() }
                    continue
                }
                transforming = true
            }
            if (zoomChange != 1f || panChange != Offset.Zero) {
                transform(event.calculateCentroid(useCurrent = false), panChange, zoomChange)
            }
            event.changes.forEach { if (it.positionChanged()) it.consume() }
        }
    } finally {
        if (swiping) pager.release(distance, velocity, size.width + pageGap.toPx(), 400.dp.toPx())
    }
}

/** A neighbour rendered ahead of a swipe: [image] is what the editor will show for [entry]. */
internal class ReadyPage(val entry: RecentEdit, val image: ImageBitmap, val output: IntSize)

/** Shows [ready], or the system's small preview until it exists, where the editor shows the whole photo. */
@Composable
internal fun PhotoPage(uri: String, ready: ReadyPage?, viewport: IntSize, bottomInset: Int, modifier: Modifier = Modifier) {
    val resolver = LocalContext.current.contentResolver
    val source = uri.toUri()
    val bitmap by produceState(Thumbnails.cached(source, PAGE_EDGE), uri) {
        value = Thumbnails.load(resolver, source, PAGE_EDGE)
    }
    Box(modifier.fillMaxSize().background(background)
        .padding(bottom = with(LocalDensity.current) { bottomInset.toDp() })) {
        // Like the editor, never enlarge a photo smaller than the screen.
        val small = ready != null && ready.output.width <= viewport.width && ready.output.height <= viewport.height
        (ready?.image ?: bitmap)?.let {
            Image(it, contentDescription = null, Modifier.fillMaxSize(),
                contentScale = if (small) ContentScale.Inside else ContentScale.Fit)
        }
    }
}

/** How far a page sits from the open photo, in screen widths of [width] pixels. */
@Composable
internal fun pageDistance(width: Int): Float = width + with(LocalDensity.current) { pageGap.toPx() }
