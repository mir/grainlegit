package dev.grainlegit.editor

import androidx.compose.animation.core.Animatable
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.animation.core.spring
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectable
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.util.lerp
import com.kyant.backdrop.Backdrop
import com.kyant.backdrop.backdrops.emptyBackdrop
import com.kyant.backdrop.backdrops.layerBackdrop
import com.kyant.backdrop.backdrops.rememberCombinedBackdrop
import com.kyant.backdrop.backdrops.rememberLayerBackdrop
import com.kyant.backdrop.drawBackdrop
import com.kyant.backdrop.effects.blur
import com.kyant.backdrop.effects.lens
import com.kyant.backdrop.effects.vibrancy
import com.kyant.backdrop.highlight.Highlight
import com.kyant.backdrop.shadow.InnerShadow
import com.kyant.backdrop.shadow.Shadow
import com.kyant.shapes.Capsule
import com.kyant.shapes.RoundedRectangle
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import kotlin.math.abs
import kotlin.math.roundToInt

// The photo preview, recorded so floating controls can refract it.
internal val LocalGlassBackdrop = staticCompositionLocalOf<Backdrop> { emptyBackdrop() }

// Dark enough that white labels stay readable over bright photos.
internal val glassTint = Color(0xFF121212).copy(alpha = 0.42f)

// A frosted surface with refracting edges. Content is clipped to [shape]. Small controls pass a
// shallower [lensHeight] so the refraction stays at their rim.
@Composable
internal fun Modifier.glass(
    shape: Shape, tint: Color = glassTint, blurRadius: Dp = 12.dp, lensHeight: Dp = 16.dp, lensAmount: Dp = 28.dp,
): Modifier {
    val backdrop = LocalGlassBackdrop.current
    return drawBackdrop(
        backdrop = backdrop,
        shape = { shape },
        effects = {
            vibrancy()
            blur(blurRadius.toPx())
            lens(lensHeight.toPx(), lensAmount.toPx())
        },
        onDrawSurface = { drawRect(tint) },
    ).clip(shape)
}

// A frosted panel with refracting edges. Content is clipped to the panel shape.
@Composable
internal fun Modifier.glassPanel(cornerRadius: Dp = 26.dp): Modifier =
    glass(remember(cornerRadius) { RoundedRectangle(cornerRadius) })

// A glass capsule for top bar controls; [Modifier.glass] tuned for small shapes.
@Composable
internal fun Modifier.glassCapsule(tint: Color = glassTint): Modifier =
    glass(remember { Capsule() }, tint, blurRadius = 8.dp, lensHeight = 8.dp, lensAmount = 16.dp)

// Fills inside a glass surface: lines, wells and resting or selected controls.
internal val glassDivider = Color.White.copy(alpha = 0.12f)
internal val glassWell = Color.White.copy(alpha = 0.07f)
internal val glassSelected = Color.White.copy(alpha = 0.2f)

// The floating panel docked above the bottom edge; every tool's controls sit in one.
@Composable
internal fun GlassDock(
    modifier: Modifier = Modifier, contentPadding: PaddingValues = PaddingValues(horizontal = 14.dp, vertical = 8.dp),
    content: @Composable ColumnScope.() -> Unit,
) {
    Column(Modifier.fillMaxWidth().padding(horizontal = 12.dp).padding(bottom = 8.dp).then(modifier)
        .glassPanel().padding(contentPadding), content = content)
}

private val glassControlHeight = 40.dp

// A round glass button for the top bar. A [prominent] button is frosted white, for the screen's main action.
@Composable
internal fun GlassIconButton(
    label: String, symbol: EditorSymbol, enabled: Boolean = true, selected: Boolean = false, prominent: Boolean = false,
    action: () -> Unit,
) {
    val tint = when {
        prominent && enabled -> glassProminentTint
        selected -> glassSelectedTint
        else -> glassTint
    }
    Box(Modifier.minimumInteractiveComponentSize().size(glassControlHeight)
        .glassCapsule(tint)
        .clickable(enabled = enabled, role = Role.Button, onClick = action)
        .semantics { contentDescription = label }, contentAlignment = Alignment.Center) {
        Glyph(symbol, if (!enabled) muted.copy(alpha = 0.55f) else if (prominent) onAccent else ink)
    }
}

// Several glass buttons sharing one capsule, like Undo and Redo.
@Composable
internal fun GlassButtonGroup(content: @Composable RowScope.() -> Unit) {
    Row(Modifier.padding(4.dp).height(glassControlHeight).glassCapsule(), verticalAlignment = Alignment.CenterVertically,
        content = content)
}

// One button inside a [GlassButtonGroup].
@Composable
internal fun RowScope.GlassGroupButton(label: String, symbol: EditorSymbol, enabled: Boolean = true, action: () -> Unit) {
    Box(Modifier.fillMaxHeight().width(46.dp).clickable(enabled = enabled, role = Role.Button, onClick = action)
        .semantics { contentDescription = label }, contentAlignment = Alignment.Center) {
        Glyph(symbol, if (enabled) ink else muted.copy(alpha = 0.55f))
    }
}

// A glass capsule with a text label. A [prominent] button is frosted white, for the screen's main action.
@Composable
internal fun GlassButton(text: String, enabled: Boolean = true, prominent: Boolean = false, onClick: () -> Unit) {
    val tint = if (prominent && enabled) glassProminentTint else glassTint
    val color = when {
        !enabled -> muted.copy(alpha = 0.55f)
        prominent -> onAccent
        else -> ink
    }
    Box(Modifier.padding(4.dp).height(glassControlHeight).glassCapsule(tint)
        .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
        .padding(horizontal = 18.dp), contentAlignment = Alignment.Center) {
        Text(text, color = color, style = MaterialTheme.typography.labelLarge, fontWeight = FontWeight.SemiBold, maxLines = 1)
    }
}

private val glassProminentTint = Color.White.copy(alpha = 0.86f)
private val glassSelectedTint = Color(0xFF5A5A5A).copy(alpha = 0.6f)
private val scrim = Color.Black.copy(alpha = 0.35f)

// A glass bottom sheet drawn in the editor's own layer, so it refracts the photo; a
// ModalBottomSheet opens in a separate window the photo backdrop cannot reach. Drag it down, tap
// outside or press back to dismiss.
@Composable
internal fun GlassSheet(title: String, dismiss: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    val latestDismiss by rememberUpdatedState(dismiss)
    BackHandler { latestDismiss() }
    val scope = rememberCoroutineScope()
    val density = LocalDensity.current
    // Vertical offset in px: starts below the screen and springs up.
    val offset = remember { Animatable(with(density) { 600.dp.toPx() }) }
    val shown = remember { Animatable(0f) }
    LaunchedEffect(Unit) {
        launch { shown.animateTo(1f) }
        offset.animateTo(0f, spring(0.85f, 400f))
    }
    BoxWithConstraints(Modifier.fillMaxSize()) {
        Box(Modifier.fillMaxSize().graphicsLayer { alpha = shown.value }.background(scrim)
            .pointerInput(Unit) { detectTapGestures { latestDismiss() } }
            .clearAndSetSemantics {
                contentDescription = "Close sheet"
                onClick { latestDismiss(); true }
            })
        val drag = rememberDraggableState { delta ->
            scope.launch { offset.snapTo((offset.value + delta).coerceAtLeast(0f)) }
        }
        GlassDock(
            Modifier.align(Alignment.BottomCenter).heightIn(max = maxHeight * 0.8f)
                .graphicsLayer { translationY = offset.value }
                .draggable(drag, Orientation.Vertical, onDragStopped = { velocity ->
                    if (offset.value > with(density) { 96.dp.toPx() } || velocity > 1500f) latestDismiss()
                    else offset.animateTo(0f, spring(0.85f, 400f))
                }),
            contentPadding = PaddingValues(bottom = 8.dp),
        ) {
            Box(Modifier.fillMaxWidth().padding(top = 8.dp), contentAlignment = Alignment.Center) {
                Box(Modifier.size(36.dp, 4.dp).background(muted.copy(alpha = 0.5f), CircleShape))
            }
            Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                EditorIconAction("Close", EditorSymbol.Close, action = dismiss)
                Text(title, color = ink, style = MaterialTheme.typography.titleMedium)
            }
            Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp),
                content = content)
        }
    }
}

internal data class GlassTab(val title: String, val symbol: EditorSymbol)

private val tabBarHeight = 64.dp
private val tabPadding = 4.dp
private val pressSpec = spring(1f, 1000f, 0.001f)
private val moveSpec = spring(0.8f, 500f, 0.0005f)

// A capsule tab bar whose selection is a glass droplet: it swells and refracts the tabs while
// moving, and can be dragged between tabs.
@Composable
internal fun GlassTabBar(
    tabs: List<GlassTab>, selected: Int, onSelect: (Int) -> Unit, modifier: Modifier = Modifier,
) {
    val backdrop = LocalGlassBackdrop.current
    val tabsBackdrop = rememberLayerBackdrop()
    val latestSelect by rememberUpdatedState(onSelect)
    val latestSelected by rememberUpdatedState(selected)
    BoxWithConstraints(modifier.fillMaxWidth().height(tabBarHeight), contentAlignment = Alignment.CenterStart) {
        val padding = with(LocalDensity.current) { tabPadding.toPx() }
        val tabWidth = (constraints.maxWidth - 2 * padding) / tabs.size
        val last = tabs.lastIndex.toFloat()
        val scope = rememberCoroutineScope()
        val position = remember { Animatable(selected.toFloat()) }
        val press = remember { Animatable(0f, 0.001f) }
        fun moveTo(index: Int) {
            scope.launch {
                launch { press.animateTo(1f, pressSpec) }
                position.animateTo(index.toFloat(), moveSpec)
                press.animateTo(0f, pressSpec)
            }
        }
        LaunchedEffect(selected) { if (position.targetValue != selected.toFloat()) moveTo(selected) }

        val capsule = remember { Capsule() }
        val content: @Composable RowScope.(Color, Boolean) -> Unit = { color, magnify ->
            tabs.forEachIndexed { index, tab ->
                val tabModifier = if (magnify) Modifier.graphicsLayer {
                    val scale = lerp(1f, 1.15f, press.value)
                    scaleX = scale
                    scaleY = scale
                } else Modifier.selectable(selected = index == selected, role = Role.Tab, onClick = { latestSelect(index) })
                Column(
                    Modifier.weight(1f).fillMaxHeight().then(tabModifier),
                    verticalArrangement = Arrangement.spacedBy(2.dp, Alignment.CenterVertically),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    Glyph(tab.symbol, color, Modifier.size(22.dp))
                    Text(tab.title, color = color, style = MaterialTheme.typography.labelMedium,
                        fontWeight = if (magnify) FontWeight.SemiBold else FontWeight.Medium, maxLines = 1)
                }
            }
        }

        // The resting bar.
        Row(
            Modifier.fillMaxWidth().fillMaxHeight()
                .drawBackdrop(
                    backdrop = backdrop,
                    shape = { capsule },
                    effects = {
                        vibrancy()
                        blur(8.dp.toPx())
                        lens(24.dp.toPx(), 24.dp.toPx())
                    },
                    layerBlock = {
                        val scale = lerp(1f, 1f + 12.dp.toPx() / size.width, press.value)
                        scaleX = scale
                        scaleY = scale
                    },
                    onDrawSurface = { drawRect(glassTint) },
                )
                .pointerInput(tabWidth) {
                    // Drag the droplet between tabs; taps fall through to the tabs.
                    awaitEachGesture {
                        val down = awaitFirstDown(requireUnconsumed = false)
                        var dragging = false
                        while (true) {
                            val event = awaitPointerEvent()
                            val change = event.changes.firstOrNull { it.id == down.id } ?: break
                            if (!change.pressed) break
                            if (!dragging && abs(change.position.x - down.position.x) > viewConfiguration.touchSlop) {
                                dragging = true
                                scope.launch { press.animateTo(1f, pressSpec) }
                            }
                            if (dragging) {
                                val delta = change.positionChange().x / tabWidth
                                scope.launch { position.snapTo((position.value + delta).coerceIn(0f, last)) }
                                change.consume()
                            }
                        }
                        if (dragging) {
                            val target = position.value.roundToInt()
                            if (latestSelected != target) latestSelect(target)
                            scope.launch {
                                position.animateTo(target.toFloat(), moveSpec)
                                press.animateTo(0f, pressSpec)
                            }
                        }
                    }
                }
                .padding(horizontal = tabPadding),
            verticalAlignment = Alignment.CenterVertically,
        ) { content(muted, false) }

        // A brighter copy of the bar that only shows through the droplet.
        Row(
            Modifier.clearAndSetSemantics {}.graphicsLayer { alpha = 0f }
                .layerBackdrop(tabsBackdrop)
                .fillMaxWidth().fillMaxHeight()
                .drawBackdrop(
                    backdrop = backdrop,
                    shape = { capsule },
                    effects = {
                        vibrancy()
                        blur(8.dp.toPx())
                        lens(24.dp.toPx() * press.value, 24.dp.toPx() * press.value)
                    },
                    highlight = null,
                    shadow = null,
                    onDrawSurface = { drawRect(glassTint) },
                )
                .padding(horizontal = tabPadding),
            verticalAlignment = Alignment.CenterVertically,
        ) { content(accent, true) }

        Box(
            Modifier
                .graphicsLayer { translationX = padding + position.value * tabWidth }
                .drawBackdrop(
                    backdrop = rememberCombinedBackdrop(backdrop, tabsBackdrop),
                    shape = { capsule },
                    effects = {
                        lens(10.dp.toPx() * press.value, 14.dp.toPx() * press.value, chromaticAberration = true)
                    },
                    highlight = { Highlight.Default.copy(alpha = 0.35f + 0.65f * press.value) },
                    shadow = { Shadow(alpha = press.value) },
                    innerShadow = { InnerShadow(radius = 8.dp * press.value, alpha = press.value) },
                    layerBlock = {
                        val scale = lerp(1f, 78f / 56f, press.value)
                        val velocity = (position.velocity / 10f).coerceIn(-1f, 1f)
                        scaleX = scale / (1f - (velocity * 0.75f).coerceIn(-0.2f, 0.2f))
                        scaleY = scale * (1f - (velocity * 0.25f).coerceIn(-0.2f, 0.2f))
                    },
                    onDrawSurface = {
                        drawRect(Color.White.copy(alpha = 0.12f), alpha = 1f - press.value)
                    },
                )
                .size(with(LocalDensity.current) { tabWidth.toDp() }, tabBarHeight - tabPadding * 2),
        )
    }
}

private val thumbMoveSpec = spring(1f, 1000f, 0.0005f)
private val thumbSize = androidx.compose.ui.unit.DpSize(40.dp, 24.dp)

// The slider thumb: a white pill at rest that turns into a magnifying glass lens while held.
// [track] is the ruler drawn beneath it; [position] is the thumb's place on the track, 0..1. The thumb
// glides to a new position, except while [dragging], when it stays exactly under the finger.
@Composable
internal fun GlassThumb(
    track: com.kyant.backdrop.backdrops.LayerBackdrop, position: Float, press: () -> Float, trackWidth: Float,
    dragging: Boolean,
) {
    val backdrop = LocalGlassBackdrop.current
    val capsule = remember { Capsule() }
    val moving = remember { Animatable(position) }
    val target by rememberUpdatedState(position)
    val held by rememberUpdatedState(dragging)
    // While dragging, the spring only supplies the velocity that stretches the thumb.
    LaunchedEffect(Unit) {
        androidx.compose.runtime.snapshotFlow { target }.collectLatest { moving.animateTo(it, thumbMoveSpec) }
    }
    val magnifiedTrack = com.kyant.backdrop.backdrops.rememberBackdrop(track) { drawTrack ->
        // At rest the ruler is hidden behind the white pill; pressed, it shows through at full size.
        val progress = press()
        scale(lerp(2f / 3f, 1f, progress), progress) { drawTrack() }
    }
    Box(
        Modifier
            .graphicsLayer {
                translationX = (-size.width / 2f + trackWidth * (if (held) target else moving.value))
                    .coerceIn(-size.width / 4f, trackWidth - size.width * 3f / 4f)
            }
            .drawBackdrop(
                backdrop = rememberCombinedBackdrop(backdrop, magnifiedTrack),
                shape = { capsule },
                effects = {
                    val latestPress = press()
                    blur(8.dp.toPx() * (1f - latestPress))
                    lens(10.dp.toPx() * latestPress, 14.dp.toPx() * latestPress, chromaticAberration = true)
                },
                highlight = {
                    Highlight.Ambient.copy(
                        width = Highlight.Ambient.width / 1.5f,
                        blurRadius = Highlight.Ambient.blurRadius / 1.5f,
                        alpha = press(),
                    )
                },
                shadow = { Shadow(radius = 4.dp, color = Color.Black.copy(alpha = 0.3f)) },
                innerShadow = { press().let { InnerShadow(radius = 4.dp * it, alpha = it) } },
                layerBlock = {
                    val scale = lerp(1f, 1.5f, press())
                    val velocity = moving.velocity / 10f
                    scaleX = scale / (1f - (velocity * 0.75f).coerceIn(-0.2f, 0.2f))
                    scaleY = scale * (1f - (velocity * 0.25f).coerceIn(-0.2f, 0.2f))
                },
                onDrawSurface = { drawRect(Color.White.copy(alpha = 1f - press())) },
            )
            .size(thumbSize),
    )
}
