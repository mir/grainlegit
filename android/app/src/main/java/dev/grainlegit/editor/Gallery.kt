package dev.grainlegit.editor

import android.Manifest
import android.app.Activity
import android.content.ClipData
import android.content.ContentResolver
import android.content.ContentUris
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.database.ContentObserver
import android.location.Address
import android.location.Geocoder
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.provider.MediaStore
import android.util.LruCache
import android.util.Size
import android.view.HapticFeedbackConstants
import android.widget.Toast
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.IntentSenderRequest
import androidx.activity.result.contract.ActivityResultContracts.RequestMultiplePermissions
import androidx.activity.result.contract.ActivityResultContracts.StartIntentSenderForResult
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.awaitLongPressOrCancellation
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.ContextCompat
import androidx.exifinterface.media.ExifInterface
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import com.kyant.backdrop.backdrops.layerBackdrop
import com.kyant.backdrop.backdrops.rememberLayerBackdrop
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlin.coroutines.resume
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext

internal data class GalleryPhoto(val id: Long, val uri: Uri, val taken: Long, val mime: String?)

private sealed interface GalleryItem {
    data class Day(val date: LocalDate, val photos: List<GalleryPhoto>) : GalleryItem
    data class Photo(val photo: GalleryPhoto) : GalleryItem
}

private enum class MediaAccess { Full, Partial, None }

private fun Context.mediaAccess(): MediaAccess = when {
    ContextCompat.checkSelfPermission(this, Manifest.permission.READ_MEDIA_IMAGES) ==
        PackageManager.PERMISSION_GRANTED -> MediaAccess.Full
    ContextCompat.checkSelfPermission(this, Manifest.permission.READ_MEDIA_VISUAL_USER_SELECTED) ==
        PackageManager.PERMISSION_GRANTED -> MediaAccess.Partial
    else -> MediaAccess.None
}

private val mediaPermissions = arrayOf(
    Manifest.permission.READ_MEDIA_IMAGES,
    Manifest.permission.READ_MEDIA_VISUAL_USER_SELECTED,
    Manifest.permission.ACCESS_MEDIA_LOCATION,
)

/** Every photo MediaStore can show us, newest first. */
internal fun ContentResolver.loadGallery(): List<GalleryPhoto> {
    val collection = MediaStore.Images.Media.getContentUri(MediaStore.VOLUME_EXTERNAL)
    val columns = arrayOf(MediaStore.Images.Media._ID, MediaStore.Images.Media.DATE_TAKEN,
        MediaStore.Images.Media.DATE_MODIFIED, MediaStore.Images.Media.MIME_TYPE)
    val photos = ArrayList<GalleryPhoto>()
    query(collection, columns, null, null, null)?.use { cursor ->
        while (cursor.moveToNext()) {
            val id = cursor.getLong(0)
            val taken = if (cursor.isNull(1)) cursor.getLong(2) * 1000 else cursor.getLong(1)
            photos += GalleryPhoto(id, ContentUris.withAppendedId(collection, id), taken, cursor.getString(3))
        }
    }
    photos.sortWith(compareByDescending<GalleryPhoto> { it.taken }.thenByDescending { it.id })
    return photos
}

private fun groupByDay(photos: List<GalleryPhoto>): List<GalleryItem> {
    val zone = ZoneId.systemDefault()
    val items = ArrayList<GalleryItem>(photos.size + photos.size / 8)
    var day: LocalDate? = null
    var start = 0
    fun close(end: Int) {
        val date = day ?: return
        items += GalleryItem.Day(date, photos.subList(start, end))
        for (index in start until end) items += GalleryItem.Photo(photos[index])
    }
    photos.forEachIndexed { index, photo ->
        val date = Instant.ofEpochMilli(photo.taken).atZone(zone).toLocalDate()
        if (date != day) {
            close(index)
            day = date
            start = index
        }
    }
    close(photos.size)
    return items
}

private val sameYear = DateTimeFormatter.ofPattern("d MMM", Locale.getDefault())
private val otherYear = DateTimeFormatter.ofPattern("d MMM yyyy", Locale.getDefault())

private fun dayLabel(date: LocalDate): String {
    val today = LocalDate.now()
    return when {
        date == today -> "Today"
        date == today.minusDays(1) -> "Yesterday"
        date.year == today.year -> sameYear.format(date)
        else -> otherYear.format(date)
    }
}

/** Thumbnails are small and cheap to recreate, so keep about 48 MiB of them across recompositions. */
internal object Thumbnails {
    private val cache = object : LruCache<String, ImageBitmap>(48 * 1024 * 1024) {
        override fun sizeOf(key: String, value: ImageBitmap) = value.width * value.height * 4
    }
    private val dispatcher = Dispatchers.IO.limitedParallelism(4)

    fun cached(uri: Uri, edge: Int): ImageBitmap? = cache["$uri@$edge"]

    /** Drop the thumbnails of a photo whose file has changed. */
    fun forget(uri: Uri) = cache.snapshot().keys.filter { it.startsWith("$uri@") }.forEach { cache.remove(it) }

    suspend fun load(resolver: ContentResolver, uri: Uri, edge: Int): ImageBitmap? {
        cached(uri, edge)?.let { return it }
        return withContext(dispatcher) {
            runCatching { resolver.loadThumbnail(uri, Size(edge, edge), null).asImageBitmap() }.getOrNull()
                ?.also { cache.put("$uri@$edge", it) }
        }
    }
}

/** Place names for a day's photos, read from EXIF GPS and the platform geocoder. */
private object Places {
    private val names = HashMap<LocalDate, String?>()
    private val dispatcher = Dispatchers.IO.limitedParallelism(2)

    suspend fun name(context: Context, date: LocalDate, photos: List<GalleryPhoto>): String? {
        synchronized(names) { if (date in names) return names[date] }
        if (!Geocoder.isPresent() || ContextCompat.checkSelfPermission(context, Manifest.permission.ACCESS_MEDIA_LOCATION) !=
            PackageManager.PERMISSION_GRANTED) return null
        val place = withContext(dispatcher) {
            val resolver = context.contentResolver
            val location = photos.asSequence().take(6).firstNotNullOfOrNull { photo ->
                runCatching {
                    resolver.openInputStream(MediaStore.setRequireOriginal(photo.uri))?.use { ExifInterface(it).latLong }
                }.getOrNull()
            } ?: return@withContext null
            val address = suspendCancellableCoroutine<Address?> { continuation ->
                runCatching {
                    Geocoder(context, Locale.getDefault()).getFromLocation(location[0], location[1], 1,
                        object : Geocoder.GeocodeListener {
                            override fun onGeocode(addresses: MutableList<Address>) =
                                continuation.resume(addresses.firstOrNull())
                            override fun onError(message: String?) = continuation.resume(null)
                        })
                }.onFailure { continuation.resume(null) }
            } ?: return@withContext null
            listOfNotNull(address.countryName, address.locality ?: address.subAdminArea ?: address.adminArea)
                .distinct().joinToString(", ").ifBlank { null }
        }
        synchronized(names) { names[date] = place }
        return place
    }
}

private enum class HomeTab(val label: String) { Photos("Photos"), Edited("Edited") }

/** The home screen: the phone's photos by day, plus the photos edited here. */
@Composable
internal fun Gallery(recents: List<RecentEdit>, open: (Uri) -> Unit, resume: (RecentEdit) -> Unit, openPicker: () -> Unit) {
    val context = LocalContext.current
    val resolver = context.contentResolver
    var access by remember { mutableStateOf(context.mediaAccess()) }
    var photos by remember { mutableStateOf<List<GalleryPhoto>?>(null) }
    var tab by rememberSaveable { mutableStateOf(HomeTab.Photos) }
    val scope = rememberCoroutineScope()

    fun reload() {
        access = context.mediaAccess()
        if (access == MediaAccess.None) {
            photos = emptyList()
            return
        }
        scope.launch { photos = withContext(Dispatchers.IO) { resolver.loadGallery() } }
    }

    val permissions = rememberLauncherForActivityResult(RequestMultiplePermissions()) { reload() }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(lifecycle) {
        var asked = false
        lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            // Partial access can change in Settings or the system picker while we are away.
            reload()
            if (access == MediaAccess.None && !asked) {
                asked = true
                permissions.launch(mediaPermissions)
            }
        }
    }
    DisposableEffect(resolver) {
        val observer = object : ContentObserver(Handler(Looper.getMainLooper())) {
            override fun onChange(selfChange: Boolean) = reload()
        }
        resolver.registerContentObserver(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, true, observer)
        onDispose { resolver.unregisterContentObserver(observer) }
    }

    // The ids of the selected photos while selecting, or null when not selecting.
    var selection by rememberSaveable(stateSaver = selectionSaver) { mutableStateOf<Set<Long>?>(null) }
    LaunchedEffect(photos) {
        val loaded = photos ?: return@LaunchedEffect
        val ids = loaded.mapTo(HashSet()) { it.id }
        selection = selection?.filterTo(HashSet()) { it in ids }
    }
    BackHandler(enabled = selection != null) { selection = null }
    val deleter = rememberLauncherForActivityResult(StartIntentSenderForResult()) { result ->
        if (result.resultCode == Activity.RESULT_OK) selection = null
    }
    val chosen = selection?.let { ids -> photos.orEmpty().filter { it.id in ids } }.orEmpty()

    val edited = remember(recents) { recents.map { it.uri }.toSet() }
    val backdrop = rememberLayerBackdrop()
    val photosGrid = rememberLazyGridState()
    val editedGrid = rememberLazyGridState()
    val bottomInset = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()

    Box(Modifier.fillMaxSize().background(Color.Black)) {
        Box(Modifier.fillMaxSize().layerBackdrop(backdrop)) {
            when (tab) {
                HomeTab.Photos -> PhotoGrid(photos, access, edited, photosGrid, bottomInset, selection,
                    select = { selection = it }, open, allow = { permissions.launch(mediaPermissions) }, openPicker)
                HomeTab.Edited -> EditedGrid(recents, editedGrid, bottomInset, resume)
            }
        }
        // Keep the clock and battery readable over photos scrolling under the status bar.
        Box(Modifier.fillMaxWidth().height(WindowInsets.statusBars.asPaddingValues().calculateTopPadding() + 12.dp)
            .background(Brush.verticalGradient(listOf(Color.Black.copy(alpha = 0.85f), Color.Transparent))))
        CompositionLocalProvider(LocalGlassBackdrop provides backdrop) {
            val current = selection
            if (current != null) {
                SelectionBar(current.size, all = photos.orEmpty().size, cancel = { selection = null },
                    selectAll = { everything -> selection = if (everything) photos.orEmpty().mapTo(HashSet()) { it.id } else emptySet() })
                SelectionActions(enabled = chosen.isNotEmpty(), Modifier.align(Alignment.BottomCenter),
                    share = { context.sharePhotos(chosen) },
                    delete = {
                        val request = MediaStore.createDeleteRequest(resolver, chosen.map { it.uri })
                        deleter.launch(IntentSenderRequest.Builder(request.intentSender).build())
                    })
            } else {
                Row(Modifier.align(Alignment.BottomCenter).windowInsetsPadding(WindowInsets.navigationBars)
                    .padding(bottom = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                    Row(Modifier.height(60.dp).glassCapsule().padding(5.dp)) {
                        HomeTab.entries.forEach { entry ->
                            val selected = entry == tab
                            Box(Modifier.fillMaxHeight().width(96.dp).clip(CircleShape)
                                .background(if (selected) glassSelected else Color.Transparent)
                                .clickable { if (selected) scope.launch { entry.grid(photosGrid, editedGrid).animateScrollToItem(0) } else tab = entry },
                                contentAlignment = Alignment.Center) {
                                Text(entry.label, color = if (selected) ink else muted, fontWeight = FontWeight.SemiBold,
                                    style = MaterialTheme.typography.labelLarge)
                            }
                        }
                    }
                }
            }
        }
    }
}

private fun HomeTab.grid(photos: LazyGridState, edited: LazyGridState) = if (this == HomeTab.Photos) photos else edited

private val selectionSaver = Saver<Set<Long>?, LongArray>(save = { it?.toLongArray() }, restore = { it.toSet() })

/** Opens the system share sheet for [photos]; the receiving app gets read access to just these. */
private fun Context.sharePhotos(photos: List<GalleryPhoto>) {
    if (photos.isEmpty()) return
    val uris = ArrayList(photos.map { it.uri })
    val send = if (uris.size == 1) Intent(Intent.ACTION_SEND).putExtra(Intent.EXTRA_STREAM, uris[0])
    else Intent(Intent.ACTION_SEND_MULTIPLE).putParcelableArrayListExtra(Intent.EXTRA_STREAM, uris)
    send.type = photos.map { it.mime }.distinct().singleOrNull() ?: "image/*"
    send.clipData = ClipData.newRawUri(null, uris[0]).apply { uris.drop(1).forEach { addItem(ClipData.Item(it)) } }
    send.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    // A few thousand links can exceed what one intent may carry across processes.
    runCatching { startActivity(Intent.createChooser(send, null)) }
        .onFailure { Toast.makeText(this, "Too many photos to share at once", Toast.LENGTH_SHORT).show() }
}

/** The top of the screen while selecting: cancel, the count, and select or deselect everything. */
@Composable
private fun BoxScope.SelectionBar(count: Int, all: Int, cancel: () -> Unit, selectAll: (Boolean) -> Unit) {
    Row(Modifier.align(Alignment.TopCenter).fillMaxWidth().windowInsetsPadding(WindowInsets.statusBars)
        .padding(horizontal = 12.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        GlassIconButton("Cancel", EditorSymbol.Close, action = cancel)
        Text(if (count == 0) "Select photos" else "$count selected", Modifier.weight(1f).padding(horizontal = 8.dp)
            .glassCapsule().padding(horizontal = 16.dp, vertical = 10.dp), color = ink, fontWeight = FontWeight.SemiBold,
            style = MaterialTheme.typography.labelLarge, textAlign = TextAlign.Center, maxLines = 1)
        val everything = count < all || all == 0
        GlassButton(if (everything) "Select all" else "Deselect all", enabled = all > 0) { selectAll(everything) }
    }
}

/** The bottom bar while selecting: Share and Delete for the selected photos. */
@Composable
private fun SelectionActions(enabled: Boolean, modifier: Modifier, share: () -> Unit, delete: () -> Unit) {
    Row(modifier.windowInsetsPadding(WindowInsets.navigationBars).padding(bottom = 12.dp)
        .height(60.dp).glassCapsule().padding(5.dp)) {
        listOf(Triple("Share", EditorSymbol.Share, share), Triple("Delete", EditorSymbol.Delete, delete)).forEach { (label, symbol, action) ->
            val color = if (enabled) ink else muted.copy(alpha = 0.55f)
            Column(Modifier.fillMaxHeight().width(96.dp).clip(CircleShape)
                .clickable(enabled = enabled, role = Role.Button, onClick = action),
                horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center) {
                Glyph(symbol, color, Modifier.size(20.dp))
                Text(label, color = color, fontSize = 11.sp, lineHeight = 14.sp, fontWeight = FontWeight.SemiBold)
            }
        }
    }
}

/** The round mark on a selectable photo or day: a white ring, filled with a check once selected. */
@Composable
private fun SelectMark(selected: Boolean, modifier: Modifier = Modifier) {
    Box(modifier.size(22.dp).clip(CircleShape)
        .background(if (selected) accent else Color.Black.copy(alpha = 0.2f))
        .border(1.5.dp, if (selected) accent else Color.White.copy(alpha = 0.9f), CircleShape),
        contentAlignment = Alignment.Center) {
        if (selected) Glyph(EditorSymbol.Check, onAccent, Modifier.size(15.dp))
    }
}

private const val columns = 4
private val gap = 2.dp

@Composable
private fun HomeTitle(title: String) {
    Text(title, Modifier.windowInsetsPadding(WindowInsets.statusBars).padding(start = 20.dp, top = 56.dp, bottom = 16.dp),
        fontSize = 38.sp, lineHeight = 44.sp, color = ink)
}

@Composable
private fun PhotoGrid(
    photos: List<GalleryPhoto>?, access: MediaAccess, edited: Set<String>, state: LazyGridState, bottomInset: Dp,
    selection: Set<Long>?, select: (Set<Long>?) -> Unit, open: (Uri) -> Unit, allow: () -> Unit, openPicker: () -> Unit,
) {
    val items = remember(photos) { photos?.let(::groupByDay) ?: emptyList() }
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val edge = with(LocalDensity.current) { (maxWidth / columns).roundToPx() }
        val dragSelect = Modifier.dragToSelect(state, photos.orEmpty(), selection, select)
        LazyVerticalGrid(GridCells.Fixed(columns), Modifier.fillMaxSize().then(dragSelect), state,
            contentPadding = PaddingValues(bottom = bottomInset + 96.dp),
            horizontalArrangement = Arrangement.spacedBy(gap), verticalArrangement = Arrangement.spacedBy(gap)) {
            item(key = "title", span = { GridItemSpan(maxLineSpan) }, contentType = "title") { HomeTitle("Photos") }
            if (access != MediaAccess.Full) {
                item(key = "access", span = { GridItemSpan(maxLineSpan) }, contentType = "access") {
                    AccessNotice(access, allow, openPicker)
                }
            }
            if (photos != null && photos.isEmpty() && access != MediaAccess.None) {
                item(key = "empty", span = { GridItemSpan(maxLineSpan) }) {
                    Text("No photos on this phone yet.", Modifier.padding(20.dp), color = muted)
                }
            }
            items(items, key = { item ->
                when (item) {
                    is GalleryItem.Day -> "day-${item.date}"
                    is GalleryItem.Photo -> item.photo.id
                }
            }, span = { item -> GridItemSpan(if (item is GalleryItem.Day) maxLineSpan else 1) }, contentType = { it::class }) { item ->
                when (item) {
                    is GalleryItem.Day -> {
                        val dayIds = remember(item) { item.photos.map { it.id } }
                        val whole = selection?.let { chosen -> dayIds.all { it in chosen } }
                        DayHeader(item, whole) {
                            val chosen = selection.orEmpty()
                            select(if (whole == true) chosen - dayIds.toSet() else chosen + dayIds)
                        }
                    }
                    is GalleryItem.Photo -> {
                        val id = item.photo.id
                        Thumbnail(item.photo.uri, edge, item.photo.uri.toString() in edited, selection?.let { id in it }) {
                            val chosen = selection
                            if (chosen == null) open(item.photo.uri) else select(if (id in chosen) chosen - id else chosen + id)
                        }
                    }
                }
            }
        }
        FastScroller(state, items, Modifier.align(Alignment.TopEnd))
    }
}

@Composable
// [whole] is null when not selecting, else whether every photo of the day is selected; tapping the
// header while selecting selects the whole day, or clears it when it is already whole.
private fun DayHeader(day: GalleryItem.Day, whole: Boolean?, toggle: () -> Unit) {
    val context = LocalContext.current
    val place by produceState(null as String?, day.date) { value = Places.name(context, day.date, day.photos) }
    val selectable = if (whole == null) Modifier else Modifier.toggleable(whole, role = Role.Checkbox) { toggle() }
    Row(Modifier.fillMaxWidth().then(selectable).padding(start = 20.dp, end = 14.dp, top = 22.dp, bottom = 12.dp)
        .heightIn(min = 22.dp),
        verticalAlignment = Alignment.CenterVertically) {
        Text(dayLabel(day.date), color = ink, fontWeight = FontWeight.SemiBold, fontSize = 17.sp)
        place?.let {
            Text("|", Modifier.padding(horizontal = 10.dp), color = muted, fontSize = 15.sp)
            Text(it, Modifier.weight(1f, fill = false), color = ink, fontWeight = FontWeight.SemiBold, fontSize = 17.sp,
                maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        if (whole != null) {
            Spacer(Modifier.weight(1f))
            SelectMark(whole, Modifier.padding(start = 12.dp))
        }
    }
}

// [selected] is null when not selecting.
@Composable
private fun Thumbnail(uri: Uri, edge: Int, edited: Boolean, selected: Boolean? = null, onClick: () -> Unit) {
    val resolver = LocalContext.current.contentResolver
    val bitmap by produceState(Thumbnails.cached(uri, edge), uri, edge) {
        if (value == null) value = Thumbnails.load(resolver, uri, edge)
    }
    val tap = if (selected == null) Modifier.clickable(onClick = onClick)
    else Modifier.toggleable(selected, role = Role.Checkbox) { onClick() }
    Box(Modifier.fillMaxWidth().aspectRatio(1f).background(panelColor).then(tap)) {
        bitmap?.let { Image(it, contentDescription = null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop) }
        when {
            selected != null -> {
                if (selected) Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.3f)))
                SelectMark(selected, Modifier.align(Alignment.TopEnd).padding(6.dp))
            }
            edited -> Box(Modifier.align(Alignment.TopEnd).padding(6.dp).size(8.dp).background(Color.White, CircleShape))
        }
    }
}

/**
 * Long-press a photo to select it, then drag to select every photo between it and the finger, as in the
 * phone's own gallery. Starting on a selected photo deselects instead. Dragging near the top or bottom
 * edge scrolls. The long press and each photo added or removed give a light system haptic.
 */
@Composable
private fun Modifier.dragToSelect(
    state: LazyGridState, photos: List<GalleryPhoto>, selection: Set<Long>?, select: (Set<Long>?) -> Unit,
): Modifier {
    val view = LocalView.current
    val latestPhotos by rememberUpdatedState(photos)
    val latestSelection by rememberUpdatedState(selection)
    val latestSelect by rememberUpdatedState(select)
    val positions = remember(photos) { photos.withIndex().associate { (index, photo) -> photo.id to index } }
    val latestPositions by rememberUpdatedState(positions)
    val drag = remember { DragSelection() }
    val density = LocalDensity.current
    val edgeTop = with(density) { (WindowInsets.statusBars.asPaddingValues().calculateTopPadding() + 64.dp).toPx() }
    val edgeBottom = with(density) { (WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding() + 96.dp).toPx() }
    val maxSpeed = with(density) { 18.dp.toPx() }

    // Each photo's cell reaches halfway into the gaps around it, so a finger between two photos still hits one.
    val slack = with(density) { gap.toPx() } / 2 + 1
    fun photoAt(point: Offset): Int? = state.layoutInfo.visibleItemsInfo.firstOrNull { item ->
        item.key is Long && point.x >= item.offset.x - slack && point.x < item.offset.x + item.size.width + slack &&
            point.y >= item.offset.y - slack && point.y < item.offset.y + item.size.height + slack
    }?.let { latestPositions[it.key as Long] }

    fun extend(point: Offset) {
        val index = photoAt(point) ?: return
        if (index == drag.current) return
        drag.current = index
        val range = latestPhotos.subList(minOf(drag.anchor, index), maxOf(drag.anchor, index) + 1).map { it.id }
        val next = if (drag.adding) drag.base + range else drag.base - range.toSet()
        if (next != latestSelection) {
            view.performHapticFeedback(HapticFeedbackConstants.SEGMENT_FREQUENT_TICK)
            latestSelect(next)
        }
    }

    LaunchedEffect(drag.speed) {
        val speed = drag.speed
        if (speed == 0f) return@LaunchedEffect
        while (true) {
            withFrameNanos { }
            state.scrollBy(speed)
            extend(drag.point)
        }
    }

    return pointerInput(state) {
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false)
            val press = awaitLongPressOrCancellation(down.id) ?: return@awaitEachGesture
            val index = photoAt(press.position) ?: return@awaitEachGesture
            val id = latestPhotos[index].id
            val base = latestSelection.orEmpty()
            drag.anchor = index
            drag.current = index
            drag.base = base
            drag.adding = id !in base
            drag.point = press.position
            view.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
            latestSelect(if (drag.adding) base + id else base - id)
            // Take the rest of the gesture before the grid sees it: no scrolling, and no tap on release.
            while (true) {
                val event = awaitPointerEvent(PointerEventPass.Initial)
                val change = event.changes.firstOrNull { it.id == press.id } ?: break
                change.consume()
                if (!change.pressed) break
                drag.point = change.position
                drag.speed = when {
                    change.position.y < edgeTop -> -maxSpeed * ((edgeTop - change.position.y) / edgeTop).coerceIn(0.2f, 1f)
                    change.position.y > size.height - edgeBottom ->
                        maxSpeed * ((change.position.y - (size.height - edgeBottom)) / edgeBottom).coerceIn(0.2f, 1f)
                    else -> 0f
                }
                extend(change.position)
            }
            drag.speed = 0f
        }
    }
}

private class DragSelection {
    var anchor = 0
    var current = 0
    var base: Set<Long> = emptySet()
    var adding = true
    var point = Offset.Zero
    var speed by mutableFloatStateOf(0f)
}

@Composable
private fun AccessNotice(access: MediaAccess, allow: () -> Unit, openPicker: () -> Unit) {
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp).clip(RoundedCornerShape(18.dp))
        .background(panelColor).padding(16.dp)) {
        Text(if (access == MediaAccess.Partial) "Showing the photos you allowed." else "Allow photo access to browse your gallery here.",
            style = MaterialTheme.typography.bodyLarge)
        Row(Modifier.padding(top = 10.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(onClick = allow) { Text(if (access == MediaAccess.Partial) "Choose more" else "Allow access") }
            TextButton(onClick = openPicker) { Text("Open one photo") }
        }
    }
}

/** A thumb on the right edge, shown while scrolling, that jumps through months of photos. */
@Composable
private fun FastScroller(state: LazyGridState, items: List<GalleryItem>, modifier: Modifier) {
    if (items.size < 200) return
    val scope = rememberCoroutineScope()
    var dragging by remember { mutableStateOf(false) }
    var shown by remember { mutableStateOf(false) }
    val scrolling = state.isScrollInProgress
    LaunchedEffect(scrolling, dragging) {
        if (scrolling || dragging) shown = true else { delay(1500); shown = false }
    }
    if (!shown) return
    val fraction by remember(items) {
        derivedStateOf {
            val total = state.layoutInfo.totalItemsCount
            if (total <= 1) 0f else (state.firstVisibleItemIndex.toFloat() / (total - 1)).coerceIn(0f, 1f)
        }
    }
    var height by remember { mutableIntStateOf(0) }
    val thumb = 48.dp
    val thumbPx = with(LocalDensity.current) { thumb.toPx() }
    val top = WindowInsets.statusBars.asPaddingValues().calculateTopPadding() + 8.dp
    val bottom = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding() + 96.dp
    Box(modifier.fillMaxHeight().padding(top = top, bottom = bottom).onSizeChanged { height = it.height }) {
        val offset = ((height - thumbPx) * fraction).roundToInt()
        Row(Modifier.align(Alignment.TopEnd).offset { IntOffset(0, offset) }, verticalAlignment = Alignment.CenterVertically) {
            if (dragging) {
                val day = items.getOrNull((state.firstVisibleItemIndex - 1).coerceAtLeast(0))?.let { item ->
                    when (item) {
                        is GalleryItem.Day -> item.date
                        is GalleryItem.Photo -> Instant.ofEpochMilli(item.photo.taken).atZone(ZoneId.systemDefault()).toLocalDate()
                    }
                }
                if (day != null) {
                    Text(otherYear.format(day), Modifier.padding(end = 10.dp).background(controlColor, CircleShape)
                        .padding(horizontal = 12.dp, vertical = 6.dp), color = ink, style = MaterialTheme.typography.labelLarge)
                }
            }
            Box(Modifier.padding(end = 4.dp).size(width = 8.dp, height = thumb).background(Color.White.copy(alpha = 0.75f), CircleShape))
        }
        // Only this narrow strip takes touches, so the rest of the grid keeps scrolling normally.
        Box(Modifier.align(Alignment.TopEnd).fillMaxHeight().width(36.dp).pointerInput(items) {
            fun jump(y: Float) {
                val travel = (size.height - thumbPx).coerceAtLeast(1f)
                val target = ((y - thumbPx / 2) / travel).coerceIn(0f, 1f)
                val index = (target * (state.layoutInfo.totalItemsCount - 1)).roundToInt()
                scope.launch { state.scrollToItem(index) }
            }
            detectVerticalDragGestures(
                onDragStart = { dragging = true; jump(it.y) },
                onDragEnd = { dragging = false }, onDragCancel = { dragging = false },
            ) { change, _ -> change.consume(); jump(change.position.y) }
        })
    }
}

@Composable
private fun EditedGrid(recents: List<RecentEdit>, state: LazyGridState, bottomInset: Dp, resume: (RecentEdit) -> Unit) {
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val edge = with(LocalDensity.current) { (maxWidth / columns).roundToPx() }
        LazyVerticalGrid(GridCells.Fixed(columns), Modifier.fillMaxSize(), state,
            contentPadding = PaddingValues(bottom = bottomInset + 96.dp),
            horizontalArrangement = Arrangement.spacedBy(gap), verticalArrangement = Arrangement.spacedBy(gap)) {
            item(key = "title", span = { GridItemSpan(maxLineSpan) }) { HomeTitle("Edited") }
            if (recents.isEmpty()) {
                item(span = { GridItemSpan(maxLineSpan) }) {
                    Text("Photos you edit appear here.", Modifier.padding(horizontal = 20.dp), color = muted)
                }
            }
            items(recents, key = { it.uri }) { entry ->
                Thumbnail(Uri.parse(entry.uri), edge, edited = false) { resume(entry) }
            }
        }
    }
}
