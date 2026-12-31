package com.crashbit.pvpccheap4.ui.screens.account

import android.Manifest
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.location.Location
import android.net.Uri
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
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
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.hilt.lifecycle.viewmodel.compose.hiltViewModel
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.ViewModel
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import androidx.lifecycle.viewModelScope
import com.crashbit.pvpccheap4.R
import com.crashbit.pvpccheap4.data.model.Phone
import com.crashbit.pvpccheap4.data.model.Presence
import com.crashbit.pvpccheap4.data.repository.HomeRepository
import com.crashbit.pvpccheap4.data.repository.Result
import com.crashbit.pvpccheap4.presence.HomePresence
import com.crashbit.pvpccheap4.presence.SleepRisk
import com.crashbit.pvpccheap4.presence.WatchedHome
import dagger.hilt.android.lifecycle.HiltViewModel
import dagger.hilt.android.qualifiers.ApplicationContext
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import javax.inject.Inject

/** The home's point on the map, before saving it */
data class HomePoint(
    val latitude: Double,
    val longitude: Double,
    /** The home to correct; null when adding this phone */
    val home: WatchedHome? = null
)

data class PresenceUiState(
    val presence: Presence? = null,
    val sleepRisks: List<SleepRisk> = emptyList(),
    val isWorking: Boolean = false,
    val point: HomePoint? = null,
    val message: String? = null
)

@HiltViewModel
class PresenceViewModel @Inject constructor(
    @ApplicationContext private val context: Context,
    private val homePresence: HomePresence,
    private val homeRepository: HomeRepository
) : ViewModel() {
    private val _uiState = MutableStateFlow(PresenceUiState())
    val uiState: StateFlow<PresenceUiState> = _uiState.asStateFlow()
    val watchedHomes = homePresence.homes

    init {
        viewModelScope.launch {
            homeRepository.switches.collect {
                _uiState.value = _uiState.value.copy(presence = null)
                reload()
            }
        }
    }

    /** The home on screen; asks the server when it is not known yet */
    private suspend fun homeId(): Int? {
        if (homeRepository.current.first() == null) homeRepository.refresh()
        return homeRepository.current.first()?.id
    }

    private suspend fun inHome(action: suspend (homeId: Int) -> Result<Unit>): Result<Unit> =
        homeId()?.let { action(it) } ?: Result.Error(context.getString(R.string.home_error_load))

    /** Also when coming back from the settings */
    fun load() {
        _uiState.value = _uiState.value.copy(sleepRisks = HomePresence.sleepRisks(context))
        viewModelScope.launch { reload() }
    }

    private suspend fun reload() {
        (homePresence.getPresence() as? Result.Success)?.let {
            _uiState.value = _uiState.value.copy(presence = it.data)
        }
    }

    private fun run(success: Int, action: suspend () -> Result<Unit>) {
        viewModelScope.launch {
            _uiState.value = _uiState.value.copy(isWorking = true)
            val message = when (val result = action()) {
                is Result.Error -> result.message
                else -> context.getString(success)
            }
            reload()
            _uiState.value = _uiState.value.copy(isWorking = false, message = message)
        }
    }

    /** Proposes where the phone is now; the user checks it on the map before adding it */
    fun add() {
        viewModelScope.launch {
            _uiState.value = _uiState.value.copy(isWorking = true)
            _uiState.value = when (val here = homePresence.locate()) {
                is Result.Success ->
                    _uiState.value.copy(isWorking = false, point = HomePoint(here.data.latitude, here.data.longitude))
                is Result.Error -> _uiState.value.copy(isWorking = false, message = here.message)
                is Result.Loading -> _uiState.value
            }
        }
    }

    fun showPoint(home: WatchedHome) {
        _uiState.value = _uiState.value.copy(point = HomePoint(home.latitude, home.longitude, home))
    }

    fun closePoint() {
        _uiState.value = _uiState.value.copy(point = null)
    }

    fun savePoint(latitude: Double, longitude: Double) {
        val point = _uiState.value.point ?: return
        closePoint()
        if (point.home != null) {
            run(R.string.presence_point_saved) { homePresence.move(point.home, latitude, longitude) }
        } else {
            // The phone is where the map opened
            val meters = FloatArray(1)
            Location.distanceBetween(point.latitude, point.longitude, latitude, longitude, meters)
            run(R.string.presence_enabled) {
                inHome { homePresence.enable(it, latitude, longitude, atHome = meters[0] <= HomePresence.RADIUS_METERS) }
            }
        }
    }

    fun remove(phone: Phone) = run(R.string.presence_removed) {
        inHome { homePresence.remove(it, phone.installationId) }
    }

    fun consumeMessage() {
        _uiState.value = _uiState.value.copy(message = null)
    }
}

/** The phones that tell whether somebody is at home, and the button to add this one */
@Composable
fun PresenceCard(onMessage: suspend (String) -> Unit, viewModel: PresenceViewModel = hiltViewModel()) {
    val uiState by viewModel.uiState.collectAsStateWithLifecycle()
    val watchedHomes by viewModel.watchedHomes.collectAsStateWithLifecycle(initialValue = emptyList())
    val context = LocalContext.current
    var showDisclosure by remember { mutableStateOf(false) }
    var showSettings by remember { mutableStateOf(false) }

    val lifecycleOwner = LocalLifecycleOwner.current
    LaunchedEffect(lifecycleOwner) {
        lifecycleOwner.repeatOnLifecycle(Lifecycle.State.RESUMED) { viewModel.load() }
    }
    LaunchedEffect(uiState.message) {
        uiState.message?.let {
            viewModel.consumeMessage()
            onMessage(it)
        }
    }

    // Android asks in two steps: first the precise location, then "Allow all the time"
    val backgroundLauncher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        if (HomePresence.hasPermissions(context)) viewModel.add() else showSettings = true
    }
    val locationLauncher = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        if (HomePresence.hasPreciseLocation(context)) {
            backgroundLauncher.launch(Manifest.permission.ACCESS_BACKGROUND_LOCATION)
        } else {
            showSettings = true
        }
    }

    val phones = uiState.presence?.phones.orEmpty()
    fun isThisPhone(phone: Phone) = watchedHomes.any { it.installationId == phone.installationId }
    // Whose each one is, once there are phones of several people
    val showOwner = phones.distinctBy { it.username }.size > 1
    SettingsCard(
        title = stringResource(R.string.presence_title),
        text = stringResource(
            when {
                phones.isEmpty() -> R.string.presence_text_empty
                uiState.presence?.nobodyHome == true -> R.string.presence_text_away
                else -> R.string.presence_text_home
            }
        )
    ) {
        phones.forEach { phone ->
            PhoneRow(
                phone = phone,
                isThisPhone = isThisPhone(phone),
                showOwner = showOwner,
                enabled = !uiState.isWorking,
                onRemove = { viewModel.remove(phone) }
            )
        }
        watchedHomes.find { home -> phones.any { it.installationId == home.installationId } }?.let { home ->
            OutlinedButton(onClick = { viewModel.showPoint(home) }, enabled = !uiState.isWorking) {
                Text(stringResource(R.string.presence_point_show))
            }
        }
        if (phones.any(::isThisPhone)) {
            uiState.sleepRisks.forEach { risk ->
                SleepWarning(risk, onOpenSettings = {
                    if (risk == SleepRisk.DATA) openDataSettings(context) else openAppSettings(context)
                })
            }
        }
        if (uiState.isWorking) {
            CircularProgressIndicator(Modifier.size(24.dp))
        } else if (uiState.presence != null && phones.none(::isThisPhone)) {
            OutlinedButton(onClick = {
                if (HomePresence.hasPermissions(context)) viewModel.add() else showDisclosure = true
            }) { Text(stringResource(R.string.presence_add)) }
            Text(
                stringResource(R.string.presence_add_hint),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
        }
    }

    uiState.point?.let {
        HomePointDialog(it.latitude, it.longitude, onDismiss = viewModel::closePoint, onSave = viewModel::savePoint)
    }

    // Google Play wants this said, in the app, before Android asks for the permission
    if (showDisclosure) {
        AlertDialog(
            onDismissRequest = { showDisclosure = false },
            title = { Text(stringResource(R.string.presence_disclosure_title)) },
            text = {
                Text(
                    stringResource(R.string.presence_disclosure_text),
                    modifier = Modifier.verticalScroll(rememberScrollState())
                )
            },
            confirmButton = {
                TextButton(onClick = {
                    showDisclosure = false
                    locationLauncher.launch(
                        arrayOf(Manifest.permission.ACCESS_FINE_LOCATION, Manifest.permission.ACCESS_COARSE_LOCATION)
                    )
                }) { Text(stringResource(R.string.presence_disclosure_accept)) }
            },
            dismissButton = {
                TextButton(onClick = { showDisclosure = false }) { Text(stringResource(R.string.presence_disclosure_decline)) }
            }
        )
    }

    if (showSettings) {
        AlertDialog(
            onDismissRequest = { showSettings = false },
            title = { Text(stringResource(R.string.presence_settings_title)) },
            text = { Text(stringResource(R.string.presence_settings_text)) },
            confirmButton = {
                TextButton(onClick = {
                    showSettings = false
                    openAppSettings(context)
                }) { Text(stringResource(R.string.presence_settings_open)) }
            },
            dismissButton = {
                TextButton(onClick = { showSettings = false }) { Text(stringResource(R.string.account_cancel)) }
            }
        )
    }
}

private fun openAppSettings(context: Context) = context.startActivity(
    Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", context.packageName, null))
)

/** The page of this app with the "Background data" switch */
private fun openDataSettings(context: Context) = try {
    context.startActivity(
        Intent(
            Settings.ACTION_IGNORE_BACKGROUND_DATA_RESTRICTIONS_SETTINGS,
            Uri.fromParts("package", context.packageName, null)
        )
    )
} catch (_: ActivityNotFoundException) {
    openAppSettings(context)
}

/** Android could stop this phone from reporting: what to change, and where */
@Composable
private fun SleepWarning(risk: SleepRisk, onOpenSettings: () -> Unit) {
    Text(
        stringResource(
            when (risk) {
                SleepRisk.BATTERY -> R.string.presence_sleep_battery
                SleepRisk.DATA -> R.string.presence_sleep_data
                SleepRisk.UNUSED -> R.string.presence_sleep_unused
            }
        ),
        style = MaterialTheme.typography.bodyMedium,
        color = MaterialTheme.colorScheme.error
    )
    OutlinedButton(onClick = onOpenSettings) { Text(stringResource(R.string.presence_settings_open)) }
}

@Composable
private fun PhoneRow(phone: Phone, isThisPhone: Boolean, showOwner: Boolean, enabled: Boolean, onRemove: () -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(
                if (isThisPhone) stringResource(R.string.presence_this_phone, phone.name) else phone.name,
                style = MaterialTheme.typography.bodyLarge
            )
            if (showOwner) {
                Text(phone.username, style = MaterialTheme.typography.bodyMedium)
            }
            // "2026-12-29T13:05:00.123" → "29/12 13:05"
            val date = phone.seenAt.substringBefore('T').split('-').drop(1).reversed().joinToString("/")
            val time = phone.seenAt.substringAfter('T').take(5)
            Text(
                stringResource(if (phone.atHome) R.string.presence_phone_home else R.string.presence_phone_away, "$date $time"),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
            if (phone.silent) {
                Text(
                    stringResource(R.string.presence_phone_silent),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.error
                )
            }
        }
        if (phone.removable) {
            IconButton(onClick = onRemove, enabled = enabled) {
                Icon(
                    painterResource(R.drawable.ic_delete),
                    contentDescription = stringResource(R.string.presence_remove, phone.name),
                    tint = MaterialTheme.colorScheme.error
                )
            }
        }
    }
}
