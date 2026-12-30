package com.crashbit.pvpccheap4.ui.screens.homes

import android.content.Context
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExposedDropdownMenu
import androidx.compose.material3.ExposedDropdownMenuAnchorType
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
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
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.hilt.lifecycle.viewmodel.compose.hiltViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.crashbit.pvpccheap4.R
import com.crashbit.pvpccheap4.data.model.HomeInfo

/** Its name; without one, "My home" or "Anna's home" */
fun HomeInfo.displayName(context: Context): String = when {
    name.isNotEmpty() -> name
    isOwner -> context.getString(R.string.home_default_name)
    else -> context.getString(R.string.home_name_of, owner)
}

/** Title of a screen about one home: with several, below it says which and lets change it */
@Composable
fun HomeTitle(title: String, viewModel: HomesViewModel = hiltViewModel()) {
    val homes by viewModel.homes.collectAsStateWithLifecycle()
    val current by viewModel.current.collectAsStateWithLifecycle()
    val context = LocalContext.current
    var expanded by remember { mutableStateOf(false) }

    LaunchedEffect(Unit) { viewModel.load() }

    Column {
        Text(title, maxLines = 1, overflow = TextOverflow.Ellipsis)
        current?.takeIf { homes.size > 1 }?.let { home ->
            Box {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    modifier = Modifier.clickable(onClickLabel = stringResource(R.string.home_change)) { expanded = true }
                ) {
                    Text(
                        home.displayName(context),
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.primary,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                    Icon(
                        painterResource(R.drawable.ic_arrow_drop_down),
                        contentDescription = null,
                        tint = MaterialTheme.colorScheme.primary
                    )
                }
                DropdownMenu(expanded = expanded, onDismissRequest = { expanded = false }) {
                    homes.forEach { option ->
                        DropdownMenuItem(
                            text = { Text(option.displayName(context)) },
                            leadingIcon = {
                                Icon(
                                    painterResource(if (option.id == home.id) R.drawable.ic_home_fill else R.drawable.ic_home),
                                    contentDescription = null
                                )
                            },
                            onClick = {
                                expanded = false
                                viewModel.select(option)
                            }
                        )
                    }
                }
            }
        }
    }
}

/** Form field to choose one of [homes] */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun HomeDropdown(
    homes: List<HomeInfo>,
    selected: HomeInfo?,
    onSelect: (HomeInfo) -> Unit,
    modifier: Modifier = Modifier
) {
    val context = LocalContext.current
    var expanded by remember { mutableStateOf(false) }
    ExposedDropdownMenuBox(expanded = expanded, onExpandedChange = { expanded = it }, modifier = modifier) {
        OutlinedTextField(
            value = selected?.displayName(context).orEmpty(),
            onValueChange = {},
            readOnly = true,
            label = { Text(stringResource(R.string.home_label)) },
            trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(expanded = expanded) },
            modifier = Modifier
                .menuAnchor(ExposedDropdownMenuAnchorType.PrimaryNotEditable)
                .fillMaxWidth()
        )
        ExposedDropdownMenu(expanded = expanded, onDismissRequest = { expanded = false }) {
            homes.forEach { home ->
                DropdownMenuItem(
                    text = { Text(home.displayName(context)) },
                    onClick = {
                        expanded = false
                        onSelect(home)
                    }
                )
            }
        }
    }
}
