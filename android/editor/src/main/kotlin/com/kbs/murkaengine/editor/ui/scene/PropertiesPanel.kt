package com.kbs.murkaengine.editor.ui.scene

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.ArrowDropDown
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderState
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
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
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.editor.project.DataValue
import com.kbs.murkaengine.editor.scene.CameraInfo
import com.kbs.murkaengine.editor.scene.ObjKind
import com.kbs.murkaengine.editor.scene.SceneColor
import com.kbs.murkaengine.editor.scene.SceneObject
import com.kbs.murkaengine.editor.scene.SceneOps
import com.kbs.murkaengine.editor.scene.ScrollMembers
import com.kbs.murkaengine.editor.scene.Snap
import com.kbs.murkaengine.editor.ui.components.Choice
import com.kbs.murkaengine.editor.ui.components.ChoiceGroup
import com.kbs.murkaengine.editor.ui.components.TooltipIconButton
import com.kbs.murkaengine.editor.ui.components.icon
import kotlin.math.round

/** What the properties panel asks the screen to do. */
interface PropertyActions {
    /** Writes [values] of the selected object (one undo step). */
    fun set(values: List<Pair<String, DataValue>>)
    fun rename()

    /** The color dialog for [key] (`color`, or a joystick's `knob.color`). */
    fun pickColor(current: SceneColor, key: String = "color")
    fun pictureMenu(): List<String>
    fun importPicture()
    fun openCode(line: Int)
    /** The project's `.mcol` files for the Collision field (docs/collision-editor.md §6). */
    fun collisionFiles(): List<String>
    /** "New collision…": the dialog with the object's picture preselected. */
    fun newCollision()
    /** "Edit collision…": the collision editor for [path]. */
    fun editCollision(path: String)

    /** A scroll's "Objects inside" dialog (docs/m15.1.md §11). */
    fun chooseMembers()

    /** The name of the scroll with object index [index], for the member note. */
    fun objectName(index: Int): String?
}

/** A number as the panel shows it: whole numbers without a fraction, else up to 2 decimals. */
fun formatNumber(v: Double): String =
    if (v == round(v) && kotlin.math.abs(v) < 1e15) v.toLong().toString() else "%.2f".format(java.util.Locale.ROOT, v).trimEnd('0').trimEnd('.')

/**
 * The properties of the selected object (docs/scene-editor.md §8.1): each field writes when
 * it is committed (IME Done, focus loss, slider release), one undo step each. Values set in
 * code show a lock with their line; later members of a group get one banner instead.
 */
@Composable
fun PropertiesPanel(o: SceneObject, actions: PropertyActions, modifier: Modifier = Modifier) {
    Column(
        modifier
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 16.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Text(
            if (o.className != null) stringResource(R.string.scene_kind_class, o.className) else o.kind.name,
            style = MaterialTheme.typography.labelLarge,
            color = MaterialTheme.colorScheme.primary,
        )
        // Name: a tap opens the rename dialog (§4.7).
        Surface(
            onClick = actions::rename,
            shape = MaterialTheme.shapes.small,
            color = MaterialTheme.colorScheme.surfaceContainerHighest,
            modifier = Modifier.fillMaxWidth(),
        ) {
            Column(Modifier.padding(horizontal = 12.dp, vertical = 8.dp)) {
                Text(stringResource(R.string.scene_prop_name), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Text(o.name, style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        if (o.laterMember) {
            Surface(color = MaterialTheme.colorScheme.secondaryContainer, shape = MaterialTheme.shapes.medium) {
                Text(
                    stringResource(R.string.scene_group_banner, o.name),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSecondaryContainer,
                    modifier = Modifier.padding(12.dp),
                )
            }
        }
        for (w in o.warnings) {
            Surface(color = MaterialTheme.colorScheme.errorContainer, shape = MaterialTheme.shapes.medium) {
                Text(w, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onErrorContainer, modifier = Modifier.padding(12.dp))
            }
        }
        if (o.fixed) {
            Text(stringResource(R.string.scene_fixed_note), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        o.memberOf?.let(actions::objectName)?.let { scroll ->
            Text(stringResource(R.string.scene_member_note, scroll), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }

        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            NumberProp(o, "x", stringResource(R.string.scene_prop_x), actions, Modifier.weight(1f))
            NumberProp(o, "y", stringResource(R.string.scene_prop_y), actions, Modifier.weight(1f))
        }
        when (o.kind) {
            ObjKind.Circle -> NumberProp(o, "radius", stringResource(R.string.scene_prop_radius), actions, min = 1.0)
            ObjKind.Text -> NumberProp(o, "scale", stringResource(R.string.scene_prop_size), actions, min = 0.01, decimals = true)
            else -> {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    NumberProp(o, "width", stringResource(R.string.scene_prop_width), actions, Modifier.weight(1f), min = 1.0, fallback = o.box.w)
                    NumberProp(o, "height", stringResource(R.string.scene_prop_height), actions, Modifier.weight(1f), min = 1.0, fallback = o.box.h)
                }
                if (o.kind == ObjKind.Picture && o.props["width"] != null && !o.isLocked("width")) {
                    TextButton(onClick = { actions.set(listOf("width" to DataValue.Nil, "height" to DataValue.Nil)) }) {
                        Text(stringResource(R.string.scene_picture_own_size))
                    }
                }
            }
        }
        if (o.kind == ObjKind.Scroll) {
            ScrollProps(o, actions)
            Spacer(Modifier.padding(8.dp))
            return@Column
        }
        if (o.kind == ObjKind.Joystick) {
            JoystickProps(o, actions)
            Spacer(Modifier.padding(8.dp))
            return@Column
        }
        if (o.kind == ObjKind.Class && o.base == "Text") {
            NumberProp(o, "scale", stringResource(R.string.scene_prop_size), actions, min = 0.01, decimals = true)
        }
        if (o.kind == ObjKind.Text || (o.kind == ObjKind.Class && o.base == "Text")) TextProp(o, actions)
        ColorProp(o, actions)
        if (o.kind != ObjKind.Text) PictureProp(o, actions)
        RotationProp(o, actions)
        AlphaProp(o, actions)
        SwitchProp(o, "visible", stringResource(R.string.scene_prop_visible), true, actions)
        if (o.kind != ObjKind.Text) SwitchProp(o, "flipX", stringResource(R.string.scene_prop_flip), false, actions)
        // A class that extends Scroll or Joystick has no physics body.
        if (o.isScroll || o.isJoystick) {
            Spacer(Modifier.padding(8.dp))
            return@Column
        }
        PhysicsProp(o, actions)
        if (o.text("type") != null || o.isLocked("type")) {
            CollisionProp(o, actions)
            SwitchProp(
                o, "sensor", stringResource(R.string.scene_prop_sensor), false, actions,
                supporting = stringResource(R.string.scene_prop_sensor_hint),
            )
        }
        Spacer(Modifier.padding(8.dp))
    }
}

/** A locked value: lock, "set in code, line N", and a way to the code. */
@Composable
private fun LockedProp(o: SceneObject, key: String, label: String, actions: PropertyActions, modifier: Modifier = Modifier) {
    val info = o.locked[key] ?: return
    // Later group members show the banner once instead of a lock per field.
    if (info.reason == "group") {
        Column(modifier) {
            Text(label, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Row(verticalAlignment = Alignment.CenterVertically) {
                Icon(Icons.Filled.Lock, null, Modifier.size(14.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                Spacer(Modifier.width(4.dp))
                Text("—", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        return
    }
    Surface(
        onClick = { actions.openCode(info.line) },
        shape = MaterialTheme.shapes.small,
        color = MaterialTheme.colorScheme.surfaceContainer,
        modifier = modifier.fillMaxWidth(),
    ) {
        Column(Modifier.padding(horizontal = 12.dp, vertical = 8.dp)) {
            Text(label, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Row(verticalAlignment = Alignment.CenterVertically) {
                Icon(Icons.Filled.Lock, null, Modifier.size(16.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                Spacer(Modifier.width(6.dp))
                Text(
                    if (info.reason == "name") stringResource(R.string.scene_locked_name) else stringResource(R.string.scene_locked_value, info.line),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            if (info.reason != "name") {
                Text(stringResource(R.string.scene_open_code_action), style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary)
            }
        }
    }
}

/** A number field that writes on Done or focus loss. */
@Composable
private fun NumberProp(
    o: SceneObject,
    key: String,
    label: String,
    actions: PropertyActions,
    modifier: Modifier = Modifier,
    min: Double? = null,
    decimals: Boolean = false,
    fallback: Double? = null,
) {
    if (o.isLocked(key)) {
        LockedProp(o, key, label, actions, modifier)
        return
    }
    val current = o.num(key) ?: fallback ?: if (key == "scale") 1.0 else 0.0
    val shown = formatNumber(current)
    var text by remember(o.index, o.name, key, shown) { mutableStateOf(shown) }
    var focused by remember { mutableStateOf(false) }
    fun commit() {
        val v = text.trim().replace(',', '.').toDoubleOrNull()
        if (v == null || !v.isFinite()) {
            text = shown
            return
        }
        var n = if (decimals) Snap.scale(v) else round(v)
        if (min != null && n < min) n = min
        if (n != current) actions.set(listOf(key to SceneOps.num(n))) else text = shown
    }
    OutlinedTextField(
        value = text,
        onValueChange = { text = it },
        label = { Text(label) },
        singleLine = true,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal, imeAction = ImeAction.Done),
        keyboardActions = KeyboardActions(onDone = { commit() }),
        modifier = modifier.fillMaxWidth().onFocusChanged {
            if (focused && !it.isFocused) commit()
            focused = it.isFocused
        },
    )
}

@Composable
private fun TextProp(o: SceneObject, actions: PropertyActions) {
    val label = stringResource(R.string.scene_prop_text)
    if (o.isLocked("text")) {
        LockedProp(o, "text", label, actions)
        return
    }
    val shown = o.text("text") ?: ""
    var text by remember(o.index, o.name, shown) { mutableStateOf(shown) }
    var focused by remember { mutableStateOf(false) }
    OutlinedTextField(
        value = text,
        onValueChange = { text = it },
        label = { Text(label) },
        minLines = 1,
        maxLines = 5,
        modifier = Modifier.fillMaxWidth().onFocusChanged {
            if (focused && !it.isFocused && text != shown) actions.set(listOf("text" to DataValue.Str(text)))
            focused = it.isFocused
        },
    )
}

@Composable
private fun ColorProp(o: SceneObject, actions: PropertyActions, key: String = "color", label: String = stringResource(R.string.scene_prop_color)) {
    if (o.isLocked(key)) {
        LockedProp(o, key, label, actions)
        return
    }
    val c = o.color(key) ?: SceneColor.White
    val transparent = o.colorIsTransparent(key)
    Row(
        Modifier
            .fillMaxWidth()
            .clip(MaterialTheme.shapes.small)
            .clickable { actions.pickColor(c, key) }
            .padding(vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(label, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
        Text(
            if (transparent) stringResource(R.string.scene_color_transparent) else c.hex,
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Spacer(Modifier.width(10.dp))
        Box(
            Modifier
                .size(28.dp)
                .clip(CircleShape)
                .then(
                    if (transparent) Modifier else Modifier.background(Color(SceneColor.channel(c.r), SceneColor.channel(c.g), SceneColor.channel(c.b))),
                )
                .border(1.dp, MaterialTheme.colorScheme.outline, CircleShape),
        )
    }
}

@Composable
private fun PictureProp(o: SceneObject, actions: PropertyActions, key: String = "picture", label: String = stringResource(R.string.scene_prop_picture)) {
    if (o.isLocked(key)) {
        LockedProp(o, key, label, actions)
        return
    }
    var open by remember { mutableStateOf(false) }
    val current = o.text(key)
    Box {
        Row(
            Modifier
                .fillMaxWidth()
                .clip(MaterialTheme.shapes.small)
                .clickable { open = true }
                .padding(vertical = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f)) {
                Text(label, style = MaterialTheme.typography.bodyLarge)
                Text(
                    current ?: stringResource(R.string.scene_picture_none),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            Icon(Icons.Filled.ArrowDropDown, null)
        }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            if (o.kind != ObjKind.Picture || key != "picture") {
                DropdownMenuItem(text = { Text(stringResource(R.string.scene_picture_none)) }, onClick = {
                    open = false
                    if (current != null) actions.set(listOf(key to DataValue.Nil))
                })
            }
            for (p in actions.pictureMenu()) {
                DropdownMenuItem(
                    text = { Text(p, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                    leadingIcon = { Icon(icon(R.drawable.ic_image), null) },
                    onClick = {
                        open = false
                        if (p != current) actions.set(listOf(key to DataValue.Str(p)))
                    },
                )
            }
            // Import sets the object's own picture; a knob picture is chosen after importing.
            if (key == "picture") {
                HorizontalDivider()
                DropdownMenuItem(
                    text = { Text(stringResource(R.string.scene_picture_import)) },
                    leadingIcon = { Icon(icon(R.drawable.ic_download), null) },
                    onClick = {
                        open = false
                        actions.importPicture()
                    },
                )
            }
        }
    }
}

@Composable
private fun RotationProp(o: SceneObject, actions: PropertyActions) {
    val label = stringResource(R.string.scene_prop_rotation)
    if (o.isLocked("rotation")) {
        LockedProp(o, "rotation", label, actions)
        return
    }
    val r = o.num("rotation") ?: 0.0
    Row(verticalAlignment = Alignment.CenterVertically) {
        NumberProp(o, "rotation", label, actions, Modifier.weight(1f))
        TooltipIconButton(stringResource(R.string.scene_rotate_left), onClick = {
            actions.set(listOf("rotation" to SceneOps.num(Snap.normalizeAngle(r - 15))))
        }) { Icon(icon(R.drawable.ic_rotate_left), null) }
        TooltipIconButton(stringResource(R.string.scene_rotate_right), onClick = {
            actions.set(listOf("rotation" to SceneOps.num(Snap.normalizeAngle(r + 15))))
        }) { Icon(icon(R.drawable.ic_rotate_right), null) }
    }
}

@Composable
private fun AlphaProp(o: SceneObject, actions: PropertyActions) {
    val label = stringResource(R.string.scene_prop_alpha)
    if (o.isLocked("alpha")) {
        LockedProp(o, "alpha", label, actions)
        return
    }
    val a = (o.num("alpha") ?: 100.0).coerceIn(0.0, 100.0)
    var value by remember(o.index, o.name, a) { mutableFloatStateOf(a.toFloat()) }
    Column {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(label, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
            Text("${round(value).toInt()}%", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        val state = remember { SliderState(value, trackRange = 0f..100f) }
        state.value = value
        Slider(
            state = state,
            onValueChange = { value = it },
            onValueChangeFinished = {
                val n = round(value.toDouble())
                if (n != a) actions.set(listOf("alpha" to SceneOps.num(n)))
            },
            modifier = Modifier.semantics { contentDescription = label },
        )
    }
}

@Composable
private fun SwitchProp(
    o: SceneObject,
    key: String,
    label: String,
    default: Boolean,
    actions: PropertyActions,
    supporting: String? = null,
) {
    if (o.isLocked(key)) {
        LockedProp(o, key, label, actions)
        return
    }
    val on = o.bool(key) ?: default
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(label, style = MaterialTheme.typography.bodyLarge)
            supporting?.let {
                Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        Switch(checked = on, onCheckedChange = { actions.set(listOf(key to DataValue.Bool(it))) })
    }
}

@Composable
private fun PhysicsProp(o: SceneObject, actions: PropertyActions) {
    val label = stringResource(R.string.scene_prop_physics)
    if (o.isLocked("type")) {
        LockedProp(o, "type", label, actions)
        return
    }
    val current = o.text("type")
    val options = listOf(
        null to stringResource(R.string.scene_physics_none),
        "dynamic" to stringResource(R.string.scene_physics_dynamic),
        "static" to stringResource(R.string.scene_physics_static),
        "kinematic" to stringResource(R.string.scene_physics_kinematic),
    )
    Column {
        Text(label, style = MaterialTheme.typography.bodyLarge)
        Spacer(Modifier.padding(2.dp))
        // ChoiceGroup stacks the buttons when a word does not fit (Ukrainian «Кінематичне»).
        ChoiceGroup(
            choices = options.map { (value, text) -> Choice(value, text) },
            selected = current,
            onSelect = { value -> if (current != value) actions.set(listOf("type" to (value?.let(DataValue::Str) ?: DataValue.Nil))) },
        )
    }
}

/**
 * The Collision field (docs/collision-editor.md §6): Automatic (no line), Rectangle, Circle,
 * a project `.mcol` file, New collision…, and Edit collision… when a file is chosen.
 */
@Composable
private fun CollisionProp(o: SceneObject, actions: PropertyActions) {
    val label = stringResource(R.string.scene_prop_collision)
    if (o.isLocked("collision")) {
        LockedProp(o, "collision", label, actions)
        return
    }
    val current = o.text("collision")
    val file = current?.takeIf { it.endsWith(".mcol", ignoreCase = true) }
    val shown = when (current) {
        null, "auto" -> stringResource(R.string.scene_collision_auto)
        "box" -> stringResource(R.string.scene_collision_box)
        "circle" -> stringResource(R.string.scene_collision_circle)
        "texture" -> stringResource(R.string.scene_collision_texture)
        "collision" -> stringResource(R.string.scene_collision_no_file)
        else -> current
    }
    var open by remember { mutableStateOf(false) }
    fun choose(v: DataValue) {
        open = false
        val now = current?.let(DataValue::Str) ?: DataValue.Nil
        if (v != now) actions.set(listOf("collision" to v))
    }
    Column {
        Box {
            Surface(
                onClick = { open = true },
                shape = MaterialTheme.shapes.small,
                color = MaterialTheme.colorScheme.surfaceContainerHighest,
                modifier = Modifier.fillMaxWidth(),
            ) {
                Row(Modifier.padding(start = 12.dp, end = 4.dp, top = 8.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text(label, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        Text(shown, style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                    Icon(Icons.Filled.ArrowDropDown, null)
                }
            }
            DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
                DropdownMenuItem(
                    text = {
                        Column {
                            Text(stringResource(R.string.scene_collision_auto))
                            Text(
                                stringResource(R.string.scene_collision_auto_hint),
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                    },
                    onClick = { choose(DataValue.Nil) },
                )
                DropdownMenuItem(
                    text = { Text(stringResource(R.string.scene_collision_box)) },
                    leadingIcon = { Icon(icon(R.drawable.ic_square), null) },
                    onClick = { choose(DataValue.Str("box")) },
                )
                DropdownMenuItem(
                    text = { Text(stringResource(R.string.scene_collision_circle)) },
                    leadingIcon = { Icon(icon(R.drawable.ic_circle), null) },
                    onClick = { choose(DataValue.Str("circle")) },
                )
                val files = actions.collisionFiles()
                if (files.isNotEmpty()) HorizontalDivider()
                for (f in files) {
                    DropdownMenuItem(
                        text = { Text(f, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                        leadingIcon = { Icon(icon(R.drawable.ic_shapes), null) },
                        onClick = { choose(DataValue.Str(f)) },
                    )
                }
                HorizontalDivider()
                DropdownMenuItem(
                    text = { Text(stringResource(R.string.scene_collision_new)) },
                    leadingIcon = { Icon(icon(R.drawable.ic_new_file), null) },
                    onClick = {
                        open = false
                        actions.newCollision()
                    },
                )
            }
        }
        if (file != null) {
            TextButton(onClick = { actions.editCollision(file) }) {
                Icon(Icons.Filled.Edit, null, Modifier.size(18.dp))
                Spacer(Modifier.width(8.dp))
                Text(stringResource(R.string.scene_collision_edit))
            }
        }
    }
}

/**
 * A Scroll's fields (docs/m15.1.md §11): background color and picture, alpha, visible,
 * fixed, direction, deadzone, fling and the objects inside.
 */
@Composable
private fun ScrollProps(o: SceneObject, actions: PropertyActions) {
    ColorProp(o, actions)
    PictureProp(o, actions)
    AlphaProp(o, actions)
    SwitchProp(o, "visible", stringResource(R.string.scene_prop_visible), true, actions)
    SwitchProp(o, "fixed", stringResource(R.string.scene_prop_fixed), false, actions, supporting = stringResource(R.string.scene_prop_fixed_hint))
    ChoiceProp(
        o, "direction", stringResource(R.string.scene_prop_direction), "vertical",
        listOf(
            "vertical" to stringResource(R.string.scene_direction_vertical),
            "horizontal" to stringResource(R.string.scene_direction_horizontal),
            "both" to stringResource(R.string.scene_direction_both),
        ),
        actions,
    )
    NumberProp(o, "deadzone", stringResource(R.string.scene_prop_deadzone), actions, min = 0.0)
    SwitchProp(o, "momentum", stringResource(R.string.scene_prop_fling), true, actions, supporting = stringResource(R.string.scene_prop_fling_hint))
    MembersProp(o, actions)
}

/**
 * A Joystick's fields (docs/m15.1.md §11): radius, type, deadzone, fixed, the base's and the
 * knob's look, alpha and visible. Width and height are the touch area.
 */
@Composable
private fun JoystickProps(o: SceneObject, actions: PropertyActions) {
    NumberProp(o, "radius", stringResource(R.string.scene_prop_radius), actions, min = 1.0)
    ChoiceProp(
        o, "type", stringResource(R.string.scene_prop_joystick_type), "fixed",
        listOf(
            "fixed" to stringResource(R.string.scene_joystick_fixed),
            "dynamic" to stringResource(R.string.scene_joystick_dynamic),
            "following" to stringResource(R.string.scene_joystick_following),
        ),
        actions,
        supporting = stringResource(R.string.scene_joystick_type_hint),
    )
    NumberProp(o, "deadzone", stringResource(R.string.scene_prop_deadzone), actions, min = 0.0)
    SwitchProp(o, "fixed", stringResource(R.string.scene_prop_fixed), false, actions, supporting = stringResource(R.string.scene_prop_fixed_hint))
    ColorProp(o, actions, "color", stringResource(R.string.scene_prop_base_color))
    PictureProp(o, actions, "picture", stringResource(R.string.scene_prop_base_picture))
    ColorProp(o, actions, "knob.color", stringResource(R.string.scene_prop_knob_color))
    PictureProp(o, actions, "knob.picture", stringResource(R.string.scene_prop_knob_picture))
    // Not set: the knob's diameter is the radius.
    NumberProp(o, "knob.size", stringResource(R.string.scene_prop_knob_size), actions, min = 1.0, fallback = o.num("radius"))
    AlphaProp(o, actions)
    SwitchProp(o, "visible", stringResource(R.string.scene_prop_visible), true, actions)
}

/** A choice of words written bare (`direction`, a joystick's `type`), as segmented buttons. */
@Composable
private fun ChoiceProp(
    o: SceneObject,
    key: String,
    label: String,
    default: String,
    options: List<Pair<String, String>>,
    actions: PropertyActions,
    supporting: String? = null,
) {
    if (o.isLocked(key)) {
        LockedProp(o, key, label, actions)
        return
    }
    val current = o.text(key) ?: default
    Column {
        Text(label, style = MaterialTheme.typography.bodyLarge)
        Spacer(Modifier.padding(2.dp))
        ChoiceGroup(
            choices = options.map { (value, text) -> Choice(value, text) },
            selected = current,
            onSelect = { value -> if (current != value) actions.set(listOf(key to DataValue.Str(value))) },
        )
        supporting?.let {
            Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(top = 4.dp))
        }
    }
}

/** "Objects inside" of a scroll: the names as chips and "Choose…" (docs/m15.1.md §11). */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun MembersProp(o: SceneObject, actions: PropertyActions) {
    val label = stringResource(R.string.scene_prop_objects)
    if (o.isLocked("objects")) {
        LockedProp(o, "objects", label, actions)
        return
    }
    val names = ScrollMembers.current(o)
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(label, style = MaterialTheme.typography.bodyLarge)
        if (names.isEmpty()) {
            Text(stringResource(R.string.scene_objects_none), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        } else {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                for (n in names) {
                    Surface(shape = MaterialTheme.shapes.small, color = MaterialTheme.colorScheme.secondaryContainer) {
                        Text(
                            n,
                            style = MaterialTheme.typography.labelLarge,
                            color = MaterialTheme.colorScheme.onSecondaryContainer,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.padding(horizontal = 10.dp, vertical = 6.dp),
                        )
                    }
                }
            }
        }
        OutlinedButton(onClick = actions::chooseMembers) { Text(stringResource(R.string.scene_objects_choose)) }
    }
}

/** The camera's panel: X, Y, Zoom and Delete (§2.6). */
@Composable
fun CameraPanel(camera: CameraInfo, onSet: (List<Pair<String, DataValue>>) -> Unit, onDelete: () -> Unit, onOpenCode: (Int) -> Unit, modifier: Modifier = Modifier) {
    Column(
        modifier
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 16.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Text(stringResource(R.string.scene_camera), style = MaterialTheme.typography.titleMedium)
        if (camera.locked) {
            Surface(onClick = { camera.line?.let(onOpenCode) }, color = MaterialTheme.colorScheme.surfaceContainer, shape = MaterialTheme.shapes.medium) {
                Text(stringResource(R.string.scene_camera_locked), style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(12.dp))
            }
            return@Column
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            CameraNumber(stringResource(R.string.scene_prop_x), camera.x, Modifier.weight(1f)) { onSet(listOf("x" to SceneOps.num(round(it)))) }
            CameraNumber(stringResource(R.string.scene_prop_y), camera.y, Modifier.weight(1f)) { onSet(listOf("y" to SceneOps.num(round(it)))) }
        }
        CameraNumber(stringResource(R.string.scene_prop_zoom), camera.zoom, Modifier) {
            if (it > 0) onSet(listOf("zoom" to SceneOps.num(round(it * 100) / 100)))
        }
        OutlinedButton(onClick = onDelete) { Text(stringResource(R.string.scene_camera_delete)) }
    }
}

@Composable
private fun CameraNumber(label: String, value: Double, modifier: Modifier, onCommit: (Double) -> Unit) {
    val shown = formatNumber(value)
    var text by remember(shown) { mutableStateOf(shown) }
    var focused by remember { mutableStateOf(false) }
    fun commit() {
        val v = text.trim().replace(',', '.').toDoubleOrNull()
        if (v == null || !v.isFinite() || formatNumber(v) == shown) text = shown else onCommit(v)
    }
    OutlinedTextField(
        value = text,
        onValueChange = { text = it },
        label = { Text(label) },
        singleLine = true,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal, imeAction = ImeAction.Done),
        keyboardActions = KeyboardActions(onDone = { commit() }),
        modifier = modifier.fillMaxWidth().onFocusChanged {
            if (focused && !it.isFocused) commit()
            focused = it.isFocused
        },
    )
    LaunchedEffect(shown) { text = shown }
}
