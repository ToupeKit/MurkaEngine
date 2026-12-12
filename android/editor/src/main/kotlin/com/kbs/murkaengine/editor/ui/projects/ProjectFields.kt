package com.kbs.murkaengine.editor.ui.projects

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.painter.Painter
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.editor.project.FpsSlider
import com.kbs.murkaengine.editor.project.Orientation
import com.kbs.murkaengine.editor.project.PackageName
import com.kbs.murkaengine.editor.ui.components.Choice
import com.kbs.murkaengine.editor.ui.components.ChoiceGroup
import com.kbs.murkaengine.editor.ui.components.icon

/** The message of a package check: the problem (an error) or the first warning. */
@Composable
fun packageMessage(id: String, result: PackageName.Result): String? {
    val shown = if (id.length > 60) id.take(60) + "…" else id
    result.problem?.let { p ->
        return when (p) {
            PackageName.Problem.Empty -> stringResource(R.string.package_error_empty)
            PackageName.Problem.HasSpace -> stringResource(R.string.package_error_space, shown)
            PackageName.Problem.Reserved -> stringResource(R.string.package_error_reserved, shown)
            PackageName.Problem.OnePart -> stringResource(R.string.package_error_one_part, shown)
            PackageName.Problem.EmptyPart -> stringResource(R.string.package_error_empty_part, shown)
            is PackageName.Problem.BadChar -> stringResource(R.string.package_error_bad_char, shown, p.char)
            is PackageName.Problem.BadStart -> stringResource(R.string.package_error_bad_start, shown, p.part)
            is PackageName.Problem.TooLong -> pluralStringResource(R.plurals.package_error_too_long, p.length, shown, p.length, PackageName.MAX_LENGTH)
        }
    }
    return when (val w = result.warnings.firstOrNull()) {
        null -> null
        PackageName.Warning.ComExample -> stringResource(R.string.package_warning_example, shown, PackageName.EXAMPLE)
        is PackageName.Warning.JavaKeyword -> stringResource(R.string.package_warning_keyword, shown, w.word, PackageName.EXAMPLE)
        PackageName.Warning.Uppercase -> stringResource(R.string.package_warning_uppercase, shown)
    }
}

/** A titled card that holds one form field (the editor's form layout). */
@Composable
fun FieldCard(title: String, iconPainter: Painter, modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    Surface(
        modifier = modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.large,
        color = MaterialTheme.colorScheme.surfaceContainer,
    ) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Icon(iconPainter, null, Modifier.size(20.dp), tint = MaterialTheme.colorScheme.primary)
                Spacer(Modifier.size(12.dp))
                Text(title, style = MaterialTheme.typography.titleSmall)
            }
            content()
        }
    }
}

@Composable
fun NameField(
    value: String,
    onChange: (String) -> Unit,
    label: String,
    modifier: Modifier = Modifier,
    showErrors: Boolean = true,
) {
    val empty = value.isBlank() && showErrors
    OutlinedTextField(
        value = value,
        onValueChange = { onChange(it.replace("\n", "")) },
        label = { Text(label) },
        singleLine = true,
        isError = empty,
        supportingText = if (empty) {
            { Text(stringResource(R.string.create_name_empty)) }
        } else {
            null
        },
        keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences, imeAction = ImeAction.Next),
        modifier = modifier.fillMaxWidth(),
    )
}

@Composable
fun PackageField(
    value: String,
    onChange: (String) -> Unit,
    modifier: Modifier = Modifier,
    showErrors: Boolean = true,
) {
    val checked = PackageName.check(value)
    // Until the user touched the field (or pressed Create), a problem is not shown as an error.
    val result = if (showErrors) checked else checked.copy(problem = null)
    val message = if (showErrors || checked.isValid) packageMessage(value, checked) else null
    OutlinedTextField(
        value = value,
        onValueChange = { onChange(it.replace("\n", "")) },
        label = { Text(stringResource(R.string.create_package)) },
        placeholder = { Text(PackageName.EXAMPLE) },
        singleLine = true,
        isError = !result.isValid,
        supportingText = {
            Text(message ?: stringResource(R.string.package_hint))
        },
        keyboardOptions = KeyboardOptions(
            capitalization = KeyboardCapitalization.None,
            autoCorrectEnabled = false,
            keyboardType = KeyboardType.Uri,
            imeAction = ImeAction.Done,
        ),
        modifier = modifier.fillMaxWidth(),
    )
}

@Composable
fun OrientationChoice(value: Orientation, onChange: (Orientation) -> Unit) {
    Column {
        ChoiceGroup(
            choices = listOf(
                Choice(Orientation.Landscape, stringResource(R.string.orientation_landscape), icon(R.drawable.ic_landscape)),
                Choice(Orientation.Portrait, stringResource(R.string.orientation_portrait), icon(R.drawable.ic_portrait)),
                Choice(Orientation.Auto, stringResource(R.string.orientation_auto), icon(R.drawable.ic_screen_rotation)),
            ),
            selected = value,
            onSelect = onChange,
        )
        if (value == Orientation.Auto) {
            Text(
                stringResource(R.string.orientation_auto_hint),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(top = 8.dp),
            )
        }
    }
}

/** The max-FPS slider: 10..144, then "Unlimited". [position] is a slider position. */
@Composable
fun FpsField(position: Float, onChange: (Float) -> Unit, onChangeFinished: () -> Unit = {}) {
    val fps = FpsSlider.fpsAt(position)
    val label = if (fps == FpsSlider.UNLIMITED) {
        stringResource(R.string.fps_unlimited)
    } else {
        stringResource(R.string.fps_value, fps)
    }
    Column {
        Text(label, style = MaterialTheme.typography.headlineSmall, color = MaterialTheme.colorScheme.primary)
        val state = remember { SliderState(position, steps = 0, trackRange = FpsSlider.range) }
        state.value = position
        Slider(
            state = state,
            // Whole positions only; a continuous track (no 135 tick marks).
            onValueChange = { onChange(Math.round(it).toFloat()) },
            onValueChangeFinished = onChangeFinished,
            modifier = Modifier.semantics { stateDescription = label },
        )
        Row(Modifier.fillMaxWidth()) {
            Text(FpsSlider.MIN.toString(), style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Spacer(Modifier.weight(1f))
            Text(stringResource(R.string.fps_unlimited), style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}
