package com.kbs.murkaengine.editor.ui.components

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsBottomHeight
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.ButtonGroupDefaults
import androidx.compose.material3.FilledTonalToggleButtonDefaults
import androidx.compose.material3.ToggleButtonDefaults
import androidx.compose.material3.ToggleButtonShapes
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.MediumFlexibleTopAppBar
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedListItem
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.ToggleButton
import androidx.compose.material3.TooltipAnchorPosition
import androidx.compose.material3.PlainTooltip
import androidx.compose.material3.TooltipBox
import androidx.compose.material3.TooltipDefaults
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.rememberTooltipState
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.painter.Painter
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.editor.settings.AppIcon

/** Widest column for forms and lists on tablets and landscape phones. */
val ContentMaxWidth = 640.dp

/** True for short windows (landscape phones): the small top app bar is used there. */
@Composable
fun isShortWindow(): Boolean {
    val info = LocalWindowInfo.current
    val density = LocalDensity.current
    return with(density) { info.containerSize.height.toDp() } < 480.dp
}

/**
 * The common screen frame: a flexible top app bar that collapses on scroll (a small one on
 * short windows), a back button, and edge-to-edge insets.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ScreenScaffold(
    title: String,
    onBack: (() -> Unit)?,
    modifier: Modifier = Modifier,
    snackbarHostState: SnackbarHostState? = null,
    navigationIcon: (@Composable () -> Unit)? = null,
    actions: @Composable RowScope.() -> Unit = {},
    floatingActionButton: @Composable () -> Unit = {},
    content: @Composable (PaddingValues) -> Unit,
) {
    val short = isShortWindow()
    val scroll = if (short) {
        TopAppBarDefaults.pinnedScrollBehavior()
    } else {
        TopAppBarDefaults.exitUntilCollapsedScrollBehavior()
    }
    val nav: @Composable () -> Unit = {
        when {
            navigationIcon != null -> navigationIcon()
            onBack != null -> BackButton(onBack)
        }
    }
    Scaffold(
        modifier = modifier.nestedScroll(scroll.nestedScrollConnection),
        topBar = {
            val titleText: @Composable () -> Unit = {
                Text(title, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            if (short) {
                TopAppBar(title = titleText, navigationIcon = nav, actions = actions, scrollBehavior = scroll)
            } else {
                MediumFlexibleTopAppBar(title = titleText, navigationIcon = nav, actions = actions, scrollBehavior = scroll)
            }
        },
        snackbarHost = { snackbarHostState?.let { SnackbarHost(it) } },
        floatingActionButton = floatingActionButton,
        contentWindowInsets = WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal),
        content = content,
    )
}

@Composable
fun BackButton(onBack: () -> Unit) {
    TooltipIconButton(
        label = stringResource(R.string.action_back),
        onClick = onBack,
    ) { Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = null) }
}

/** An icon button with a tooltip and the label as its accessibility name. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TooltipIconButton(
    label: String,
    onClick: () -> Unit,
    enabled: Boolean = true,
    icon: @Composable () -> Unit,
) {
    TooltipBox(
        positionProvider = TooltipDefaults.rememberTooltipPositionProvider(TooltipAnchorPosition.Below),
        tooltip = { PlainTooltip { Text(label) } },
        state = rememberTooltipState(),
    ) {
        IconButton(
            onClick = onClick,
            enabled = enabled,
            modifier = Modifier.semantics { contentDescription = label },
        ) { icon() }
    }
}

/** A scrollable, centered column limited to [ContentMaxWidth], padded for system bars. */
@Composable
fun FormColumn(
    padding: PaddingValues,
    modifier: Modifier = Modifier,
    content: @Composable ColumnScope.() -> Unit,
) {
    Box(
        modifier
            .fillMaxSize()
            .padding(padding)
            .verticalScroll(rememberScrollState()),
        contentAlignment = Alignment.TopCenter,
    ) {
        Column(
            Modifier
                .widthIn(max = ContentMaxWidth)
                .fillMaxWidth()
                .padding(horizontal = 16.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            content()
            Spacer(Modifier.windowInsetsBottomHeight(WindowInsets.navigationBars))
            Spacer(Modifier.height(16.dp))
        }
    }
}

/** A section title above a group of items. */
@Composable
fun SectionTitle(text: String, modifier: Modifier = Modifier) {
    Text(
        text,
        style = MaterialTheme.typography.titleSmall,
        color = MaterialTheme.colorScheme.primary,
        modifier = modifier
            .padding(start = 16.dp, top = 16.dp, bottom = 4.dp)
            .semantics { heading() },
    )
}

/** One row of a segmented (grouped) list, the Material 3 Expressive settings style. */
@Composable
fun GroupItem(
    index: Int,
    count: Int,
    title: String,
    modifier: Modifier = Modifier,
    supporting: String? = null,
    icon: Painter? = null,
    enabled: Boolean = true,
    trailing: (@Composable () -> Unit)? = null,
    onClick: (() -> Unit)? = null,
) {
    val shapes = ListItemDefaults.segmentedShapes(index = index, count = count)
    // The default segmented container is `surface`, the same as the screen behind it; the
    // editor's screens are `surface`, so the rows get a container that stands out.
    val colors = ListItemDefaults.segmentedColors(containerColor = MaterialTheme.colorScheme.surfaceContainer)
    val lead: (@Composable () -> Unit)? = icon?.let { p -> { Icon(p, contentDescription = null) } }
    val sup: (@Composable () -> Unit)? = supporting?.let { s -> { Text(s) } }
    if (onClick != null) {
        SegmentedListItem(
            onClick = onClick,
            shapes = shapes,
            colors = colors,
            modifier = modifier,
            enabled = enabled,
            leadingContent = lead,
            trailingContent = trailing,
            supportingContent = sup,
        ) { Text(title) }
    } else {
        SegmentedListItem(
            shapes = shapes,
            colors = colors,
            modifier = modifier,
            enabled = enabled,
            leadingContent = lead,
            trailingContent = trailing,
            supportingContent = sup,
        ) { Text(title) }
    }
}

/** Space between the rows of a segmented group. */
@Composable
fun GroupColumn(content: @Composable ColumnScope.() -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(ListItemDefaults.SegmentedGap), content = content)
}

/** One choice of a [ChoiceGroup]. */
data class Choice<T>(val value: T, val label: String, val icon: Painter? = null, val enabled: Boolean = true)

/**
 * A single-choice connected button group (the Expressive replacement of segmented buttons):
 * one row of toggle buttons sharing the width, the checked one changes shape. Tonal colors,
 * so unselected buttons keep a visible container on the surfaceContainer cards too (the
 * filled default uses surfaceContainer for them). Long labels wrap to a second line (large
 * font scales) and every button of the row grows to the same height, but a word is never
 * broken: the group measures its longest word against a button's width, and when it does not
 * fit next to its icon the icons are left out, and when it does not fit even then (long
 * translated words such as «Системная», narrow windows, large fonts) the buttons are stacked,
 * one full-width button per line.
 *
 * [singleLineLabels]: labels that must not break at all (`arm64-v8a`): the whole label is
 * measured instead of its longest word, and labels stay on one line.
 */
@Composable
fun <T> ChoiceGroup(
    choices: List<Choice<T>>,
    selected: T,
    onSelect: (T) -> Unit,
    modifier: Modifier = Modifier,
    singleLineLabels: Boolean = false,
) {
    val maxLines = if (singleLineLabels) 1 else 2
    BoxWithConstraints(modifier.fillMaxWidth()) {
        val measurer = rememberTextMeasurer()
        val style = MaterialTheme.typography.labelLarge
        val density = LocalDensity.current
        // Single-line labels: the whole label; wrapping labels: their longest word.
        val pieces = choices.flatMap { if (singleLineLabels) listOf(it.label) else it.label.split(' ') }
        val widest = with(density) {
            pieces.maxOfOrNull { measurer.measure(it, style, maxLines = 1, softWrap = false).size.width }?.toDp() ?: 0.dp
        }
        val layout = ChoiceLayout.of(
            available = maxWidth,
            count = choices.size,
            widestLabel = widest,
            hasIcons = choices.any { it.icon != null },
            slack = if (singleLineLabels) ChoiceLayout.Slack else ChoiceLayout.WordSlack,
        )
        when (layout) {
            ChoiceLayout.RowWithIcons -> ChoiceRow(choices, selected, onSelect, Modifier, showIcons = true, maxLines = maxLines)
            ChoiceLayout.RowWithoutIcons -> ChoiceRow(choices, selected, onSelect, Modifier, showIcons = false, maxLines = maxLines)
            ChoiceLayout.Stacked -> Column(verticalArrangement = Arrangement.spacedBy(ButtonGroupDefaults.ConnectedSpaceBetween)) {
                val shapes = ToggleButtonShapes(
                    shape = ToggleButtonDefaults.shape,
                    pressedShape = ToggleButtonDefaults.pressedShape,
                    checkedShape = ToggleButtonDefaults.checkedShape,
                )
                choices.forEach { choice ->
                    ChoiceButton(choice, selected, onSelect, shapes, showIcon = true, maxLines = maxLines, Modifier.fillMaxWidth())
                }
            }
        }
    }
}

/** How a [ChoiceGroup] with single-line labels is laid out (pure, JVM-tested). */
enum class ChoiceLayout {
    RowWithIcons,
    RowWithoutIcons,
    Stacked,
    ;

    companion object {
        /** The horizontal content padding of a choice button (each side). */
        val ContentPadding = 8.dp

        /** The icon and the space after it. */
        val IconRoom = 18.dp + 8.dp

        /** Rounding and font hinting: a label this close to the edge still counts as not fitting. */
        val Slack = 4.dp

        /**
         * Slack for wrapping labels, where only the longest word is measured: the measurement uses
         * the button's own text style, so a word that fits by a hair is still drawn whole
         * («Системна» in Ukrainian keeps the row).
         */
        val WordSlack = 1.dp

        fun of(available: Dp, count: Int, widestLabel: Dp, hasIcons: Boolean, slack: Dp = Slack): ChoiceLayout {
            if (count <= 0) return RowWithIcons
            val perButton = (available - ButtonGroupGap * (count - 1)) / count
            val textRoom = perButton - ContentPadding * 2 - slack
            return when {
                widestLabel <= if (hasIcons) textRoom - IconRoom else textRoom -> RowWithIcons
                widestLabel <= textRoom -> RowWithoutIcons
                else -> Stacked
            }
        }

        /** ButtonGroupDefaults.ConnectedSpaceBetween (2 dp), here so the rule needs no Compose runtime. */
        private val ButtonGroupGap = 2.dp
    }
}

@Composable
private fun <T> ChoiceRow(
    choices: List<Choice<T>>,
    selected: T,
    onSelect: (T) -> Unit,
    modifier: Modifier,
    showIcons: Boolean,
    maxLines: Int,
) {
    Row(
        modifier
            .fillMaxWidth()
            .height(IntrinsicSize.Min),
        horizontalArrangement = Arrangement.spacedBy(ButtonGroupDefaults.ConnectedSpaceBetween),
    ) {
        choices.forEachIndexed { i, choice ->
            val shapes = when (i) {
                0 -> ButtonGroupDefaults.connectedLeadingButtonShapes()
                choices.lastIndex -> ButtonGroupDefaults.connectedTrailingButtonShapes()
                else -> ButtonGroupDefaults.connectedMiddleButtonShapes()
            }
            ChoiceButton(
                choice,
                selected,
                onSelect,
                shapes,
                showIcons,
                maxLines,
                Modifier
                    .weight(1f)
                    .fillMaxHeight(),
            )
        }
    }
}

@Composable
private fun <T> ChoiceButton(
    choice: Choice<T>,
    selected: T,
    onSelect: (T) -> Unit,
    shapes: ToggleButtonShapes,
    showIcon: Boolean,
    maxLines: Int,
    modifier: Modifier,
) {
    ToggleButton(
        checked = choice.value == selected,
        onCheckedChange = { if (it) onSelect(choice.value) },
        enabled = choice.enabled,
        shapes = shapes,
        colors = FilledTonalToggleButtonDefaults.colors(),
        contentPadding = PaddingValues(horizontal = ChoiceLayout.ContentPadding, vertical = 6.dp),
        modifier = modifier.semantics { role = Role.RadioButton },
        icon = choice.icon?.takeIf { showIcon }?.let { p -> { Icon(p, contentDescription = null, Modifier.size(18.dp)) } },
    ) {
        Text(
            choice.label,
            maxLines = maxLines,
            softWrap = maxLines > 1,
            overflow = TextOverflow.Ellipsis,
            textAlign = androidx.compose.ui.text.style.TextAlign.Center,
        )
    }
}

/** The background of a launcher icon: a color or (Volumetric) a picture. */
private fun iconBackground(icon: AppIcon): Pair<Color?, Int?> = when (icon) {
    AppIcon.SaturnStars, AppIcon.Saturn, AppIcon.Kitten -> Color(0xFFD5BAE4) to null
    AppIcon.Volumetric -> null to R.drawable.ic_launcher_volumetric_background
}

private fun iconForeground(icon: AppIcon): Int? = when (icon) {
    AppIcon.SaturnStars -> R.drawable.ic_launcher_saturn_stars_foreground
    AppIcon.Saturn -> R.drawable.ic_launcher_saturn_foreground
    AppIcon.Kitten -> R.drawable.ic_launcher_kitten_foreground
    AppIcon.Volumetric -> null
}

/**
 * A launcher icon drawn from its adaptive layers: the visible 72 dp of the 108 dp layers,
 * clipped to [shape] (decorative: the caller gives the accessible label).
 */
@Composable
fun AppIconImage(icon: AppIcon, size: Dp, shape: Shape, modifier: Modifier = Modifier) {
    val (color, bgRes) = iconBackground(icon)
    val fg = iconForeground(icon)
    Box(
        modifier
            .size(size)
            .clip(shape)
            .then(if (color != null) Modifier.background(color) else Modifier),
    ) {
        val zoom = Modifier
            .fillMaxSize()
            .graphicsLayer {
                scaleX = 1.5f
                scaleY = 1.5f
            }
        bgRes?.let { Image(painterResource(it), null, zoom, contentScale = ContentScale.FillBounds) }
        fg?.let { Image(painterResource(it), null, zoom, contentScale = ContentScale.FillBounds) }
    }
}

/** A remembered painter for a drawable id (shorthand). */
@Composable
fun icon(id: Int): Painter = painterResource(id)

/** Centered content for placeholder screens. */
@Composable
fun Placeholder(
    padding: PaddingValues,
    iconPainter: Painter,
    title: String,
    text: String,
    modifier: Modifier = Modifier,
    extra: @Composable ColumnScope.() -> Unit = {},
) {
    Box(
        modifier
            .fillMaxSize()
            .padding(padding)
            .verticalScroll(rememberScrollState()),
        contentAlignment = Alignment.Center,
    ) {
        Column(
            Modifier
                .widthIn(max = 480.dp)
                .padding(24.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Box(
                Modifier
                    .size(96.dp)
                    .clip(MaterialTheme.shapes.extraLarge)
                    .background(MaterialTheme.colorScheme.secondaryContainer),
                contentAlignment = Alignment.Center,
            ) {
                Icon(iconPainter, null, Modifier.size(48.dp), tint = MaterialTheme.colorScheme.onSecondaryContainer)
            }
            Text(title, style = MaterialTheme.typography.headlineSmall)
            Text(
                text,
                style = MaterialTheme.typography.bodyLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                textAlign = androidx.compose.ui.text.style.TextAlign.Center,
            )
            extra()
        }
    }
}
