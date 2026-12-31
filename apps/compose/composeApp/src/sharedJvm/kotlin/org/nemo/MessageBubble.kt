package org.nemo

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.EaseOutCubic
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.LocalIndication
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.InsertDriveFile
import androidx.compose.material.icons.filled.AccessTime
import androidx.compose.material.icons.filled.Call
import androidx.compose.material.icons.filled.Done
import androidx.compose.material.icons.filled.DoneAll
import androidx.compose.material.icons.filled.ErrorOutline
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.center
import androidx.compose.ui.graphics.BlurEffect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.findRootCoordinates
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntRect
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.unit.toOffset
import androidx.compose.ui.unit.toSize
import androidx.compose.ui.util.lerp
import androidx.compose.ui.window.Popup
import androidx.compose.ui.window.PopupPositionProvider
import androidx.compose.ui.window.PopupProperties
import uniffi.nemo.DisplayRow
import kotlin.math.roundToInt

/** Messages of one person that follow each other this closely share one time and one picture. */
private const val RUN_GAP_SECS = 180UL

private val CORNER = 20.dp

/** The corner between two messages of a run. */
private val JOINT = 6.dp
private val MAX_WIDTH = 440.dp
private val FACE = 30.dp

/** How long a deleted message takes to fade. */
internal const val LEAVE_MS = 220

/** True when [next] belongs to the same run of messages as [row], the one before it. */
internal fun sameRun(row: DisplayRow, next: DisplayRow, outgoing: Map<String, Boolean> = emptyMap()): Boolean {
    fun mine(r: DisplayRow) = r.outgoing || outgoing[outgoingMapKey(r)] == true
    val sameAuthor = if (mine(row)) mine(next) else !mine(next) && row.senderId == next.senderId
    return sameAuthor &&
        !isNotice(row) &&
        !isNotice(next) &&
        next.sentAt <= row.sentAt + RUN_GAP_SECS &&
        !needsDateHeader(row.sentAt, next.sentAt)
}

internal fun bubbleShape(mine: Boolean, clusteredAbove: Boolean, clusteredBelow: Boolean): RoundedCornerShape {
    val top = if (clusteredAbove) JOINT else CORNER
    val bottom = if (clusteredBelow) JOINT else CORNER
    return if (mine) {
        RoundedCornerShape(topStart = CORNER, topEnd = top, bottomEnd = bottom, bottomStart = CORNER)
    } else {
        RoundedCornerShape(topStart = top, topEnd = CORNER, bottomEnd = CORNER, bottomStart = bottom)
    }
}

/** Space around the text of a bubble, shared with the send animation. */
internal val BUBBLE_PADDING = PaddingValues(horizontal = 14.dp, vertical = 8.dp)

/** One message. A run of them shows its sender on top, and one time and picture at the end. */
@Composable
internal fun MessageBubble(
    row: DisplayRow,
    mine: Boolean,
    status: OutgoingStatus?,
    clusteredAbove: Boolean,
    clusteredBelow: Boolean,
    animateEnter: Boolean,
    onDelete: () -> Unit,
    onSave: () -> Unit,
    modifier: Modifier = Modifier,
    conceal: Boolean = false,
    onBubbleCoords: ((LayoutCoordinates) -> Unit)? = null,
    onAdmitJoin: ((DisplayRow) -> Unit)? = null,
    onAcceptInvite: ((DisplayRow) -> Unit)? = null,
    card: CardState = CardState(),
    showSenderNames: Boolean = false,
    onReply: () -> Unit = {},
    pills: List<ReactionPill> = emptyList(),
    quote: DisplayRow? = null,
    onPillClick: (String) -> Unit = {},
    onPillLongClick: () -> Unit = {},
    onCopy: () -> Unit = {},
    onQuickReact: (EmojiJump) -> Unit = {},
    jump: EmojiJump? = null,
    leaving: Boolean = false,
    contacts: Map<String, String> = emptyMap(),
    onSeenBy: (() -> Unit)? = null,
) {
    var menu by remember { mutableStateOf(false) }
    // Appear animation: desktop has no composer morph — new bubbles fade/scale/rise
    // in place (250 ms cubic-bezier(.4,0,.2,1)). Mobile keeps its morph overlay for
    // outgoing sends; incoming bubbles on both platforms use this subtle appear.
    val mobileFeel = messageSendFlyMobileFeel()
    val appearEasing = if (mobileFeel) EaseOutCubic else CubicBezierEasing(0.4f, 0f, 0.2f, 1f)
    val appearMs = if (mobileFeel) 180 else 250
    val enter = remember { Animatable(if (animateEnter) 0f else 1f) }
    LaunchedEffect(Unit) {
        if (animateEnter) enter.animateTo(1f, tween(durationMillis = appearMs, easing = appearEasing))
    }
    val t = enter.value
    val risePx = with(LocalDensity.current) { (if (mobileFeel) 4.dp else 8.dp).toPx() } * (1f - t)
    val appearScale = if (mobileFeel) 1f else lerp(0.9f, 1f, appearEasing.transform(t))
    // Where the bubble is: for the one gradient across the screen, and to place the menu.
    var windowY by remember { mutableFloatStateOf(0f) }
    var rootHeight by remember { mutableFloatStateOf(1f) }
    var bubbleHeight by remember { mutableFloatStateOf(0f) }
    var windowX by remember { mutableFloatStateOf(0f) }
    val gone by animateFloatAsState(if (leaving) 1f else 0f, tween(LEAVE_MS), label = "leaving")
    // Reactions that were here before this bubble was drawn do not pop up.
    val settled = remember { pills.mapTo(mutableSetOf()) { it.emoji } }

    val palette = LocalNemoPalette.current
    val ink = if (mine) palette.mineBody else MaterialTheme.colorScheme.onSurface
    val shape = bubbleShape(mine, clusteredAbove, clusteredBelow)
    val bigEmoji = remember(row) { isBigEmojiMessage(row) }
    val sender = if (showSenderNames && !mine) row.senderName.ifBlank { shortId(row.senderId) } else ""
    val side = if (mine) Alignment.End else Alignment.Start
    Row(
        modifier
            .fillMaxWidth()
            .graphicsLayer {
                alpha = if (conceal) 0f else t * (1f - gone)
                scaleX = appearScale * lerp(1f, 0.6f, gone)
                scaleY = scaleX
                if (gone > 0f) renderEffect = BlurEffect(gone * 6.dp.toPx(), gone * 6.dp.toPx())
                translationY = risePx
                transformOrigin = TransformOrigin(if (mine) 1f else 0f, 1f)
            },
        horizontalArrangement = if (mine) Arrangement.End else Arrangement.Start,
        verticalAlignment = Alignment.Bottom,
    ) {
        if (sender.isNotEmpty()) {
            if (clusteredBelow) Spacer(Modifier.width(FACE)) else Avatar(sender, isGroup = false, size = FACE)
            Spacer(Modifier.width(8.dp))
        }
        Column(Modifier.bubbleWidth(), horizontalAlignment = side) {
            if (sender.isNotEmpty() && !clusteredAbove) {
                Text(
                    sender,
                    Modifier.padding(start = 6.dp, bottom = 3.dp),
                    style = MaterialTheme.typography.labelMedium,
                    fontWeight = FontWeight.SemiBold,
                    color = peerAccentColor(row.senderId.ifBlank { row.convId }),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            Column(horizontalAlignment = side) {
                Box {
                    val tap = Modifier.combinedClickable(
                        interactionSource = remember { MutableInteractionSource() },
                        indication = LocalIndication.current,
                        enabled = !conceal,
                        onClick = { menu = true },
                        onLongClick = { menu = true },
                    )
                    val measured = Modifier.onGloballyPositioned { coords ->
                        onBubbleCoords?.invoke(coords)
                        coords.positionInWindow().let {
                            windowX = it.x
                            windowY = it.y
                        }
                        bubbleHeight = coords.size.height.toFloat()
                        rootHeight = coords.findRootCoordinates().size.height.toFloat()
                    }
                    if (bigEmoji) {
                        Text(row.text, measured.then(tap), fontSize = 76.sp, lineHeight = 84.sp)
                    } else {
                        Column(
                            measured
                                .shadow(2.dp, shape, ambientColor = palette.bubbleShadow, spotColor = palette.bubbleShadow)
                                .clip(shape)
                                .then(
                                    if (mine) {
                                        Modifier.background(outgoingScreenBrush(palette.outgoingGradient, windowY, rootHeight))
                                    } else {
                                        Modifier.background(palette.incoming)
                                    },
                                )
                                .then(tap)
                                .padding(BUBBLE_PADDING),
                        ) {
                            if (isGroupInviteUri(row.text) && onAcceptInvite != null) {
                                GroupCard("Group invite", "Accept", ink, mine, card) { onAcceptInvite(row) }
                            } else if (isJoinRequestUri(row.text) && onAdmitJoin != null) {
                                GroupCard("Group join request", "Admit", ink, mine, card) { onAdmitJoin(row) }
                            } else {
                                // Hidden entirely when the original was hard-deleted.
                                if (quote != null) ReplyQuoteHeader(quote = quote, bodyColor = ink, contacts = contacts)
                                if (isFileMessage(row)) {
                                    FileCard(row, ink)
                                } else {
                                    Text(bubbleText(row), style = MaterialTheme.typography.bodyLarge, color = ink)
                                }
                            }
                        }
                    }
                    if (menu) {
                        val pillSpot = with(LocalDensity.current) { Offset(28.dp.toPx(), 5.dp.toPx()) }
                        BubbleMenu(
                            row = row,
                            mine = mine,
                            pills = pills,
                            spaceAbove = windowY,
                            spaceBelow = (rootHeight - windowY - bubbleHeight).coerceAtLeast(0f),
                            onDismiss = { menu = false },
                            onQuickReact = { emoji, from ->
                                val near = Offset(windowX, windowY + bubbleHeight) + pillSpot
                                onQuickReact(EmojiJump(messageListKey(row), emoji, from ?: near, near))
                            },
                            onReply = onReply,
                            onCopy = onCopy,
                            onSave = onSave,
                            onDelete = onDelete,
                            onSeenBy = onSeenBy,
                        )
                    }
                }
                if (pills.isNotEmpty()) {
                    val hang = if (bigEmoji) Modifier else Modifier.hangOver(6.dp)
                    ReactionPills(
                        pills,
                        jump,
                        settled,
                        onPillClick,
                        onPillLongClick,
                        Modifier.align(Alignment.Start).then(hang).padding(horizontal = 8.dp),
                    )
                }
            }
            // A message that was not sent says so, wherever it is in the run.
            if (!clusteredBelow || status == OutgoingStatus.Failed) {
                Row(
                    Modifier.padding(start = 6.dp, end = 6.dp, top = 3.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    Text(
                        formatTime(row.sentAt),
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    if (mine && status != null) DeliveryTicks(status)
                }
            }
        }
    }
}

/** Something that happened in the chat, in the middle and without a bubble. */
@Composable
internal fun NoticeLine(row: DisplayRow, status: OutgoingStatus?, modifier: Modifier = Modifier) {
    Row(
        modifier.fillMaxWidth().padding(vertical = 6.dp),
        horizontalArrangement = Arrangement.spacedBy(4.dp, Alignment.CenterHorizontally),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        val missed = row.kind == "call_missed"
        val ink = if (missed) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant
        if (isCallKind(row.kind)) Icon(Icons.Filled.Call, contentDescription = null, tint = ink, modifier = Modifier.size(15.dp))
        Text(bubbleText(row), style = MaterialTheme.typography.labelMedium, color = ink, textAlign = TextAlign.Center)
        if (status == OutgoingStatus.Failed) DeliveryTicks(status)
    }
}

@Composable
private fun FileCard(row: DisplayRow, ink: Color) {
    Row(
        Modifier.padding(vertical = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Box(
            Modifier.size(40.dp).clip(RoundedCornerShape(12.dp)).background(ink.copy(alpha = 0.12f)),
            contentAlignment = Alignment.Center,
        ) {
            Icon(Icons.AutoMirrored.Outlined.InsertDriveFile, contentDescription = "File", tint = ink, modifier = Modifier.size(22.dp))
        }
        Column {
            Text(
                row.fileName,
                style = MaterialTheme.typography.bodyLarge,
                color = ink,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
            if (row.fileBytes.isNotEmpty()) {
                Text(fileSize(row.fileBytes.size), style = MaterialTheme.typography.bodySmall, color = ink.copy(alpha = 0.65f))
            }
        }
    }
}

/** At most [MAX_WIDTH], and never so wide that both sides of a chat look the same. */
private fun Modifier.bubbleWidth(): Modifier = layout { measurable, constraints ->
    val max = minOf((constraints.maxWidth * 0.85f).roundToInt(), MAX_WIDTH.roundToPx())
    val content = measurable.measure(constraints.copy(minWidth = 0, maxWidth = max))
    layout(content.width, content.height) { content.place(0, 0) }
}

/** Draws over the lower edge of what is above. */
private fun Modifier.hangOver(overlap: Dp): Modifier = layout { measurable, constraints ->
    val content = measurable.measure(constraints)
    val up = overlap.roundToPx()
    layout(content.width, content.height - up) { content.place(0, -up) }
}

/** Anchored near the bubble: flips above/below and aligns to its edge, so it never centers on screen. */
@Composable
private fun BubbleMenu(
    row: DisplayRow,
    mine: Boolean,
    pills: List<ReactionPill>,
    spaceAbove: Float,
    spaceBelow: Float,
    onDismiss: () -> Unit,
    onQuickReact: (String, Offset?) -> Unit,
    onReply: () -> Unit,
    onCopy: () -> Unit,
    onSave: () -> Unit,
    onDelete: () -> Unit,
    onSeenBy: (() -> Unit)?,
) {
    val canCopy = row.text.isNotBlank() || row.fileName.isNotBlank()
    val canSave = canSaveAttachment(row)
    val actionCount = 2 + listOf(onSeenBy != null, canCopy, canSave).count { it }
    val density = LocalDensity.current
    val menuHeight = with(density) { (92.dp + 50.dp * actionCount).toPx() }
    val showAbove = spaceAbove >= menuHeight || spaceAbove > spaceBelow
    val edge = with(density) { MENU_EDGE.roundToPx() }
    val place = remember(mine, showAbove, edge) { NextToBubble(mine, showAbove, edge) }

    fun closing(action: () -> Unit): () -> Unit = {
        onDismiss()
        action()
    }
    Popup(
        popupPositionProvider = place,
        onDismissRequest = onDismiss,
        properties = PopupProperties(focusable = true, dismissOnBackPress = true, dismissOnClickOutside = true),
    ) {
        var shown by remember { mutableStateOf(false) }
        var root by remember { mutableStateOf<LayoutCoordinates?>(null) }
        LaunchedEffect(Unit) { shown = true }
        val pop by animateFloatAsState(
            targetValue = if (shown) 1f else 0.85f,
            animationSpec = spring(dampingRatio = Spring.DampingRatioMediumBouncy, stiffness = Spring.StiffnessMediumLow),
            label = "menuPop",
        )
        Box(
            Modifier.onGloballyPositioned { root = it }.graphicsLayer {
                scaleX = pop
                scaleY = pop
                transformOrigin = TransformOrigin(if (mine) 1f else 0f, if (showAbove) 1f else 0f)
            }.padding(MENU_EDGE),
        ) {
            FluidMessageMenuContent(
                pills = pills,
                canSave = canSave,
                canCopy = canCopy,
                onQuickReact = { emoji, cell ->
                    val from = cell?.let { root?.localBoundingBoxOf(it, clipBounds = false) }?.center?.plus(place.at.toOffset())
                    onDismiss()
                    onQuickReact(emoji, from)
                },
                onReply = closing(onReply),
                onCopy = closing(onCopy),
                onSave = closing(onSave),
                onDelete = closing(onDelete),
                onSeenBy = onSeenBy?.let { closing(it) },
            )
        }
    }
}

/** Space around the menu, between it and the message and to the edges of the window. */
private val MENU_EDGE = 8.dp

/** Lines the menu up with the message, but keeps all of it inside the window. [edge] is the space around the menu. */
internal class NextToBubble(private val mine: Boolean, private val above: Boolean, private val edge: Int) : PopupPositionProvider {
    /** Where it was put last, in the window. */
    var at: IntOffset = IntOffset.Zero
        private set

    override fun calculatePosition(
        anchorBounds: IntRect,
        windowSize: IntSize,
        layoutDirection: LayoutDirection,
        popupContentSize: IntSize,
    ): IntOffset {
        val x = if (mine) anchorBounds.right - popupContentSize.width + edge else anchorBounds.left - edge
        val y = if (above) anchorBounds.top - popupContentSize.height else anchorBounds.bottom
        return IntOffset(
            x.coerceIn(0, (windowSize.width - popupContentSize.width).coerceAtLeast(0)),
            y.coerceIn(0, (windowSize.height - popupContentSize.height).coerceAtLeast(0)),
        ).also { at = it }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ReactionPills(
    pills: List<ReactionPill>,
    jump: EmojiJump?,
    settled: MutableSet<String>,
    onPillClick: (String) -> Unit,
    onPillLongClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val palette = LocalNemoPalette.current
    FlowRow(
        modifier = modifier,
        horizontalArrangement = Arrangement.spacedBy(4.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        for (pill in pills) {
            val coming = jump?.takeIf { reactionGroupKey(it.emoji) == reactionGroupKey(pill.emoji) && pill.mine }
            // Only a new one waits for the emoji to land. Another person's stays in sight.
            val waits = coming != null && !coming.landed && pill.count == 1
            Text(
                text = if (pill.count > 1) "${pill.emoji} ${pill.count}" else pill.emoji,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurface,
                modifier = Modifier
                    .onGloballyPositioned { coords -> coming?.spot = coords.positionInWindow() + coords.size.toSize().center }
                    .popIn(pill.emoji, waits, settled)
                    .clip(CircleShape)
                    .background(palette.chat)
                    .padding(2.dp)
                    .clip(CircleShape)
                    .background(palette.incoming)
                    .combinedClickable(onClick = { onPillClick(pill.emoji) }, onLongClick = onPillLongClick)
                    .padding(horizontal = 8.dp, vertical = 3.dp),
            )
        }
    }
}

/** A new reaction grows into place, as soon as it no longer [waits]. */
@Composable
private fun Modifier.popIn(emoji: String, waits: Boolean, settled: MutableSet<String>): Modifier {
    val size = remember(emoji) { Animatable(if (emoji in settled) 1f else 0f) }
    LaunchedEffect(emoji, waits) {
        settled.add(emoji)
        if (!waits) size.animateTo(1f, spring(dampingRatio = Spring.DampingRatioMediumBouncy, stiffness = Spring.StiffnessMedium))
    }
    return graphicsLayer {
        scaleX = lerp(0.6f, 1f, size.value)
        scaleY = scaleX
        alpha = (size.value * 3f).coerceIn(0f, 1f)
    }
}

@Composable
private fun DeliveryTicks(status: OutgoingStatus) {
    val (icon, description) = when (status) {
        OutgoingStatus.Pending -> Icons.Filled.AccessTime to "Sending"
        OutgoingStatus.Sent -> Icons.Filled.Done to "Sent"
        OutgoingStatus.Delivered -> Icons.Filled.DoneAll to "Delivered"
        OutgoingStatus.Read -> Icons.Filled.DoneAll to "Read"
        OutgoingStatus.Failed -> Icons.Filled.ErrorOutline to "Failed"
    }
    val scheme = MaterialTheme.colorScheme
    val color = when (status) {
        OutgoingStatus.Failed -> scheme.error

        // Delivered is the same hue as Read at reduced alpha, so the pair
        // adapts to every theme without hardcoded colors.
        OutgoingStatus.Read -> scheme.primary

        OutgoingStatus.Delivered -> scheme.primary.copy(alpha = 0.6f)

        else -> scheme.onSurfaceVariant
    }
    Icon(icon, contentDescription = description, modifier = Modifier.size(14.dp), tint = color)
}
