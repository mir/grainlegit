package dev.grainlegit.editor

import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.layout.layout
import androidx.compose.ui.unit.Constraints
import com.kyant.backdrop.backdrops.layerBackdrop
import com.kyant.backdrop.backdrops.rememberLayerBackdrop
import android.app.Activity
import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.graphics.Rect
import android.net.Uri
import android.provider.MediaStore
import android.util.Log
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia
import androidx.activity.result.IntentSenderRequest
import androidx.activity.result.contract.ActivityResultContracts.StartIntentSenderForResult
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.awaitTouchSlopOrCancellation
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.drag
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.systemGestures
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect as ScreenRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineStart
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.roundToInt
import kotlin.random.Random

private data class ActivePhoto(
    val photo: Photo, val layout: GeometryLayout, val geometry: Geometry, val retouches: List<Retouch>,
    val generation: Long,
) {
    val selectionImageKey = Any()
}

private fun fitTile(
    input: ImportedPhoto, layout: GeometryLayout, retouches: List<Retouch>, longEdge: Int = FIT_LONG_EDGE,
): SourceTile {
    val output = layout.output
    val scale = (longEdge.toFloat() / max(output.width, output.height)).coerceAtMost(1f)
    val size = IntSize((output.width * scale).roundToInt().coerceAtLeast(1),
        (output.height * scale).roundToInt().coerceAtLeast(1))
    return SourceTile.build(input.bitmap, input.photo.size.bounds(), output.bounds(), size,
        ownsBitmap = false, retouches = retouches, outputToSource = layout.outputToSource(), photo = input.photo)
}

private fun selectionTile(input: ImportedPhoto, photo: ActivePhoto): SourceTile =
    SourceTile.build(input.bitmap, input.photo.size.bounds(), photo.layout.output.bounds(),
        IntSize(Sam31.INPUT, Sam31.INPUT), ownsBitmap = false,
        retouches = photo.retouches, outputToSource = photo.layout.outputToSource())

/** The photo types [importPhoto] can open. */
private val photoTypes = setOf("image/jpeg", "image/heic", "image/heif")

private val decodeDispatcher = Dispatchers.IO.limitedParallelism(1)
/** Decodes neighbours without holding up the open photo. */
private val aheadDispatcher = Dispatchers.IO.limitedParallelism(1)

private class DecodedPhoto(val imported: ImportedPhoto, val name: String)

private fun decodePhoto(resolver: ContentResolver, uri: Uri) = DecodedPhoto(importPhoto(resolver, uri), resolver.photoTitle(uri))

/** A swiped-to photo and the edit it opened with. */
private data class Cover(val uri: String, val edit: Edit)

@Composable
internal fun Editor() {
    val context = LocalContext.current
    val resolver = context.contentResolver
    val scope = rememberCoroutineScope()
    val preferences = remember(context) { context.getSharedPreferences("last-edit", Context.MODE_PRIVATE) }
    var recents by remember(preferences) { mutableStateOf(loadRecentEdits(preferences)) }
    var state by rememberSaveable(stateSaver = EditorState.saver) { mutableStateOf(EditorState()) }

    val uri = state.uri
    val seed = state.seed
    val edit = state.edit
    val cropMode = state.mode as? EditorMode.Crop
    val crop = cropMode?.geometry
    val curveMode = state.mode as? EditorMode.Curves
    val curveDraft = curveMode?.points
    val balanceMode = state.mode as? EditorMode.Balance
    val picking = balanceMode != null
    val samplePoint = balanceMode?.point
    val sample = balanceMode?.sample
    val erase = (state.mode as? EditorMode.Erase)?.session
    val eraseEngine = remember(context) { EraseEngine.get(context) }
    val osorAssets = remember(context) { if (OsorAssets.supported) OsorAssets(context.applicationContext) else null }
    var osorInstalled by remember(osorAssets) { mutableStateOf(osorAssets?.installed == true) }
    var osorLicenseOpen by remember { mutableStateOf(false) }
    var osorDownload by remember { mutableStateOf<Job?>(null) }
    var osorProgress by remember { mutableStateOf(0) }
    var osorDownloadError by remember { mutableStateOf<String?>(null) }
    remember(context) { PatchStore.init(context) }

    var zoom by remember { mutableStateOf<Camera?>(null) }
    var viewport by remember { mutableStateOf(IntSize.Zero) }
    var toolbarHeight by remember { mutableIntStateOf(0) }
    // Height of the controls floating over the bottom of the preview, kept even so the photo stays pixel aligned.
    var controlsInset by remember { mutableIntStateOf(0) }
    val photoBackdrop = rememberLayerBackdrop()
    var original by remember { mutableStateOf<ImportedPhoto?>(null) }
    var current by remember { mutableStateOf<ActivePhoto?>(null) }
    var comparing by remember { mutableStateOf(false) }
    var opening by remember { mutableStateOf(false) }
    var photoError by remember { mutableStateOf<String?>(null) }
    var renderError by remember { mutableStateOf<String?>(null) }
    var exportMessage by remember { mutableStateOf<String?>(null) }
    // The last JPEG saved from this photo, offered to the share sheet next to the export message.
    var exported by remember { mutableStateOf<Uri?>(null) }
    var progress by remember { mutableFloatStateOf(0f) }
    var exportJob by remember { mutableStateOf<Job?>(null) }
    val exportCancel = remember { AtomicBoolean() }
    val exporting = exportJob != null

    fun dispatch(action: EditorAction) {
        if (action == EditorAction.SelectTool(Tool.WhiteBalance)) photoError = null
        state = state.reduce(action)
    }

    fun commit(updated: Edit) = dispatch(EditorAction.CommitEdit(updated))
    fun dismissSheet() = dispatch(EditorAction.ShowSheet(null))

    fun downloadOsor() {
        val assets = osorAssets ?: return
        if (osorDownload != null || osorInstalled) return
        osorLicenseOpen = false
        osorDownloadError = null
        osorProgress = 0
        osorDownload = scope.launch {
            try {
                assets.download { completed -> withContext(Dispatchers.Main) { osorProgress = completed } }
                osorInstalled = true
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (error: Exception) {
                Log.w("Grainlegit", "OSOR download failed", error)
                osorDownloadError = error.message ?: "Could not download OSOR"
            } finally {
                osorDownload = null
            }
        }
    }

    fun saveCurrent() {
        val (input, title, seed, edit) = state
        if (input == null) return
        if (original?.photo?.uri?.toString() != input) return
        val known = recents.firstOrNull { it.uri == input }
        // Swiping through the gallery opens many photos. Only the ones changed here belong in the recent edits.
        if (if (known == null) edit == Edit() else known.edit == edit && known.seed == seed) return
        val latest = RecentEdit(input, title, seed, edit)
        val updated = (listOf(latest) + recents.filterNot { it.uri == input }).take(30)
        if (updated == recents) return
        val retained = updated.map { it.uri }.toSet()
        val expired = recents.filterNot { it.uri in retained }
        recents = updated
        saveRecentEdits(preferences, updated)
        expired.forEach {
            runCatching { resolver.releasePersistableUriPermission(it.uri.toUri(), Intent.FLAG_GRANT_READ_URI_PERMISSION) }
        }
    }

    fun forgetRecents(uris: Set<String>) {
        val kept = recents.filterNot { it.uri in uris }
        if (kept == recents) return
        recents = kept
        saveRecentEdits(preferences, kept)
        uris.forEach {
            runCatching { resolver.releasePersistableUriPermission(it.toUri(), Intent.FLAG_GRANT_READ_URI_PERMISSION) }
        }
    }

    suspend fun pruneMissingRecents() {
        val candidates = recents.map { it.uri }
        forgetRecents(withContext(Dispatchers.IO) { candidates.filter(resolver::photoMissing).toSet() })
    }

    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(uri == null, lifecycle) {
        if (uri == null) lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) { pruneMissingRecents() }
    }

    fun resetSample() {
        dispatch(EditorAction.SetMode(EditorMode.Balance()))
        photoError = null
    }

    fun openPhoto(entry: RecentEdit) {
        saveCurrent()
        dispatch(EditorAction.Open(entry))
        photoError = null
        exportMessage = null
        exported = null
    }

    // Unedited photos keep their seed, so a page rendered ahead of a swipe has the grain the editor will show.
    val unedited = remember { HashMap<String, RecentEdit>() }
    fun entryFor(selected: String): RecentEdit = recents.firstOrNull { it.uri == selected }
        ?: unedited.getOrPut(selected) { RecentEdit(selected, "Photo", Random.nextLong(), Edit()) }
    fun openPhoto(selected: String) = openPhoto(entryFor(selected))

    // The open photo and its neighbours, decoded and rendered ahead of a swipe.
    val decoded = remember { HashMap<String, DecodedPhoto>() }
    val pages = remember { mutableStateMapOf<String, ReadyPage>() }
    fun forgetPages(input: String) {
        decoded.remove(input)
        pages.remove(input)
    }

    // The photos a swipe moves through: the gallery, or the edited photos when opened from there.
    var browsingEdited by rememberSaveable { mutableStateOf(false) }
    var album by remember { mutableStateOf(emptyList<String>()) }
    LaunchedEffect(uri == null, browsingEdited) {
        album = when {
            uri == null -> emptyList()
            browsingEdited -> recents.map { it.uri }
            else -> withContext(Dispatchers.IO) {
                resolver.loadGallery().filter { it.mime in photoTypes }.map { it.uri.toString() }
            }
        }
    }
    fun neighbour(step: Int): String? =
        album.indexOf(state.uri).takeIf { it >= 0 }?.let { album.getOrNull(it + step) }

    // The photo just swiped to, shown as a plain preview until the renderer has it.
    var cover by remember { mutableStateOf<Cover?>(null) }
    // 1 after swiping forward, -1 after swiping back.
    var heading by remember { mutableIntStateOf(1) }
    fun turnTo(target: String) {
        val panel = state.panel
        heading = if (target == neighbour(-1)) -1 else 1
        openPhoto(target)
        if (panel != state.panel) dispatch(EditorAction.SelectPanel(panel))
        cover = Cover(target, state.edit)
    }
    val pager = remember { PhotoPager(scope, ::neighbour, ::turnTo) }

    fun goBack() {
        when {
            state.sheet != null -> dismissSheet()
            state.mode != null -> {
                if (state.mode is EditorMode.Balance) photoError = null
                dispatch(EditorAction.SetMode(null))
            }
            !exporting -> {
                saveCurrent()
                dispatch(EditorAction.ClosePhoto)
            }
        }
    }

    val renderer = remember { Renderer(context.applicationContext) { renderError = it } }
    val saveLatest by rememberUpdatedState(::saveCurrent)
    DisposableEffect(renderer) {
        onDispose {
            saveLatest()
            exportCancel.set(true)
            renderer.close()
        }
    }
    BackHandler(enabled = uri != null) { goBack() }

    // Remove removal patches that no saved edit uses any more.
    LaunchedEffect(Unit) {
        val keep = (recents.flatMap { it.edit.retouches } + edit.retouches).flatMap { it.files }.toSet()
        withContext(Dispatchers.IO) { PatchStore.retainOnly(keep) }
    }

    // Closing Erase drops its selection and queued requests. The compiled models are shared.
    DisposableEffect(erase) {
        val closing = erase
        onDispose { closing?.dispose() }
    }
    // OSOR stays loaded while Erase is open, so only the first removal waits for its graphs.
    val eraseOpen = erase != null
    LaunchedEffect(eraseOpen, osorInstalled) {
        val directory = osorAssets?.directory
        if (!eraseOpen || !osorInstalled || directory == null) return@LaunchedEffect
        try {
            eraseEngine.warmOsor(directory)
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (error: Exception) {
            Log.w("Grainlegit", "Could not preload OSOR", error)
        }
    }
    DisposableEffect(eraseOpen) {
        onDispose { if (eraseOpen) eraseEngine.releaseOsor() }
    }
    val picker = rememberLauncherForActivityResult(PickVisualMedia()) { chosen ->
        if (chosen != null) {
            runCatching { resolver.takePersistableUriPermission(chosen, Intent.FLAG_GRANT_READ_URI_PERMISSION) }
            browsingEdited = false
            openPhoto(chosen.toString())
        }
    }

    LaunchedEffect(uri, seed) {
        renderer.beginSource()
        current = null
        original = null
        zoom = null
        comparing = false
        photoError = null
        val input = uri ?: return@LaunchedEffect
        opening = true
        try {
            val photo = decoded[input] ?: withContext(decodeDispatcher) { decodePhoto(resolver, input.toUri()) }
            decoded[input] = photo
            dispatch(EditorAction.Rename(photo.name))
            original = photo.imported
            saveCurrent()
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (error: Exception) {
            photoError = error.message ?: "Could not open the photo"
        } finally {
            opening = false
        }
    }

    LaunchedEffect(uri, seed, edit, original?.photo) {
        delay(300)
        saveCurrent()
    }

    val cropGeometry = crop
    val cropping = cropGeometry != null
    val sourceGeometry = if (cropping) Geometry() else edit.geometry
    val sourceRetouches = erase?.draft ?: edit.retouches
    LaunchedEffect(original, sourceGeometry, sourceRetouches) {
        val input = original ?: return@LaunchedEffect
        try {
            val (layout, tile) = withContext(decodeDispatcher) {
                val layout = GeometryLayout(input.photo.size, sourceGeometry)
                layout to fitTile(input, layout, sourceRetouches)
            }
            val generation = renderer.beginSource(clear = false)
            renderer.setSource(generation, layout.output, tile, seed)
            current = ActivePhoto(input.photo, layout, sourceGeometry, sourceRetouches, generation)
            photoError = null
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (error: Exception) {
            photoError = error.message ?: "Could not apply the geometry"
        }
    }

    val active = current
    // The controls stay in place while a swiped-to photo loads.
    val hasPhoto = active != null || cover != null
    val coverFade = remember(cover) { Animatable(1f) }
    val shown = active != null && active.photo.uri.toString() == uri
    val settled = shown && renderer.settled == active.generation
    // A change must show at once, even before the exact render of the opened photo.
    val coverOutdated = shown && cover?.let { it.edit != edit || zoom != null || comparing || state.mode != null } == true
    LaunchedEffect(cover, settled, coverOutdated, photoError) {
        if (cover == null || !settled && !coverOutdated && photoError == null) return@LaunchedEffect
        // The preview's frame reaches the screen slightly after it is drawn.
        if (!coverOutdated) delay(50)
        coverFade.animateTo(0f, tween(120))
        cover = null
    }

    // Once the open photo is done, prepare the pages a swipe would show: two onward and one back.
    LaunchedEffect(uri, seed, album, settled) {
        if (uri == null) {
            decoded.clear()
            pages.clear()
            return@LaunchedEffect
        }
        val wanted = listOf(heading, -heading, 2 * heading).mapNotNull(::neighbour)
        val keep = (wanted + uri).toSet()
        decoded.keys.retainAll(keep)
        (pages.keys - keep).forEach(pages::remove)
        if (!settled) return@LaunchedEffect
        for (input in wanted) {
            val entry = entryFor(input)
            if (pages[input]?.entry?.let { it.seed == entry.seed && it.edit == entry.edit } == true) continue
            try {
                val photo = decoded[input] ?: withContext(aheadDispatcher) { decodePhoto(resolver, input.toUri()) }
                decoded[input] = photo
                val (output, tile) = withContext(aheadDispatcher) {
                    val layout = GeometryLayout(photo.imported.photo.size, entry.edit.geometry)
                    layout.output to fitTile(photo.imported, layout, entry.edit.retouches)
                }
                val image = renderer.fitPreview(tile, entry.seed, entry.edit).asImageBitmap()
                image.prepareToDraw()
                pages[input] = ReadyPage(entry, image, output)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (error: Exception) {
                Log.w("Grainlegit", "Could not prepare the next photo", error)
            }
        }
    }

    // The edit Auto grain would produce: grain size sized for visibility at Fit, amount restored if off.
    val autoGrain = remember(edit.with(Tool.GrainSize, Tool.GrainSize.initial), active?.layout?.output) {
        val output = active?.layout?.output
        val base = if (edit[Tool.Grain] < 0.05f) edit.with(Tool.Grain, Tool.Grain.initial) else edit
        if (output == null) null else runCatching {
            base.with(Tool.GrainSize, NativeRenderer.autoGrainSize(base.nativeSettings().packed, output.width, output.height))
        }.getOrNull()
    }

    // Let the preview settle first. Select and Remove share these models with the warm-up.
    LaunchedEffect(active != null) {
        if (active == null) return@LaunchedEffect
        delay(500)
        try {
            eraseEngine.warmSelection()
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (error: Exception) {
            Log.w("Grainlegit", "Could not warm object selection", error)
        }
        try {
            eraseEngine.warmRemoval()
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (error: Exception) {
            Log.w("Grainlegit", "Could not warm object removal", error)
        }
    }

    val selectionDraft = erase
    val selectionMode = selectionDraft?.mode
    val selectionImageKey = active?.selectionImageKey
    var preparingSelection by remember(selectionDraft, selectionMode, selectionImageKey) { mutableStateOf(false) }
    LaunchedEffect(selectionDraft, selectionMode, selectionImageKey) {
        val state = selectionDraft ?: return@LaunchedEffect
        val shown = active ?: return@LaunchedEffect
        val input = original ?: return@LaunchedEffect
        if (selectionMode != EraseMode.Select || shown.retouches != state.draft ||
            shown.layout.output != state.output || shown.photo != input.photo) return@LaunchedEffect
        preparingSelection = true
        try {
            eraseEngine.prepareSelection(shown.selectionImageKey) { renderer.readSource(selectionTile(input, shown)) }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (error: Exception) {
            Log.w("Grainlegit", "Could not prepare the photo for selection", error)
        } finally {
            preparingSelection = false
        }
    }
    val eraseWork = selectionDraft?.busy ?: EraseWork.Preparing.takeIf { preparingSelection }
    val eraseWorking = eraseWork != null
    var showEraseWork by remember(eraseWorking) { mutableStateOf(false) }
    LaunchedEffect(eraseWorking) {
        if (eraseWorking) {
            delay(140)
            showEraseWork = true
        }
    }
    val shownEraseWork = eraseWork.takeIf { showEraseWork }

    val cropSourceSize = active?.takeIf { cropping && it.geometry == sourceGeometry }?.photo?.size
    // Changing the window leaves the cached image, camera, and presentation matrix alone.
    val uncropped = cropGeometry?.withoutCrop()
    val cropPreview = remember(cropSourceSize, uncropped) {
        if (cropSourceSize != null && uncropped != null) GeometryLayout(cropSourceSize, uncropped) else null
    }
    val warp = remember(cropPreview) { cropPreview?.previewToSource() }
    val photoSize = cropPreview?.output ?: active?.layout?.output
    val fitViewport = if (cropping) {
        val density = LocalDensity.current
        val direction = LocalLayoutDirection.current
        val system = WindowInsets.systemGestures
        val gap = with(density) { 12.dp.roundToPx() }
        val minimum = with(density) { 24.dp.roundToPx() }
        val side = maxOf(minimum, maxOf(system.getLeft(density, direction), system.getRight(density, direction)) + gap)
            .coerceAtMost(viewport.width / 3)
        val end = maxOf(minimum, maxOf(toolbarHeight, system.getTop(density), system.getBottom(density)) + gap)
            .coerceAtMost(viewport.height / 3)
        IntSize(viewport.width - 2 * side, viewport.height - 2 * end)
    } else viewport
    val fit = if (photoSize != null) fitScale(photoSize, fitViewport) else 1f
    val zoomEnabled = !cropping && !picking && curveDraft == null && active?.geometry == edit.geometry
    val view = photoSize?.let { ((if (zoomEnabled) zoom else null) ?: Camera(fit, it.center())).constrain(it, viewport, fit) }
    val fullResolution = zoomEnabled && view?.scale == 1f && zoom != null
    val previewEdit = edit.copy(curves = curveDraft ?: edit.curves, balance = sample?.gains ?: edit.balance)
    val nativeEdit = remember(previewEdit) { previewEdit.nativeSettings() }
    // Read here so a press recomposes this scope: reads inside SideEffect are not tracked, and the
    // compare button's own read only recomposes the toolbar.
    val showOriginal = comparing
    SideEffect {
        val previewCamera = if (warp == null) view?.pixelAligned(viewport) else view
        // The preview surface runs under the controls, so its centre sits half their height below the viewport's.
        val center = previewCamera?.let { it.center + Offset(0f, controlsInset / 2f / it.scale) } ?: Offset.Zero
        renderer.request(Frame(active?.generation ?: 0L, center,
            previewCamera?.scale ?: 1f, nativeEdit, showOriginal, fullResolution, warp))
    }

    val visible = if (fullResolution && viewport.width > 0 && viewport.height > 0) {
        // The renderer only uses a tile that covers its whole surface, which runs under the controls.
        view.pixelAligned(viewport).visibleRegion(photoSize, viewport).apply {
            bottom = (bottom + controlsInset).coerceAtMost(photoSize.height)
        }
    } else null
    val padding = remember(nativeEdit, photoSize, visible != null) {
        if (visible != null && photoSize != null) runCatching {
            NativeRenderer.padding(nativeEdit.packed, photoSize.width, photoSize.height)
        }.getOrNull() else null
    }
    var covered by remember(active) { mutableStateOf<Rect?>(null) }
    val needed = if (visible != null && padding != null) visible.copyExpanded(photoSize!!, padding) else null
    LaunchedEffect(active, needed) {
        if (active == null || needed == null || covered?.contains(needed) == true) return@LaunchedEffect
        val detail = renderer.requestDetail()
        delay(55)
        val outer = needed.copyExpanded(active.layout.output, 48)
        try {
            val tile = withContext(decodeDispatcher) { active.photo.outputTile(resolver, active.layout, outer, active.retouches) }
            renderer.setDetail(active.generation, detail, tile, outer.left, outer.top)
            covered = outer
            photoError = null
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (error: Exception) {
            photoError = error.message ?: "Could not load the 100% view"
        }
    }

    val currentView by rememberUpdatedState(view)
    val currentViewport by rememberUpdatedState(viewport)
    val currentCrop by rememberUpdatedState(cropMode)
    val currentPhoto by rememberUpdatedState(active)
    val selection = remember(cropSourceSize, cropGeometry) {
        if (cropSourceSize != null && cropGeometry != null) GeometryLayout(cropSourceSize, cropGeometry) else null
    }
    val cropWindow = if (selection != null && cropPreview != null) {
        val topLeft = viewport.center() + (selection.cropOrigin - cropPreview.cropOrigin - cropPreview.output.center()) * fit
        ScreenRect(topLeft, Size(selection.output.width * fit, selection.output.height * fit))
    } else null
    val currentCropWindow by rememberUpdatedState(cropWindow)
    val currentCropSize by rememberUpdatedState(cropPreview?.output)
    val cropTouchArea by rememberUpdatedState(ScreenRect(
        viewport.center() - fitViewport.center(), Size(fitViewport.width.toFloat(), fitViewport.height.toFloat()),
    ))
    val currentFit by rememberUpdatedState(fit)
    val currentPhotoSize by rememberUpdatedState(photoSize)
    val currentErase by rememberUpdatedState(erase)
    fun transformView(centroid: Offset, pan: Offset, factor: Float) {
        val size = currentPhotoSize ?: return
        val old = currentView ?: return
        val screenCenter = currentViewport.center()
        val scale = (old.scale * factor).coerceIn(currentFit, 1f)
        val anchor = old.center + (centroid - screenCenter) / old.scale
        val center = anchor - (centroid + pan - screenCenter) / scale
        zoom = if (scale <= currentFit) null else Camera(scale, center).constrain(size, currentViewport, currentFit)
    }

    fun eraseTap(point: Offset) {
        val state = erase ?: return
        val camera = view ?: return
        val pixel = camera.toOutput(point, viewport)
        val output = state.output
        if (pixel.x !in 0f..output.width.toFloat() || pixel.y !in 0f..output.height.toFloat()) return
        if (state.busy != null || state.mode != EraseMode.Select) return
        val shown = active ?: return
        val input = original ?: return
        if (shown.retouches != state.draft || shown.layout.output != output || shown.photo != input.photo) return
        state.message = null
        state.busy = EraseWork.Finding
        state.operation = scope.launch {
            try {
                val start = System.nanoTime()
                val prompt = Prompt(pixel.x / output.width, pixel.y / output.height)
                val found = eraseEngine.select(shown.selectionImageKey, prompt) {
                    renderer.readSource(selectionTile(input, shown))
                }
                if (erase !== state) return@launch
                Log.i("Grainlegit", "Segmented in ${(System.nanoTime() - start) / 1_000_000} ms " +
                    "(object ${"%.2f".format(found.objectScore)}, score ${"%.2f".format(found.score)})")
                if (!found.found) state.message = "No object found there. Try Brush."
                else {
                    state.selection.checkpoint()
                    state.selection.add(found)
                    state.selectionChanged()
                }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (error: Throwable) {
                Log.e("Grainlegit", "Segmentation failed", error)
                state.message = "Could not select the object. Try Brush."
            } finally {
                state.busy = null
            }
        }
    }

    fun eraseRemove() {
        val state = erase ?: return
        val shown = active ?: return
        if (shown.retouches != state.draft || state.busy != null || state.liveStroke != null) return
        val osorDirectory = osorAssets?.directory?.takeIf { osorInstalled }
        state.busy = EraseWork.Removing
        state.message = null
        state.operation = scope.launch {
            try {
                val existing = state.draft
                val remover = Remover(shown.photo, shown.layout, resolver, renderer)
                val start = System.nanoTime()
                val selection = state.snapshot() ?: return@launch
                var quick: RemovalCandidate? = null
                val precise = try {
                    selection.use {
                        eraseEngine.remove(remover, it, existing, osorDirectory) { candidate ->
                            if (erase !== state) return@remove
                            Log.i("Grainlegit", "Instant fill in ${(System.nanoTime() - start) / 1_000_000} ms " +
                                "(${candidate.label} ${"%.0f".format(candidate.ms)} ms)")
                            quick = candidate
                            state.draft = existing + candidate.retouch
                            if (osorDirectory != null) state.busy = EraseWork.Refining
                        }
                    }
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (error: Throwable) {
                    if (quick == null) throw error
                    Log.e("Grainlegit", "Precise removal failed, keeping the instant fill", error)
                    state.message = "Kept the quick fill: ${error.message ?: "precise removal failed"}"
                    null
                }
                if (erase !== state) return@launch
                if (precise != null) {
                    Log.i("Grainlegit", "Precise fill in ${(System.nanoTime() - start) / 1_000_000} ms " +
                        "(${precise.label} ${"%.0f".format(precise.ms)} ms)")
                    state.draft = existing + precise.retouch
                }
                state.selection.reset()
                state.selectionChanged()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (error: Throwable) {
                Log.e("Grainlegit", "Removal failed", error)
                state.message = error.message ?: "Could not remove the selection"
            } finally {
                state.busy = null
            }
        }
    }
    val canZoom by rememberUpdatedState(zoomEnabled)
    val latestEraseTap by rememberUpdatedState<(Offset) -> Unit> { eraseTap(it) }

    val gestures = when {
        erase != null -> Modifier.pointerInput(Unit) {
            eraseGestures({ currentErase }, { currentView }, { currentViewport }, { latestEraseTap(it) }, ::transformView)
        }
        cropping -> Modifier.pointerInput(Unit) {
            awaitEachGesture {
                val down = awaitFirstDown()
                val point = down.position
                if (!cropTouchArea.contains(point)) return@awaitEachGesture
                val photo = currentCropSize ?: return@awaitEachGesture
                val window = currentCropWindow ?: return@awaitEachGesture
                val mode = currentCrop ?: return@awaitEachGesture
                val scale = currentView?.scale ?: return@awaitEachGesture
                val bounds = Size(photo.width * scale, photo.height * scale)
                val handleRadius = 20.dp.toPx()
                val nearX = minOf(abs(point.x - window.left), abs(point.x - window.right)) <= handleRadius
                val nearY = minOf(abs(point.y - window.top), abs(point.y - window.bottom)) <= handleRadius
                val corner = if (nearX && nearY) Offset(if (point.x < window.center.x) -1f else 1f,
                    if (point.y < window.center.y) -1f else 1f) else null
                if (corner == null && !window.contains(point)) return@awaitEachGesture
                val cropDrag = CropDrag(mode.geometry, window, bounds, currentViewport.center(), corner)
                var movement = Offset.Zero
                val start = awaitTouchSlopOrCancellation(down.id) { change, overSlop ->
                    movement = overSlop
                    change.consume()
                } ?: return@awaitEachGesture
                dispatch(EditorAction.SetCrop(cropDrag.move(movement)))
                drag(start.id) { event ->
                    movement += event.position - event.previousPosition
                    dispatch(EditorAction.SetCrop(cropDrag.move(movement)))
                    event.consume()
                }
            }
        }
        picking -> Modifier.pointerInput(Unit) {
            detectTapGestures { point ->
                val photo = currentPhoto ?: return@detectTapGestures
                val camera = currentView ?: return@detectTapGestures
                val pixel = camera.center + (point - currentViewport.center()) / camera.scale
                if (pixel.x !in 0f..<photo.layout.output.width.toFloat() || pixel.y !in 0f..<photo.layout.output.height.toFloat()) {
                    return@detectTapGestures
                }
                val mode = state.mode as? EditorMode.Balance ?: return@detectTapGestures
                dispatch(EditorAction.SetMode(mode.copy(point = IntOffset(pixel.x.toInt(), pixel.y.toInt()))))
            }
        }
        state.mode == null -> Modifier.pointerInput(Unit) {
            photoGestures(pager, canSwipe = { zoom == null && exportJob == null }) { centroid, pan, factor ->
                if (canZoom) transformView(centroid, pan, factor)
            }
        }
        else -> Modifier
    }

    LaunchedEffect(picking, samplePoint, active) {
        val point = samplePoint ?: return@LaunchedEffect
        if (!picking || active == null) return@LaunchedEffect
        try {
            val region = Rect(point.x, point.y, point.x + 1, point.y + 1).copyExpanded(active.layout.output, 4)
            val tile = withContext(decodeDispatcher) {
                active.photo.outputTile(resolver, active.layout, region, active.retouches)
            }
            val measured = renderer.sampleBalance(tile)
            val mode = state.mode as? EditorMode.Balance
            if (mode?.point == point) {
                val color = Color(measured[0], measured[1], measured[2])
                val sample = BalanceSample(point, color, measured.slice(3..5))
                dispatch(EditorAction.SetMode(mode.copy(sample = sample)))
            }
            photoError = null
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (error: Exception) {
            photoError = error.message ?: "Could not sample white balance"
        }
    }

    // The edit is part of the photo now, so start over from the new file. Its grain is baked in, so add none.
    fun photoReplaced(replaced: Uri) {
        Thumbnails.forget(replaced)
        val input = replaced.toString()
        forgetPages(input)
        forgetRecents(setOf(input))
        if (state.uri != input) return
        original = null
        dispatch(EditorAction.Open(RecentEdit(input, state.title, Random.nextLong(), Edit().with(Tool.Grain, 0f))))
    }

    fun startExport(photo: ActivePhoto, replacement: PhotoReplacement? = null) {
        val input = original ?: return
        if (exportJob != null || photo.photo.uri.toString() != state.uri) return
        exportCancel.set(false)
        exportMessage = null
        exported = null
        progress = 0f
        val snapshot = state.edit
        val exportEdit = snapshot.nativeSettings()
        val prepareLens = snapshot[Tool.LensGlow] > 0f || snapshot[Tool.LensAperture] < Tool.LensAperture.max
        val exportSeed = state.seed
        exportJob = scope.launch(start = CoroutineStart.LAZY) {
            try {
                val layout = GeometryLayout(photo.photo.size, snapshot.geometry)
                if (prepareLens) {
                    withContext(decodeDispatcher) {
                        renderer.prepareExportLens(fitTile(input, layout, snapshot.retouches), exportEdit)
                    }
                }
                exported = savePhoto(context, renderer, photo.photo, layout, exportSeed, exportEdit, snapshot.retouches,
                    exportCancel, replacement) {
                    progress = it
                }
                exportMessage = if (replacement != null) "Original replaced" else "Saved to your gallery"
            } catch (cancelled: CancellationException) {
                exportMessage = if (replacement?.done?.get() == true) "Original replaced" else "Export cancelled"
                throw cancelled
            } catch (error: Exception) {
                exportMessage = error.message ?: "Could not export the photo"
            } finally {
                if (prepareLens) renderer.clearExportLens()
                exportJob = null
                if (replacement?.done?.get() == true) photoReplaced(replacement.uri)
            }
        }
        exportJob?.start()
    }

    // The photo Android is asking about in its replace or delete dialog.
    var asked by rememberSaveable { mutableStateOf<String?>(null) }
    val replacer = rememberLauncherForActivityResult(StartIntentSenderForResult()) { result ->
        val photo = current
        if (result.resultCode == Activity.RESULT_OK && photo != null && photo.photo.uri.toString() == asked) {
            startExport(photo, PhotoReplacement(photo.photo.uri))
        }
    }
    val deleter = rememberLauncherForActivityResult(StartIntentSenderForResult()) { result ->
        val deleted = asked
        if (result.resultCode == Activity.RESULT_OK && deleted != null) {
            Thumbnails.forget(deleted.toUri())
            forgetPages(deleted)
            forgetRecents(setOf(deleted))
            if (state.uri == deleted) {
                val next = neighbour(1) ?: neighbour(-1)
                original = null
                if (next != null) turnTo(next) else dispatch(EditorAction.ClosePhoto)
            }
            album = album - deleted
        }
    }
    val mediaPhoto = uri?.toUri()?.takeIf { it.isMediaImage() }

    if (uri == null) {
        Gallery(recents, open = { chosen ->
            browsingEdited = false
            openPhoto(chosen.toString())
        }, resume = { entry ->
            browsingEdited = true
            openPhoto(entry)
        }, openPicker = { picker.launch(PickVisualMediaRequest(PickVisualMedia.ImageOnly)) })
    } else Column(Modifier.fillMaxSize().safeDrawingPadding()) {
        run {
            Box(Modifier.fillMaxWidth().weight(1f).background(background)) {
                val swiping by remember { derivedStateOf { pager.offset != 0f } }
                val page = pageDistance(viewport.width)
                Box(Modifier.fillMaxSize().layerBackdrop(photoBackdrop)) {
                    Box(Modifier.fillMaxSize().graphicsLayer { translationX = pager.offset }) {
                        PreviewSurface(renderer)
                        cover?.let {
                            PhotoPage(it.uri, pages[it.uri], viewport, controlsInset, Modifier.graphicsLayer { alpha = coverFade.value })
                        }
                    }
                    for (step in listOf(-1, 1)) {
                        val beside = remember(album, uri, step) { neighbour(step) } ?: continue
                        // Off screen but composed, so its preview is ready when a swipe starts.
                        key(beside) {
                            PhotoPage(beside, pages[beside], viewport, controlsInset, Modifier.graphicsLayer {
                                translationX = pager.offset + step * page
                                alpha = if (swiping) 1f else 0f
                            })
                        }
                    }
                }
                CompositionLocalProvider(LocalGlassBackdrop provides photoBackdrop) {
                    Column(Modifier.fillMaxSize()) {
                        Box(Modifier.fillMaxWidth().weight(1f)
                            .onSizeChanged { viewport = it }.then(gestures), contentAlignment = Alignment.Center) {
                            if (erase != null) EraseOverlay(erase, view, viewport, shownEraseWork)
                            if (cropWindow != null && cropPreview != null) {
                                val photoArea = ScreenRect(viewport.center() - cropPreview.output.center() * fit,
                                    Size(cropPreview.output.width * fit, cropPreview.output.height * fit))
                                CropGrid(cropWindow, photoArea)
                            }
                            if (picking && photoSize != null) {
                                samplePoint?.let { point ->
                                    val topLeft = viewport.center() - photoSize.center() * fit
                                    SampleTarget(topLeft + Offset(point.x.toFloat(), point.y.toFloat()) * fit)
                                }
                            }
                            val status = photoError ?: renderError ?: shownEraseWork?.title ?: erase?.message
                                ?: "Opening photo…".takeIf { cover == null && (opening || (active == null && original != null)) }
                            if (status != null) Box(
                                (if (shownEraseWork != null) {
                                    Modifier.align(Alignment.TopCenter).padding(top = with(LocalDensity.current) { toolbarHeight.toDp() } + 12.dp)
                                } else Modifier).glassCapsule(),
                            ) {
                                Text(status, Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
                            }
                            EditorToolbar(
                                Modifier.align(Alignment.TopCenter).onSizeChanged { toolbarHeight = it.height },
                                state, hasPhoto, comparing, progress.takeIf { exporting }, exportMessage,
                                dispatch = ::dispatch,
                                back = ::goBack,
                                compare = { comparing = it },
                                apply = {
                                    if (crop != null && crop != state.edit.geometry) zoom = null
                                    if (picking) photoError = null
                                    dispatch(EditorAction.ApplyMode)
                                },
                                delete = mediaPhoto?.let { photo -> {
                                    asked = photo.toString()
                                    val request = MediaStore.createDeleteRequest(resolver, listOf(photo))
                                    deleter.launch(IntentSenderRequest.Builder(request.intentSender).build())
                                } },
                                save = { dispatch(EditorAction.ShowSheet(Sheet.Save)) },
                                cancelExport = {
                                    exportCancel.set(true)
                                    exportJob?.cancel()
                                },
                                share = exported?.let { saved -> { context.sharePhoto(saved) } },
                                dismissExportMessage = {
                                    exportMessage = null
                                    exported = null
                                },
                            )
                        }
                        Spacer(Modifier.fillMaxWidth().layout { measurable, constraints ->
                            val placeable = measurable.measure(Constraints.fixed(constraints.maxWidth, controlsInset))
                            layout(placeable.width, placeable.height) { placeable.place(0, 0) }
                        })
                    }

                    Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth()
                        .onSizeChanged { controlsInset = it.height + it.height % 2 }) {
                        EditorToolDock(
                            state, hasPhoto, autoGrain, ::dispatch, ::resetSample,
                            newEraseSession = {
                                active?.let { EraseState(it.layout.output, state.edit.retouches, eraseEngine.selectionAvailable) }
                            },
                            remove = ::eraseRemove,
                            modelControls = {
                                if (osorAssets != null && !osorInstalled) {
                                    OsorControls(osorProgress.takeIf { osorDownload != null }, osorDownloadError,
                                        download = { osorLicenseOpen = true }, cancel = { osorDownload?.cancel() })
                                }
                            },
                        )
                    }
                    when (state.sheet) {
                        Sheet.Stock -> {
                            val input = original
                            if (input != null && active != null) {
                                FilmStockSheet(edit, active.generation, renderer, seed, loadSource = {
                                    withContext(decodeDispatcher) { fitTile(input, active.layout, active.retouches, longEdge = 768) }
                                }, dismiss = ::dismissSheet) { stock ->
                                    dispatch(EditorAction.SelectStock(stock.id))
                                }
                            }
                        }
                        Sheet.Format -> EditorSheet("Negative format", ::dismissSheet) {
                            Text("Smaller negatives make grain more visible.", color = muted, modifier = Modifier.padding(bottom = 8.dp))
                            formatNames.forEachIndexed { index, name ->
                                val width = formatWidths[index].toString().removeSuffix(".0")
                                SheetChoice(name, edit.format == index, "$width mm wide") {
                                    commit(state.edit.copy(format = index))
                                    dismissSheet()
                                }
                            }
                        }
                        Sheet.Ratio -> EditorSheet("Aspect ratio", ::dismissSheet) {
                            cropRatios.forEachIndexed { index, ratio ->
                                SheetChoice(ratio, crop?.ratio == index) {
                                    val mode = state.mode as? EditorMode.Crop
                                    if (mode != null) dispatch(EditorAction.SetCrop(mode.geometry.copy(ratio = index)))
                                    dismissSheet()
                                }
                            }
                        }
                        Sheet.Save -> EditorSheet("Save", ::dismissSheet) {
                            SheetChoice("Save a copy", false, "Adds a new JPEG to Pictures/Grainlegit") {
                                dismissSheet()
                                active?.let { startExport(it) }
                            }
                            if (mediaPhoto != null) {
                                SheetChoice("Replace original", false, "Overwrites this photo. This can't be undone.") {
                                    dismissSheet()
                                    asked = mediaPhoto.toString()
                                    val request = MediaStore.createWriteRequest(resolver, listOf(mediaPhoto))
                                    replacer.launch(IntentSenderRequest.Builder(request.intentSender).build())
                                }
                            }
                        }
                        null -> Unit
                    }
                }
            }
        }
    }

    if (osorLicenseOpen && osorAssets != null) {
        val license = remember(osorAssets) { osorAssets.license() }
        OsorLicenseDialog(license, ::downloadOsor) { osorLicenseOpen = false }
    }
}

private data class CropDrag(
    val draft: Geometry, val window: ScreenRect, val photo: Size, val viewportCenter: Offset, val corner: Offset?,
) {
    fun move(delta: Offset): Geometry {
        val origin = viewportCenter - Offset(photo.width, photo.height) / 2f
        if (corner == null) {
            val center = window.center + delta - origin
            return draft.copy(centerX = (center.x / photo.width).coerceIn(0f, 1f),
                centerY = (center.y / photo.height).coerceIn(0f, 1f))
        }

        val dx = delta.x * corner.x
        val dy = delta.y * corner.y
        val width: Float
        val height: Float
        if (draft.ratio == 0) {
            width = (window.width + dx).coerceIn(photo.width * 0.05f, photo.width)
            height = (window.height + dy).coerceIn(photo.height * 0.05f, photo.height)
        } else {
            val resize = (dx * window.width + dy * window.height) / (window.width * window.width + window.height * window.height)
            val maxScale = minOf(photo.width / window.width, photo.height / window.height)
            val scale = (1f + resize).coerceIn(0.1f, maxScale.coerceAtLeast(0.1f))
            width = window.width * scale
            height = window.height * scale
        }
        val center = window.center + Offset((width - window.width) * corner.x, (height - window.height) * corner.y) / 2f - origin
        return draft.copy(width = (width / photo.width).coerceIn(0.001f, 1f),
            height = (height / photo.height).coerceIn(0.001f, 1f),
            centerX = (center.x / photo.width).coerceIn(0f, 1f), centerY = (center.y / photo.height).coerceIn(0f, 1f))
    }
}
