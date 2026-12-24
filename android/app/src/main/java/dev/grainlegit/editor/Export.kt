package dev.grainlegit.editor

import android.content.ContentResolver
import android.content.ContentValues
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.graphics.Rect
import android.os.Environment
import android.provider.MediaStore
import android.util.Log
import androidx.compose.ui.unit.IntSize
import androidx.exifinterface.media.ExifInterface
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import java.io.File
import java.io.InputStream
import java.time.Instant
import java.time.LocalDateTime
import java.time.ZoneId
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import java.util.Locale
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.roundToInt

internal fun Photo.outputTile(
    resolver: ContentResolver, layout: GeometryLayout, output: Rect, retouches: List<Retouch>,
    reader: PhotoRegions? = null,
): SourceTile {
    val region = layout.sourceRegion(output)
    val source = region?.let { reader?.decode(it) ?: decodeDetail(resolver, it) }
    return SourceTile.build(source, region ?: Rect(), output, IntSize(output.width(), output.height()),
        ownsBitmap = true, retouches = retouches, outputToSource = layout.outputToSource(), photo = this)
}

/**
 * Asks [savePhoto] to overwrite [uri] instead of adding a photo. The app needs write access to it first.
 * [done] is set once the file holds the new photo, even if the export is cancelled right after.
 */
internal class PhotoReplacement(val uri: Uri) {
    val done = AtomicBoolean()
}

/** Renders the edit at full size and saves it as a new JPEG, or over the photo named by [replacement]. */
internal suspend fun savePhoto(
    context: Context,
    renderer: Renderer,
    photo: Photo,
    layout: GeometryLayout,
    seed: Long,
    edit: NativeEdit,
    retouches: List<Retouch>,
    cancelled: AtomicBoolean,
    replacement: PhotoReplacement? = null,
    progress: (Float) -> Unit,
): Uri = withContext(Dispatchers.IO) {
    val resolver = context.contentResolver
    val size = layout.output
    require(size.width <= 65535 && size.height <= 65535) { "JPEG dimensions exceed 65535 pixels" }
    val edge = max(size.width, size.height)
    val padding = NativeRenderer.padding(edit.packed, size.width, size.height)
    val rows = File.createTempFile("grainlegit-", ".rgb", context.cacheDir)
    try {
        val jpeg = File.createTempFile("grainlegit-", ".jpg", context.cacheDir)
        try {
            rows.outputStream().buffered().use { out ->
                photo.openRegions(resolver).use { reader ->
                    // Store one stripe of final RGB rows in RAM and discard each GPU tile after use.
                    val stripeHeight = (12_000_000 / (size.width * 3)).coerceIn(1, 384)
                    for (y in 0 until size.height step stripeHeight) {
                        val bottom = (y + stripeHeight).coerceAtMost(size.height)
                        val stripe = ByteArray(size.width * (bottom - y) * 3)
                        for (x in 0 until size.width step 1024) {
                            ensureActive()
                            val inside = Rect(x, y, (x + 1024).coerceAtMost(size.width), bottom)
                            val outer = inside.copyExpanded(size, padding)
                            val tile = photo.outputTile(resolver, layout, outer, retouches, reader)
                            val rgb = renderer.exportTile(tile, outer, inside, size, seed, edit)
                            val rowBytes = inside.width() * 3
                            for (row in 0 until inside.height()) {
                                rgb.copyInto(stripe, (row * size.width + x) * 3, row * rowBytes, (row + 1) * rowBytes)
                            }
                        }
                        out.write(stripe)
                        progress(0.93f * bottom / size.height)
                    }
                }
            }

            ensureActive()
            NativeRenderer.encodeJpeg(rows.absolutePath, jpeg.absolutePath, size.width, size.height, cancelled)
            ensureActive()
            if (replacement != null) {
                copyCaptureDetails(resolver, replacement.uri, jpeg)
                writeBakedGrain(jpeg, edit, seed, edge)
                ensureActive()
                // Stopping halfway would leave a broken photo.
                withContext(NonCancellable) {
                    replacePhoto(context, replacement.uri, jpeg)
                    replacement.done.set(true)
                }
                progress(1f)
                return@withContext replacement.uri
            }
            writeBakedGrain(jpeg, edit, seed, edge)
            val values = ContentValues().apply {
                put(MediaStore.Images.Media.DISPLAY_NAME, "Grainlegit_${System.currentTimeMillis()}.jpg")
                put(MediaStore.Images.Media.MIME_TYPE, "image/jpeg")
                put(MediaStore.Images.Media.RELATIVE_PATH, "${Environment.DIRECTORY_PICTURES}/Grainlegit")
                put(MediaStore.Images.Media.IS_PENDING, 1)
            }
            val uri = checkNotNull(resolver.insert(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, values)) {
                "Android could not create the exported photo"
            }
            var published = false
            try {
                checkNotNull(resolver.openOutputStream(uri)).use { out ->
                    jpeg.inputStream().use { input ->
                        val buffer = ByteArray(64 * 1024)
                        while (true) {
                            ensureActive()
                            val count = input.read(buffer)
                            if (count == -1) break
                            out.write(buffer, 0, count)
                        }
                    }
                }
                ensureActive()
                val updated = resolver.update(
                    uri, ContentValues().apply { put(MediaStore.Images.Media.IS_PENDING, 0) }, null, null,
                )
                check(updated == 1) { "Android could not publish the exported photo" }
                published = true
                progress(1f)
                uri
            } finally {
                if (!published) resolver.delete(uri, null, null)
            }
        } finally {
            jpeg.delete()
        }
    } finally {
        rows.delete()
    }
}

/** Whether [this] names an image in MediaStore, which the app can ask to change or delete. */
internal fun Uri.isMediaImage() =
    authority == MediaStore.AUTHORITY && pathSegments.size == 4 && pathSegments[1] == "images"

/** Opens a photo with its location, which Android otherwise strips, when the app may read it. */
private fun ContentResolver.openOriginal(uri: Uri): InputStream = checkNotNull(
    runCatching { openInputStream(MediaStore.setRequireOriginal(uri)) }.getOrNull() ?: openInputStream(uri),
) { "Android could not open the original photo" }

/** Overwrites [uri] with [jpeg], putting the original back if that fails. */
private fun replacePhoto(context: Context, uri: Uri, jpeg: File) {
    val resolver = context.contentResolver
    val (name, mime) = checkNotNull(resolver.query(uri,
        arrayOf(MediaStore.Images.Media.DISPLAY_NAME, MediaStore.Images.Media.MIME_TYPE), null, null, null)?.use {
        if (it.moveToFirst()) it.getString(0) to it.getString(1) else null
    }) { "The original photo is gone" }

    fun rename(to: String, type: String?) = check(resolver.update(uri, ContentValues().apply {
        put(MediaStore.Images.Media.DISPLAY_NAME, to)
        put(MediaStore.Images.Media.MIME_TYPE, type)
    }, null, null) == 1) { "Android could not rename the original photo" }
    fun write(file: File) = checkNotNull(resolver.openOutputStream(uri, "wt")) { "Android could not open the original photo" }
        .use { out -> file.inputStream().use { it.copyTo(out) } }

    val backup = File.createTempFile("grainlegit-", ".original", context.cacheDir)
    // Kept only if the original could not be put back, as it is then the last good copy.
    var keepBackup = false
    try {
        resolver.openOriginal(uri).use { input -> backup.outputStream().use { input.copyTo(it) } }
        // A HEIF photo becomes a JPEG, so its extension has to follow.
        val renamed = mime != "image/jpeg"
        if (renamed) rename("${name.substringBeforeLast('.')}.jpg", "image/jpeg")
        try {
            write(jpeg)
        } catch (error: Exception) {
            try {
                write(backup)
                if (renamed) rename(name, mime)
            } catch (restore: Exception) {
                keepBackup = true
                Log.e("Grainlegit", "Could not restore the original, kept it at $backup", restore)
            }
            throw error
        }
    } finally {
        if (!keepBackup) backup.delete()
    }
}

// What the camera recorded about the shot. Size, orientation and colour describe the old file and are left out.
private val captureTags = listOf(
    ExifInterface.TAG_DATETIME, ExifInterface.TAG_DATETIME_ORIGINAL, ExifInterface.TAG_DATETIME_DIGITIZED,
    ExifInterface.TAG_OFFSET_TIME, ExifInterface.TAG_OFFSET_TIME_ORIGINAL, ExifInterface.TAG_OFFSET_TIME_DIGITIZED,
    ExifInterface.TAG_SUBSEC_TIME, ExifInterface.TAG_SUBSEC_TIME_ORIGINAL, ExifInterface.TAG_SUBSEC_TIME_DIGITIZED,
    ExifInterface.TAG_MAKE, ExifInterface.TAG_MODEL, ExifInterface.TAG_LENS_MAKE, ExifInterface.TAG_LENS_MODEL,
    ExifInterface.TAG_ARTIST, ExifInterface.TAG_COPYRIGHT, ExifInterface.TAG_IMAGE_DESCRIPTION,
    ExifInterface.TAG_EXPOSURE_TIME, ExifInterface.TAG_F_NUMBER, ExifInterface.TAG_PHOTOGRAPHIC_SENSITIVITY,
    ExifInterface.TAG_EXPOSURE_BIAS_VALUE, ExifInterface.TAG_EXPOSURE_PROGRAM, ExifInterface.TAG_METERING_MODE,
    ExifInterface.TAG_FLASH, ExifInterface.TAG_FOCAL_LENGTH, ExifInterface.TAG_FOCAL_LENGTH_IN_35MM_FILM,
    ExifInterface.TAG_WHITE_BALANCE,
    ExifInterface.TAG_GPS_LATITUDE, ExifInterface.TAG_GPS_LATITUDE_REF, ExifInterface.TAG_GPS_LONGITUDE,
    ExifInterface.TAG_GPS_LONGITUDE_REF, ExifInterface.TAG_GPS_ALTITUDE, ExifInterface.TAG_GPS_ALTITUDE_REF,
    ExifInterface.TAG_GPS_DATESTAMP, ExifInterface.TAG_GPS_TIMESTAMP,
)

private val exifDate = DateTimeFormatter.ofPattern("yyyy:MM:dd HH:mm:ss", Locale.ROOT)

/**
 * Android guesses the time zone of an EXIF date without one from the file's age, so rewriting the file would
 * move the photo in the gallery. Record the zone that gives the date the gallery shows now.
 */
private fun keepDate(resolver: ContentResolver, from: Uri, target: ExifInterface) {
    val shown = resolver.query(from, arrayOf(MediaStore.Images.Media.DATE_TAKEN, MediaStore.Images.Media.DATE_MODIFIED),
        null, null, null)?.use {
        if (it.moveToFirst()) Instant.ofEpochMilli(if (it.isNull(0)) it.getLong(1) * 1000 else it.getLong(0)) else null
    } ?: return
    val recorded = target.getAttribute(ExifInterface.TAG_DATETIME_ORIGINAL)
    val local = if (recorded == null) shown.atZone(ZoneId.systemDefault()).toLocalDateTime()
    else runCatching { LocalDateTime.parse(recorded, exifDate) }.getOrNull() ?: return
    val minutes = ((local.toEpochSecond(ZoneOffset.UTC) - shown.epochSecond) / 60.0).roundToInt()
    if (abs(minutes) > 18 * 60) return
    if (recorded == null) target.setAttribute(ExifInterface.TAG_DATETIME_ORIGINAL, exifDate.format(local))
    target.setAttribute(ExifInterface.TAG_OFFSET_TIME_ORIGINAL,
        "%s%02d:%02d".format(Locale.ROOT, if (minutes < 0) "-" else "+", abs(minutes) / 60, abs(minutes) % 60))
}

/** Copies the date, place and camera settings of [from], so a replaced photo keeps its spot in the gallery. */
private fun copyCaptureDetails(resolver: ContentResolver, from: Uri, jpeg: File) {
    val source = resolver.openOriginal(from).use { ExifInterface(it) }
    val target = ExifInterface(jpeg.absolutePath)
    captureTags.forEach { tag -> source.getAttribute(tag)?.let { target.setAttribute(tag, it) } }
    if (source.getAttribute(ExifInterface.TAG_OFFSET_TIME_ORIGINAL) == null) keepDate(resolver, from, target)
    target.saveAttributes()
}

/** Opens the system share sheet for a photo this app saved. */
internal fun Context.sharePhoto(uri: Uri) {
    val send = Intent(Intent.ACTION_SEND).apply {
        type = "image/jpeg"
        putExtra(Intent.EXTRA_STREAM, uri)
        clipData = ClipData.newRawUri(null, uri)
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    }
    startActivity(Intent.createChooser(send, null))
}
