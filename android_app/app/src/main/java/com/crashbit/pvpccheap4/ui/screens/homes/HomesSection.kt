package com.crashbit.pvpccheap4.ui.screens.homes

import android.content.Intent
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import androidx.hilt.lifecycle.viewmodel.compose.hiltViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.crashbit.pvpccheap4.R
import com.crashbit.pvpccheap4.data.model.HomeInfo
import com.crashbit.pvpccheap4.data.model.HomeInvite
import com.crashbit.pvpccheap4.data.model.HomeMember
import com.crashbit.pvpccheap4.ui.screens.account.SettingsCard

private const val MAX_NAME = 40

/** What to confirm or write before doing it */
private sealed interface HomeDialog {
    data object Create : HomeDialog
    data object Join : HomeDialog
    data class Rename(val home: HomeInfo) : HomeDialog
    data class Delete(val home: HomeInfo) : HomeDialog
    data class Leave(val home: HomeInfo) : HomeDialog
    data class RemoveMember(val home: HomeInfo, val member: HomeMember) : HomeDialog
}

/** The user's homes, the people in each, and how to add more. [userId]: to leave a shared one */
@Composable
fun HomesSection(userId: Int?, onMessage: suspend (String) -> Unit, viewModel: HomesViewModel = hiltViewModel()) {
    val homes by viewModel.homes.collectAsStateWithLifecycle()
    val uiState by viewModel.uiState.collectAsStateWithLifecycle()
    var dialog by remember { mutableStateOf<HomeDialog?>(null) }
    val enabled = !uiState.isWorking

    LaunchedEffect(Unit) { viewModel.load() }
    LaunchedEffect(uiState.message) {
        uiState.message?.let {
            viewModel.consumeMessage()
            onMessage(it)
        }
    }

    homes.forEach { home ->
        HomeCard(
            home = home,
            canDelete = home.devices == 0 && homes.count { it.isOwner } > 1,
            canLeave = userId != null,
            enabled = enabled,
            onInvite = { viewModel.invite(home) },
            onDialog = { dialog = it }
        )
    }

    SettingsCard(title = stringResource(R.string.home_more_title), text = stringResource(R.string.home_more_text)) {
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedButton(onClick = { dialog = HomeDialog.Join }, enabled = enabled) {
                Text(stringResource(R.string.home_have_code))
            }
            OutlinedButton(onClick = { dialog = HomeDialog.Create }, enabled = enabled) {
                Text(stringResource(R.string.home_add))
            }
        }
    }

    uiState.invite?.let { (home, invite) -> InviteDialog(home, invite, onDismiss = viewModel::inviteShown) }

    val close = { dialog = null }
    val context = LocalContext.current
    when (val open = dialog) {
        null -> {}
        HomeDialog.Create -> TextDialog(
            title = R.string.home_add,
            text = R.string.home_add_text,
            label = R.string.home_name,
            confirm = R.string.home_save,
            onDismiss = close,
            onConfirm = viewModel::create
        )
        HomeDialog.Join -> TextDialog(
            title = R.string.home_have_code,
            text = R.string.home_join_text,
            label = R.string.home_code,
            confirm = R.string.home_join,
            capitalization = KeyboardCapitalization.Characters,
            onDismiss = close,
            onConfirm = viewModel::join
        )
        is HomeDialog.Rename -> TextDialog(
            title = R.string.home_rename,
            text = null,
            label = R.string.home_name,
            confirm = R.string.home_save,
            initial = open.home.displayName(context),
            onDismiss = close,
            onConfirm = { viewModel.rename(open.home, it) }
        )
        is HomeDialog.Delete -> ConfirmDialog(
            title = stringResource(R.string.home_delete_title, open.home.displayName(context)),
            text = stringResource(R.string.home_delete_text),
            confirm = R.string.home_delete,
            onDismiss = close,
            onConfirm = { viewModel.delete(open.home) }
        )
        is HomeDialog.Leave -> ConfirmDialog(
            title = stringResource(R.string.home_leave_title, open.home.displayName(context)),
            text = stringResource(R.string.home_leave_text),
            confirm = R.string.home_leave,
            onDismiss = close,
            onConfirm = { userId?.let { viewModel.leave(open.home, it) } }
        )
        is HomeDialog.RemoveMember -> ConfirmDialog(
            title = stringResource(R.string.home_remove_member_title, open.member.username),
            text = stringResource(R.string.home_remove_member_text, open.home.displayName(context)),
            confirm = R.string.home_remove_member_confirm,
            onDismiss = close,
            onConfirm = { viewModel.removeMember(open.home, open.member) }
        )
    }
}

@Composable
private fun HomeCard(
    home: HomeInfo,
    canDelete: Boolean,
    canLeave: Boolean,
    enabled: Boolean,
    onInvite: () -> Unit,
    onDialog: (HomeDialog) -> Unit
) {
    val devices = pluralStringResource(R.plurals.home_devices, home.devices, home.devices)
    SettingsCard(
        title = home.displayName(LocalContext.current),
        text = if (home.isOwner) devices else stringResource(R.string.home_shared_by, home.owner, devices)
    ) {
        if (home.isOwner) {
            home.members.forEach { member ->
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(member.username, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
                    IconButton(onClick = { onDialog(HomeDialog.RemoveMember(home, member)) }, enabled = enabled) {
                        Icon(
                            painterResource(R.drawable.ic_delete),
                            contentDescription = stringResource(R.string.home_remove_member, member.username),
                            tint = MaterialTheme.colorScheme.error
                        )
                    }
                }
            }
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button(onClick = onInvite, enabled = enabled) { Text(stringResource(R.string.home_invite)) }
                OutlinedButton(onClick = { onDialog(HomeDialog.Rename(home)) }, enabled = enabled) {
                    Text(stringResource(R.string.home_rename))
                }
                if (canDelete) {
                    OutlinedButton(onClick = { onDialog(HomeDialog.Delete(home)) }, enabled = enabled) {
                        Text(stringResource(R.string.home_delete), color = MaterialTheme.colorScheme.error)
                    }
                }
            }
        } else if (canLeave) {
            OutlinedButton(onClick = { onDialog(HomeDialog.Leave(home)) }, enabled = enabled) {
                Text(stringResource(R.string.home_leave), color = MaterialTheme.colorScheme.error)
            }
        }
    }
}

@Composable
private fun InviteDialog(home: HomeInfo, invite: HomeInvite, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val code = invite.code.chunked(4).joinToString("-")
    // "2026-12-31T19:05:00" → "31/12 19:05"
    val until = invite.expiresAt.substringBefore('T').split('-').drop(1).reversed().joinToString("/") +
        " " + invite.expiresAt.substringAfter('T').take(5)
    val message = stringResource(R.string.home_invite_message, home.displayName(context), code, until)
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.home_invite_title)) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                SelectionContainer { Text(code, style = MaterialTheme.typography.headlineMedium) }
                Text(stringResource(R.string.home_invite_text, until))
            }
        },
        confirmButton = {
            TextButton(onClick = {
                val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, message)
                context.startActivity(Intent.createChooser(send, null))
            }) { Text(stringResource(R.string.home_invite_send)) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.account_close)) } }
    )
}

@Composable
private fun TextDialog(
    title: Int,
    text: Int?,
    label: Int,
    confirm: Int,
    onDismiss: () -> Unit,
    onConfirm: (String) -> Unit,
    initial: String = "",
    capitalization: KeyboardCapitalization = KeyboardCapitalization.Sentences
) {
    var value by remember { mutableStateOf(initial) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(title)) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                text?.let { Text(stringResource(it)) }
                OutlinedTextField(
                    value = value,
                    onValueChange = { value = it.take(MAX_NAME) },
                    label = { Text(stringResource(label)) },
                    singleLine = true,
                    keyboardOptions = KeyboardOptions(capitalization = capitalization),
                    modifier = Modifier.fillMaxWidth()
                )
            }
        },
        confirmButton = {
            TextButton(
                onClick = {
                    onDismiss()
                    onConfirm(value.trim())
                },
                enabled = value.isNotBlank()
            ) { Text(stringResource(confirm)) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.account_cancel)) } }
    )
}

@Composable
private fun ConfirmDialog(title: String, text: String, confirm: Int, onDismiss: () -> Unit, onConfirm: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = { Text(text) },
        confirmButton = {
            TextButton(onClick = {
                onDismiss()
                onConfirm()
            }) { Text(stringResource(confirm), color = MaterialTheme.colorScheme.error) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.account_cancel)) } }
    )
}
