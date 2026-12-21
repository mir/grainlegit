package dev.grainlegit.editor

import android.content.ContentResolver
import android.content.SharedPreferences
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.net.Uri
import android.provider.OpenableColumns
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.content.edit
import androidx.core.net.toUri
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.FileNotFoundException
import kotlin.math.max
import kotlin.math.roundToInt

internal data class RecentEdit(val uri: String, val title: String, val seed: Long, val edit: Edit)

internal fun loadRecentEdits(preferences: SharedPreferences): List<RecentEdit> {
    val stored = preferences.getString("recent-edits", null)
    if (stored != null) {
        val entries = runCatching { JSONArray(stored) }.getOrNull() ?: return emptyList()
        return List(entries.length()) { entries.optJSONObject(it) }.mapNotNull { entry ->
            runCatching {
                checkNotNull(entry)
                RecentEdit(entry.getString("uri"), entry.getString("title"), entry.getLong("seed"),
                    Edit.restore(entry.getString("edit")))
            }.getOrNull()
        }
    }
    val uri = preferences.getString("photo", null) ?: return emptyList()
    val recipe = preferences.getString("recipe", null) ?: return emptyList()
    return runCatching {
        listOf(RecentEdit(uri, "Photo", preferences.getLong("seed", 0L), Edit.restore(recipe)))
    }.getOrDefault(emptyList())
}

internal fun saveRecentEdits(preferences: SharedPreferences, entries: List<RecentEdit>) {
    val encoded = JSONArray()
    entries.forEach {
        encoded.put(JSONObject().put("uri", it.uri).put("title", it.title)
            .put("seed", it.seed).put("edit", it.edit.savedSettings()))
    }
    preferences.edit { putString("recent-edits", encoded.toString()) }
}

internal fun ContentResolver.photoMissing(uri: String): Boolean = try {
    openAssetFileDescriptor(uri.toUri(), "r")?.close() == null
} catch (_: FileNotFoundException) {
    true
} catch (_: SecurityException) {
    true
} catch (_: Exception) {
    false
}

internal fun ContentResolver.photoTitle(uri: Uri): String = runCatching {
    query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
        if (cursor.moveToFirst()) cursor.getString(0)?.substringBeforeLast('.') else null
    }
}.getOrNull()?.takeIf { it.isNotBlank() }?.let { name ->
    if (name.all(Char::isDigit)) "Photo $name" else name
} ?: "Photo"
