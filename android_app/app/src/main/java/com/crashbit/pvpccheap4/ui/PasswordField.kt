package com.crashbit.pvpccheap4.ui

import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.material3.OutlinedSecureTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType

/**
 * Password input on the modern SecureTextField (state-based; the VisualTransformation
 * flavour is deprecated). Keeps the String/onValueChange shape the screens already use.
 */
@Composable
fun PasswordField(
    value: String,
    onValueChange: (String) -> Unit,
    label: String,
    modifier: Modifier = Modifier,
    isError: Boolean = false,
    supportingText: String? = null,
    placeholder: String? = null,
    imeAction: ImeAction = ImeAction.Done,
) {
    val state = rememberTextFieldState(value)
    val latestOnValueChange by rememberUpdatedState(onValueChange)

    // Last text the field reported: an echo of it must not be written back, or fast
    // typing loses characters (the echo arrives after newer keystrokes)
    val lastReported = remember { arrayOf(value) }

    // Field -> caller
    LaunchedEffect(state) {
        snapshotFlow { state.text.toString() }.collect {
            lastReported[0] = it
            latestOnValueChange(it)
        }
    }
    // Caller -> field, only for changes made outside (e.g. a form reset)
    LaunchedEffect(value) {
        if (value != lastReported[0] && state.text.toString() != value) {
            lastReported[0] = value
            state.setTextAndPlaceCursorAtEnd(value)
        }
    }

    OutlinedSecureTextField(
        state = state,
        modifier = modifier,
        label = { Text(label) },
        placeholder = placeholder?.let { { Text(it) } },
        supportingText = supportingText?.let { { Text(it) } },
        isError = isError,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, imeAction = imeAction),
    )
}
