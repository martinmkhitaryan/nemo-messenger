package org.nemo

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.keyframes
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.VolumeUp
import androidx.compose.material.icons.filled.Call
import androidx.compose.material.icons.filled.CallEnd
import androidx.compose.material.icons.filled.ExpandMore
import androidx.compose.material.icons.filled.Mic
import androidx.compose.material.icons.filled.MicOff
import androidx.compose.material.icons.filled.Videocam
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.lerp
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.util.lerp
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlin.math.roundToInt

/** Quick at first, with a long settle. For everything that travels across the screen. */
internal val TravelEasing = CubicBezierEasing(0.2f, 0.8f, 0.2f, 1f)

/** Goes a little too far and comes back. */
internal val PopEasing = CubicBezierEasing(0.3f, 1.5f, 0.5f, 1f)

private const val SHRINK_MS = 460
private val PAGE_FACE = 136.dp
private val CARD_FACE = 52.dp
private val CARD_WIDTH = 390.dp
private val CARD_BUTTON = 48.dp

/** Where the call is on screen: over everything, or a bar above the chats. A wide window has a card instead. */
@Stable
internal class CallStage {
    var width by mutableStateOf(0.dp)
    val wide: Boolean get() = width >= TWO_PANES

    /** The page was put away, so the chats can be used. */
    var small by mutableStateOf(false)

    /** In a wide window: the pictures cover the chats, in place of the card. */
    var large by mutableStateOf(false)

    /** How far the page is on its way into the bar, from 0 to 1. */
    internal val shrink = Animatable(0f)

    internal var layer: LayoutCoordinates? by mutableStateOf(null)
    internal var bar: LayoutCoordinates? by mutableStateOf(null)
    internal var barFace: LayoutCoordinates? by mutableStateOf(null)
    internal var pageFace: LayoutCoordinates? by mutableStateOf(null)

    /** Where [part] is, seen from the layer the page is drawn in. */
    internal fun inLayer(part: LayoutCoordinates?): Rect? {
        val root = layer?.takeIf { it.isAttached } ?: return null
        val at = part?.takeIf { it.isAttached } ?: return null
        return root.localBoundingBoxOf(at, clipBounds = false)
    }
}

/** The call as it was, for as long as its picture is still leaving the screen. */
@Composable
internal fun rememberLast(call: CallScreen?): CallScreen? {
    val last = remember { arrayOfNulls<CallScreen>(1) }
    if (call != null) last[0] = call
    return last[0]
}

/** Lies over the whole app. The card keeps clear of chat settings that are open on the right. */
@Composable
internal fun BoxScope.CallLayer(call: CallScreen?, stage: CallStage, detailsOpen: Boolean) {
    val end = if (detailsOpen && stage.width >= THREE_PANES) SIDE_PANE else 0.dp
    val on = call?.isOn == true
    val pictures = rememberPictures(call)
    LaunchedEffect(call?.id, on) { if (call != null && !on) stage.small = false }
    LaunchedEffect(on, pictures.any) { if (!on || !pictures.any) stage.large = false }
    PageOverChats(call.takeIf { !stage.wide || stage.large }, stage, pictures)
    val last = rememberLast(call)
    AnimatedVisibility(
        visible = call != null && stage.wide && !stage.large,
        modifier = Modifier.align(Alignment.TopEnd),
        enter = fadeIn(tween(220)) + slideInVertically(tween(420, easing = TravelEasing)) { -it / 2 } +
            scaleIn(tween(420, easing = TravelEasing), initialScale = 0.92f),
        exit = fadeOut(tween(180)) + slideOutVertically(tween(180)) { -it / 4 },
    ) {
        if (last != null) {
            val around = Modifier.statusBarsPadding().padding(start = 14.dp, end = end + 14.dp, top = 14.dp, bottom = 40.dp)
            CallCard(last, around, pictures, onLarge = {
                stage.small = false
                stage.large = true
            })
        }
    }
}

/** The page, and its way into the bar and back. */
@Composable
private fun PageOverChats(call: CallScreen?, stage: CallStage, pictures: CallPictures) {
    val last = rememberLast(call)
    val on = call?.isOn == true
    val visible by animateFloatAsState(if (call != null) 1f else 0f, tween(if (call != null) 220 else 180), label = "call")
    val shrink = stage.shrink
    LaunchedEffect(stage.small, on, call == null) {
        when {
            stage.small -> shrink.animateTo(1f, tween(SHRINK_MS, easing = TravelEasing))
            on -> shrink.animateTo(0f, tween(SHRINK_MS, easing = TravelEasing))
            call != null -> shrink.snapTo(0f)
        }
    }
    if (last == null || visible == 0f || shrink.value == 1f) return
    fun putAway() = if (stage.wide) stage.large = false else stage.small = true
    NemoBackHandler(enabled = on && !stage.small) { putAway() }
    Box(
        Modifier
            .fillMaxSize()
            .onGloballyPositioned { stage.layer = it }
            .graphicsLayer {
                alpha = visible
                // It leaves a little smaller than it came.
                val size = if (call == null) lerp(0.92f, 1f, visible) else 1f
                scaleX = size
                scaleY = size
            },
    ) {
        CallPage(last, stage, pictures, onSmall = ::putAway)
    }
}

/** Covers the window: a call that rings, one being made and one that is on. Without [onSmall] it cannot be put away. */
@Composable
internal fun CallPage(
    call: CallScreen,
    stage: CallStage = remember { CallStage() },
    pictures: CallPictures = rememberPictures(call),
    onSmall: (() -> Unit)? = null,
) {
    val over = pictures.theirShape != null
    val shrink = { stage.shrink.value }
    // Takes the keyboard from the message field behind it, or Enter would still send a draft there.
    val focus = remember { FocusRequester() }
    LaunchedEffect(stage.small) { if (!stage.small) focus.requestFocus() }
    val arrive = rememberArrival(stage)
    val page = LocalNemoPalette.current.chat
    val pill = MaterialTheme.colorScheme.surface
    val leaving = Modifier.graphicsLayer {
        alpha = (1f - shrink() * 3f).coerceAtLeast(0f)
        translationY = -shrink() * 60.dp.toPx()
    }
    Box(
        Modifier
            .fillMaxSize()
            .focusRequester(focus)
            .focusable()
            .pointerInput(Unit) {} // Nothing behind it can be clicked.
            .drawBehind {
                val p = shrink()
                val all = Rect(Offset.Zero, size)
                val at = stage.inLayer(stage.bar)?.takeIf { p > 0f }?.let { lerp(all, it, p) } ?: all
                // The bar itself is already there, so the last part of the way is a fade.
                val fade = ((1f - p) * 5f).coerceIn(0f, 1f)
                drawRoundRect(lerp(page, pill, p), at.topLeft, at.size, CornerRadius(p * at.height / 2f), alpha = fade)
            },
    ) {
        if (over) TheirPicture(call.name, pictures, leaving)
        val ink = if (over) Color.White else MaterialTheme.colorScheme.onSurface
        CompositionLocalProvider(LocalContentColor provides ink, LocalOverPicture provides over) {
            Column(
                Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding().padding(24.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                if (!over) {
                    Spacer(Modifier.weight(1f))
                    CallFace(
                        call,
                        PAGE_FACE,
                        Modifier
                            .onGloballyPositioned { stage.pageFace = it }
                            .graphicsLayer {
                                val size = lerp(0.8f, 1f, arrive.face.value)
                                scaleX = size
                                scaleY = size
                                translationY = (1f - arrive.face.value) * 30.dp.toPx()
                            }
                            .graphicsLayer {
                                val p = shrink()
                                val from = stage.inLayer(stage.pageFace)
                                val to = stage.inLayer(stage.barFace)
                                if (p > 0f && from != null && to != null) {
                                    val at = lerp(from, to, p)
                                    transformOrigin = TransformOrigin(0f, 0f)
                                    scaleX = at.width / from.width
                                    scaleY = at.height / from.height
                                    translationX = at.left - from.left
                                    translationY = at.top - from.top
                                }
                            },
                        glow = { 1f - (shrink() * 3f).coerceAtMost(1f) },
                    )
                    Spacer(Modifier.height(26.dp))
                }
                Text(
                    call.name,
                    // Next to the button that puts the page away.
                    if (over) leaving.padding(horizontal = 40.dp) else leaving,
                    style = if (over) MaterialTheme.typography.titleLarge else MaterialTheme.typography.headlineMedium,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Spacer(Modifier.height(if (over) 2.dp else 6.dp))
                Text(callStatus(call), leaving, color = if (over) ink else MaterialTheme.colorScheme.onSurfaceVariant)
                Box(Modifier.weight(2f).fillMaxWidth().padding(vertical = 24.dp).then(leaving)) {
                    OwnPicture(pictures, 150.dp, Modifier.align(Alignment.BottomEnd))
                }
                PageButtons(call, arrive, leaving)
                Spacer(Modifier.height(24.dp))
            }
            AnimatedVisibility(
                visible = onSmall != null && call.isOn,
                modifier = Modifier.statusBarsPadding().padding(12.dp).then(leaving),
                enter = fadeIn(tween(180)),
                exit = fadeOut(tween(180)),
            ) {
                RoundCallButton(44.dp, "Show the chats", Icons.Filled.ExpandMore, if (over) GLASS else pill, ink) { onSmall?.invoke() }
            }
        }
    }
}

/** How far the parts of the page have come in. */
private class Arrival(start: Float) {
    val face = Animatable(start)
    val left = Animatable(start)
    val right = Animatable(start)
}

@Composable
private fun rememberArrival(stage: CallStage): Arrival {
    // Out of the bar they come with the page.
    val arrival = remember { Arrival(if (stage.shrink.value > 0f) 1f else 0f) }
    LaunchedEffect(Unit) {
        launch { arrival.face.animateTo(1f, tween(480, easing = PopEasing)) }
        delay(120)
        launch { arrival.left.animateTo(1f, tween(440, easing = PopEasing)) }
        delay(70)
        arrival.right.animateTo(1f, tween(440, easing = PopEasing))
    }
    return arrival
}

@Composable
private fun PageButtons(call: CallScreen, arrive: Arrival, modifier: Modifier) {
    fun rising(at: Animatable<Float, *>) = Modifier.graphicsLayer {
        alpha = at.value.coerceIn(0f, 1f)
        translationY = (1f - at.value) * 130.dp.toPx()
    }
    AnimatedContent(
        targetState = call.phase == "ringing",
        modifier = modifier,
        transitionSpec = { fadeIn(tween(180)) togetherWith fadeOut(tween(180)) },
        contentAlignment = Alignment.Center,
        label = "call-buttons",
    ) { ringing ->
        val size = if (ringing) 72.dp else 64.dp
        val width = if (ringing) 300.dp else size * 4 + 84.dp
        Row(
            Modifier.widthIn(max = width).fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            if (ringing) {
                Labeled("Decline", size, rising(arrive.left)) { HangUpButton(size, "Decline", call) }
                Labeled("Answer", size, rising(arrive.right)) { AnswerButton(size, call) }
            } else {
                val muted by call.sound.muted.collectAsState()
                Labeled(if (hasDevices(call)) "Audio" else "Speaker", size, rising(arrive.left)) { SoundButton(size, call) }
                Labeled("Camera", size, rising(arrive.left), Modifier.alpha(if (call.canFilm) 1f else 0.5f)) { CameraButton(size, call) }
                Labeled(if (muted) "Unmute" else "Mute", size, rising(arrive.right)) { MuteButton(size, call) }
                Labeled(call.endWord, size, rising(arrive.right)) { HangUpButton(size, call.endWord, call) }
            }
        }
    }
}

/** Nothing to hang up before the other side answers. */
private val CallScreen.endWord: String get() = if (isOn) "Hang up" else "Cancel"

/** The word may be wider than the button, and does not move its neighbours then. */
@Composable
private fun Labeled(label: String, size: Dp, modifier: Modifier, word: Modifier = Modifier, button: @Composable () -> Unit) {
    Column(
        modifier.width(size),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        button()
        // A screen reader already hears it from the button.
        Text(
            label,
            word.wrapContentWidth(unbounded = true).clearAndSetSemantics {},
            style = MaterialTheme.typography.labelLarge,
            maxLines = 1,
        )
    }
}

@Composable
private fun HangUpButton(size: Dp, label: String, call: CallScreen) =
    RoundCallButton(size, label, Icons.Filled.CallEnd, HANG_UP, Color.White, enabled = !call.busy, onClick = call.onHangUp)

@Composable
private fun MuteButton(size: Dp, call: CallScreen) {
    val muted by call.sound.muted.collectAsState()
    SwitchButton(size, if (muted) "Unmute" else "Mute", if (muted) Icons.Filled.MicOff else Icons.Filled.Mic, muted) {
        call.sound.muted.value = !muted
    }
}

/** More to choose from than the earpiece and the loudspeaker of a phone. */
@Composable
private fun hasDevices(call: CallScreen): Boolean {
    val outputs by call.sound.output.devices.collectAsState()
    return !call.hasEarpiece || outputs.any { it.place == SoundPlace.Headset }
}

@Composable
private fun SoundButton(size: Dp, call: CallScreen) {
    val output = call.sound.output
    val used by output.used.collectAsState(output.usedNow)
    val wanted by output.wanted.collectAsState()
    val speaker = Icons.AutoMirrored.Filled.VolumeUp
    if (hasDevices(call)) {
        var open by remember { mutableStateOf(false) }
        RoundCallButton(size, "Audio", used?.icon(speaker) ?: speaker, quietColor(), LocalContentColor.current) { open = true }
        // A computer looks for its devices when the call starts, which can be a moment after the press.
        if (open && used != null) SoundSheet(call.sound) { open = false }
    } else {
        // Before the call has sound it is not known yet what there is.
        val on = (used?.id ?: wanted) == LOUDSPEAKER
        SwitchButton(size, if (on) "Turn the speaker off" else "Turn the speaker on", speaker, on) {
            output.wanted.value = if (on) EARPIECE else LOUDSPEAKER
        }
    }
}

/** Not before the other side has answered, and not with a version of Nemo that has no pictures. */
private val CallScreen.canFilm: Boolean get() = isOn && hasVideo

@Composable
private fun CameraButton(size: Dp, call: CallScreen) {
    val on by call.video.camera.collectAsState()
    val turnOn = rememberEnsureCamera { call.video.camera.value = true }
    SwitchButton(size, if (on) "Turn the camera off" else "Turn the camera on", Icons.Filled.Videocam, on, call.canFilm) {
        if (on) call.video.camera.value = false else turnOn()
    }
}

/** Can be seen on a picture of any colour, and on black. */
private val GLASS = Color(0xFF4A5058).copy(alpha = 0.65f)

@Composable
private fun quietColor(): Color = if (LocalOverPicture.current) GLASS else MaterialTheme.colorScheme.surfaceVariant

/** Stands out while it is [on]. */
@Composable
private fun SwitchButton(size: Dp, label: String, icon: ImageVector, on: Boolean, enabled: Boolean = true, onClick: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    val color = if (on) scheme.primary else quietColor()
    RoundCallButton(size, label, icon, color, if (on) scheme.onPrimary else LocalContentColor.current, enabled, onClick = onClick)
}

/** Its receiver shakes now and then. */
@Composable
private fun AnswerButton(size: Dp, call: CallScreen) {
    val shake by rememberInfiniteTransition(label = "answer").animateFloat(
        initialValue = 0f,
        targetValue = 0f,
        animationSpec = infiniteRepeatable(
            keyframes {
                durationMillis = 2_400
                0f at 2_060
                -13f at 2_140
                11f at 2_210
                -8f at 2_280
                5f at 2_350
            },
        ),
        label = "shake",
    )
    val scheme = MaterialTheme.colorScheme
    RoundCallButton(
        size,
        "Answer",
        Icons.Filled.Call,
        scheme.primary,
        scheme.onPrimary,
        enabled = !call.busy,
        iconModifier = Modifier.graphicsLayer { rotationZ = shake },
        onClick = call.onAnswer,
    )
}

@Composable
private fun RoundCallButton(
    size: Dp,
    label: String,
    icon: ImageVector,
    color: Color,
    ink: Color,
    enabled: Boolean = true,
    iconModifier: Modifier = Modifier,
    onClick: () -> Unit,
) {
    FilledIconButton(
        onClick = onClick,
        enabled = enabled,
        modifier = Modifier.size(size),
        colors = IconButtonDefaults.filledIconButtonColors(containerColor = color, contentColor = ink),
    ) { Icon(icon, contentDescription = label, modifier = iconModifier.size(size * 0.45f)) }
}

/** The other person. Rings spread around them until the call is on, then a circle moves with their voice. */
@Composable
private fun CallFace(call: CallScreen, size: Dp, modifier: Modifier = Modifier, glow: () -> Float = { 1f }) {
    Box(modifier.size(size), contentAlignment = Alignment.Center) {
        when {
            call.isOn -> VoiceCircle(call.sound, glow)
            !call.answering -> Rings(glow)
        }
        Avatar(call.name, isGroup = false, size = size)
    }
}

@Composable
private fun BoxScope.VoiceCircle(sound: CallSound, glow: () -> Float) {
    val loud by sound.voice.collectAsState()
    val level by animateFloatAsState(loud, spring(stiffness = 300f), label = "voice")
    val color = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.18f)
    Box(
        Modifier
            .matchParentSize()
            .graphicsLayer {
                scaleX = 1.06f + 0.24f * level
                scaleY = scaleX
                alpha = glow()
            }
            .background(color, CircleShape),
    )
}

@Composable
private fun BoxScope.Rings(glow: () -> Float) {
    val clock by rememberInfiniteTransition(label = "rings").animateFloat(
        initialValue = 0f,
        targetValue = 1f,
        animationSpec = infiniteRepeatable(tween(2_700, easing = LinearEasing)),
        label = "ring",
    )
    val color = MaterialTheme.colorScheme.onSurfaceVariant
    Box(
        Modifier.matchParentSize().drawBehind {
            for (ring in 0..2) {
                val t = (clock + ring / 3f) % 1f
                val radius = size.minDimension / 2f * lerp(1f, 1.42f, FastOutSlowInEasing.transform(t))
                drawCircle(color, radius, alpha = 0.7f * (1f - t) * glow(), style = Stroke(2.dp.toPx()))
            }
        },
    )
}

/** A call in a wide window: the chats stay in view and in use. [onLarge] is for a press on its [pictures]. */
@Composable
internal fun CallCard(
    call: CallScreen,
    modifier: Modifier = Modifier,
    pictures: CallPictures? = null,
    onLarge: () -> Unit = {},
    onOpen: (() -> Unit)? = null,
) {
    val width = CARD_WIDTH + CARD_BUTTON
    val top = @Composable { if (pictures?.any == true) CardPicture(call.name, pictures, onLarge) }
    FloatingCard(call.name, callStatus(call), modifier.widthIn(max = width), onOpen, top, face = { CallFace(call, CARD_FACE) }) {
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            val size = CARD_BUTTON
            if (call.phase == "ringing") {
                HangUpButton(size, "Decline", call)
                AnswerButton(size, call)
            } else {
                SoundButton(size, call)
                CameraButton(size, call)
                MuteButton(size, call)
                HangUpButton(size, call.endWord, call)
            }
        }
    }
}

/** Something new in a chat, for someone who is not looking at Nemo. Never says what was written. */
@Composable
internal fun NoticeCard(name: String, isGroup: Boolean, text: String, onOpen: () -> Unit) {
    FloatingCard(name, text, Modifier.widthIn(max = CARD_WIDTH), onOpen, face = { Avatar(name, isGroup, CARD_FACE) })
}

@Composable
private fun FloatingCard(
    title: String,
    text: String,
    modifier: Modifier,
    onOpen: (() -> Unit)?,
    top: @Composable () -> Unit = {},
    face: @Composable () -> Unit,
    buttons: @Composable () -> Unit = {},
) {
    Surface(
        modifier.fillMaxWidth(),
        shape = RoundedCornerShape(28.dp),
        color = MaterialTheme.colorScheme.surface,
        contentColor = MaterialTheme.colorScheme.onSurface,
        shadowElevation = 16.dp,
    ) {
        Column {
            top()
            Row(
                Modifier.then(if (onOpen != null) Modifier.clickable(onClick = onOpen) else Modifier).padding(16.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(14.dp),
            ) {
                face()
                Column(Modifier.weight(1f)) {
                    Text(
                        title,
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Text(text, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                buttons()
            }
        }
    }
}

/** A call that was put away, above the chats: they stay usable. Returns what the chats below it need. */
@Composable
internal fun callBarAbove(call: CallScreen?, stage: CallStage): Modifier {
    val up = call != null && call.isOn && stage.small && !stage.wide
    val shown by animateFloatAsState(if (up) 1f else 0f, tween(SHRINK_MS, easing = TravelEasing), label = "call-bar")
    val last = rememberLast(call)
    if (last == null || shown == 0f) return Modifier
    val statusBar = WindowInsets.statusBars
    Box(
        Modifier
            .layout { measurable, constraints ->
                val bar = measurable.measure(constraints)
                // The chats already keep clear of the status bar, so they start from there.
                val height = lerp(statusBar.getTop(this).toFloat(), bar.height.toFloat(), shown).roundToInt()
                layout(bar.width, height) { bar.place(0, height - bar.height) }
            }
            // Behind the page until that is nearly as small.
            .graphicsLayer { alpha = if (up) ((stage.shrink.value - 0.6f) * 5f).coerceIn(0f, 1f) else shown },
    ) { CallBar(last, stage) }
    // It already keeps clear of the status bar.
    return Modifier.consumeWindowInsets(statusBar)
}

@Composable
private fun CallBar(call: CallScreen, stage: CallStage) {
    Surface(
        onClick = { stage.small = false },
        modifier = Modifier
            .fillMaxWidth()
            .statusBarsPadding()
            .padding(start = 10.dp, end = 10.dp, top = 8.dp)
            .onGloballyPositioned { stage.bar = it },
        shape = CircleShape,
        color = MaterialTheme.colorScheme.surface,
        shadowElevation = 2.dp,
    ) {
        Row(
            Modifier.padding(start = 10.dp, end = 6.dp, top = 6.dp, bottom = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            // The one from the page is on its way here.
            val face = Modifier.graphicsLayer { alpha = if (stage.shrink.value == 1f) 1f else 0f }
            Box(face.onGloballyPositioned { stage.barFace = it }) { Avatar(call.name, isGroup = false, size = 34.dp) }
            Column(Modifier.weight(1f)) {
                Text(call.name, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(callStatus(call), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            RoundCallButton(40.dp, "Hang up", Icons.Filled.CallEnd, HANG_UP, Color.White, !call.busy, onClick = call.onHangUp)
        }
    }
}
