package org.nemo

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateDpAsState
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
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.ime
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
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.findRootCoordinates
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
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
import uniffi.nemo.DisplayRow
import kotlin.math.ceil
import kotlin.math.roundToInt

/** Messages of one person that follow each other this closely stand together and share one picture. */
private const val RUN_GAP_SECS = 180UL

private val CORNER = 20.dp

/** The corner between two messages of a run. */
private val JOINT = 6.dp
private val MAX_WIDTH = 440.dp

/** Between the last line of a message and its time. */
private val TIME_SPACE = 10.dp
private val FACE = 30.dp

/** How long a deleted message takes to fade. */
internal const val LEAVE_MS = 220

/** Screen-space outgoing ribbon: one gradient over all own bubbles. */
internal fun outgoingScreenBrush(stops: List<Color>, windowTopY: Float, rootHeightPx: Float): Brush {
    val h = rootHeightPx.coerceAtLeast(1f)
    return Brush.verticalGradient(
        colors = stops,
        startY = -windowTopY,
        endY = -windowTopY + h,
    )
}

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

private fun bubbleShape(mine: Boolean, top: Dp, bottom: Dp): RoundedCornerShape = if (mine) {
    RoundedCornerShape(topStart = CORNER, topEnd = top, bottomEnd = bottom, bottomStart = CORNER)
} else {
    RoundedCornerShape(topStart = top, topEnd = CORNER, bottomEnd = CORNER, bottomStart = bottom)
}

/** Space around the text of a bubble. */
internal val BUBBLE_PADDING = PaddingValues(horizontal = 14.dp, vertical = 8.dp)

/** One message, with its time inside. A run of them shows its sender on top and one picture at the end. */
@Composable
internal fun MessageBubble(
    row: DisplayRow,
    mine: Boolean,
    status: OutgoingStatus?,
    clusteredAbove: Boolean,
    clusteredBelow: Boolean,
    onDelete: () -> Unit,
    onSave: () -> Unit,
    modifier: Modifier = Modifier,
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
    val bottom by animateDpAsState(if (clusteredBelow) JOINT else CORNER, tween(240), label = "corner")
    val shape = bubbleShape(mine, if (clusteredAbove) JOINT else CORNER, bottom)
    val bigEmoji = remember(row) { isBigEmojiMessage(row) }
    val sender = if (showSenderNames && !mine) row.senderName.ifBlank { shortId(row.senderId) } else ""
    val side = if (mine) Alignment.End else Alignment.Start
    Row(
        modifier
            .fillMaxWidth()
            .graphicsLayer {
                alpha = 1f - gone
                scaleX = lerp(1f, 0.6f, gone)
                scaleY = scaleX
                if (gone > 0f) renderEffect = BlurEffect(gone * 6.dp.toPx(), gone * 6.dp.toPx())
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
                        onClick = { menu = true },
                        onLongClick = { menu = true },
                    )
                    val measured = Modifier.onGloballyPositioned { coords ->
                        coords.positionInWindow().let {
                            windowX = it.x
                            windowY = it.y
                        }
                        bubbleHeight = coords.size.height.toFloat()
                        rootHeight = coords.findRootCoordinates().size.height.toFloat()
                    }
                    if (bigEmoji) {
                        Column(horizontalAlignment = side) {
                            Text(row.text, measured.then(tap), fontSize = 76.sp, lineHeight = 84.sp)
                            MessageTime(row, mine, status, inBubble = false, Modifier.padding(horizontal = 6.dp))
                        }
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
                            val text = remember { arrayOfNulls<TextLayoutResult>(1) }
                            TimeInCorner({ text[0] }, time = { MessageTime(row, mine, status, inBubble = true) }) {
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
                                        Text(
                                            bubbleText(row),
                                            style = MaterialTheme.typography.bodyLarge,
                                            color = ink,
                                            onTextLayout = { text[0] = it },
                                        )
                                    }
                                }
                            }
                        }
                    }
                    if (menu) {
                        val pillSpot = with(LocalDensity.current) { Offset(28.dp.toPx(), 5.dp.toPx()) }
                        // The keyboard stays open, and there is no room for the menu behind it.
                        val keyboard = maxOf(WindowInsets.ime.getBottom(LocalDensity.current), LocalNemoKeyboard.current?.covered ?: 0)
                        BubbleMenu(
                            row = row,
                            mine = mine,
                            pills = pills,
                            spaceAbove = windowY,
                            spaceBelow = (rootHeight - keyboard - windowY - bubbleHeight).coerceAtLeast(0f),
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
        }
    }
}

/** When a message was sent and, for one's own, how far it got. A big emoji has no bubble to be on. */
@Composable
private fun MessageTime(row: DisplayRow, mine: Boolean, status: OutgoingStatus?, inBubble: Boolean, modifier: Modifier = Modifier) {
    val scheme = MaterialTheme.colorScheme
    val palette = LocalNemoPalette.current
    val onOwn = mine && inBubble
    val ink = if (onOwn) palette.mineBody.copy(alpha = 0.65f) else scheme.onSurfaceVariant
    Row(modifier, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(3.dp)) {
        Text(formatTime(row.sentAt), style = MaterialTheme.typography.labelSmall, color = ink, maxLines = 1, softWrap = false)
        // Own bubbles are inverse without colors: the accent cannot be seen on them.
        if (mine && status != null) DeliveryTicks(status, ink, if (onOwn && palette.mono) palette.mineBody else scheme.primary)
    }
}

/**
 * Puts [time] in the lower right corner: beside the last line of [text] when there is room, else on a line
 * of its own. Content without a text has the time beside all of it.
 */
@Composable
private fun TimeInCorner(text: () -> TextLayoutResult?, time: @Composable () -> Unit, content: @Composable () -> Unit) {
    Layout({
        Box { time() }
        Column { content() }
    }) { (timeItem, contentItem), room ->
        val clock = timeItem.measure(Constraints())
        val body = contentItem.measure(room.copy(minWidth = 0, minHeight = 0))
        val lastLine = text()?.let { ceil(it.getLineRight(it.lineCount - 1)).toInt() } ?: body.width
        val both = lastLine + TIME_SPACE.roundToPx() + clock.width
        val beside = both <= room.maxWidth
        val width = maxOf(body.width, if (beside) both else clock.width)
        val height = if (beside) maxOf(body.height, clock.height) else body.height + clock.height
        layout(width, height) {
            body.place(0, 0)
            clock.place(width - clock.width, height - clock.height)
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
        if (status == OutgoingStatus.Failed) DeliveryTicks(status, ink, ink)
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
        properties = menuOverKeyboard(),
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
private fun DeliveryTicks(status: OutgoingStatus, ink: Color, accent: Color) {
    val (icon, description) = when (status) {
        OutgoingStatus.Pending -> Icons.Filled.AccessTime to "Sending"
        OutgoingStatus.Sent -> Icons.Filled.Done to "Sent"
        OutgoingStatus.Delivered -> Icons.Filled.DoneAll to "Delivered"
        OutgoingStatus.Read -> Icons.Filled.DoneAll to "Read"
        OutgoingStatus.Failed -> Icons.Filled.ErrorOutline to "Failed"
    }
    val color = when (status) {
        OutgoingStatus.Failed -> MaterialTheme.colorScheme.error

        // Delivered is the same hue as Read at reduced alpha, so the pair
        // adapts to every theme without hardcoded colors.
        OutgoingStatus.Read -> accent

        OutgoingStatus.Delivered -> accent.copy(alpha = 0.6f)

        else -> ink
    }
    Icon(icon, contentDescription = description, modifier = Modifier.size(14.dp), tint = color)
}
