package com.crashbit.pvpccheap4.ui.screens.account

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.provider.Settings
import com.crashbit.pvpccheap4.ads.AdsViewModel
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.hilt.lifecycle.viewmodel.compose.hiltViewModel
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import com.crashbit.pvpccheap4.BuildConfig
import com.crashbit.pvpccheap4.R
import com.crashbit.pvpccheap4.alerts.AlertsWorker
import com.crashbit.pvpccheap4.data.model.Tariff
import com.crashbit.pvpccheap4.data.model.Zone
import com.crashbit.pvpccheap4.ui.screens.homes.HomeTitle
import com.crashbit.pvpccheap4.ui.screens.homes.HomesViewModel
import com.crashbit.pvpccheap4.ui.screens.homes.displayName

/** The pages of the account menu */
enum class AccountSection(@param:StringRes val title: Int, @param:DrawableRes val icon: Int) {
    HOMES(R.string.account_menu_homes, R.drawable.ic_group),
    PRESENCE(R.string.presence_title, R.drawable.ic_home),
    TARIFF(R.string.account_menu_tariff, R.drawable.ic_euro),
    PLAN(R.string.account_menu_plan, R.drawable.ic_star),
    SECURITY(R.string.account_menu_security, R.drawable.ic_lock),
    ALERTS(R.string.account_menu_alerts, R.drawable.ic_notifications),
    HELP(R.string.help_title, R.drawable.ic_help),
    LEGAL(R.string.account_menu_legal, R.drawable.ic_info);

    /** About the home chosen in the title, not about the user */
    val isAboutHome get() = this == PRESENCE || this == TARIFF
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AccountMenuScreen(
    onNavigateBack: () -> Unit,
    onOpen: (AccountSection) -> Unit,
    onLogout: () -> Unit,
    viewModel: AccountViewModel = hiltViewModel(),
    homesViewModel: HomesViewModel = hiltViewModel(),
    adsViewModel: AdsViewModel = hiltViewModel()
) {
    val adPrivacyOptions by adsViewModel.ads.privacyOptionsRequired.collectAsStateWithLifecycle()
    val uiState by viewModel.uiState.collectAsStateWithLifecycle()
    val userName by viewModel.userName.collectAsStateWithLifecycle(initialValue = null)
    val homes by homesViewModel.homes.collectAsStateWithLifecycle()
    val context = LocalContext.current
    var notificationsAllowed by remember { mutableStateOf(AlertsWorker.canNotify(context)) }
    var showLogout by remember { mutableStateOf(false) }

    // Also when coming back from one of its pages
    val lifecycleOwner = LocalLifecycleOwner.current
    LaunchedEffect(lifecycleOwner) {
        lifecycleOwner.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            notificationsAllowed = AlertsWorker.canNotify(context)
            viewModel.loadAccount()
        }
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { HomeTitle(stringResource(R.string.account_title)) },
                navigationIcon = {
                    IconButton(onClick = onNavigateBack) {
                        Icon(painterResource(R.drawable.ic_arrow_back), contentDescription = stringResource(R.string.account_back))
                    }
                },
                colors = TopAppBarDefaults.topAppBarColors(containerColor = Color.Transparent)
            )
        }
    ) { padding ->
        val account = uiState.account
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(padding)
                .verticalScroll(rememberScrollState())
                .padding(16.dp)
        ) {
            val people = homes.sumOf { it.members.size }
            MenuGroup(stringResource(R.string.account_group_home)) {
                MenuRow(
                    AccountSection.HOMES,
                    when {
                        homes.size > 1 -> homes.joinToString { it.displayName(context) }
                        people > 0 -> pluralStringResource(R.plurals.home_shared_with, people, people)
                        else -> stringResource(R.string.account_menu_homes_text)
                    },
                    onOpen
                )
                HorizontalDivider()
                MenuRow(AccountSection.PRESENCE, stringResource(R.string.account_menu_presence_text), onOpen)
                // In a shared home, its owner decides it
                if (account?.isHomeOwner == true) {
                    val country = uiState.zones.find { it.code == account.zone }?.country
                    val zone = zoneName(context, account.zone, country)
                    val tariff = stringResource(
                        when {
                            Tariff.of(account.tariff) == Tariff.PVPC -> R.string.account_menu_tariff_pvpc
                            Zone.find(account.zone) != null -> R.string.account_menu_tariff_indexed
                            else -> R.string.account_menu_tariff_market
                        }
                    )
                    HorizontalDivider()
                    MenuRow(AccountSection.TARIFF, "$zone · $tariff", onOpen)
                }
            }

            MenuGroup(userName ?: stringResource(R.string.account_title)) {
                if (account?.isHomeOwner == true) {
                    MenuRow(
                        AccountSection.PLAN,
                        stringResource(if (account.isPremium) R.string.account_plan_premium else R.string.account_plan_free),
                        onOpen
                    )
                    HorizontalDivider()
                }
                MenuRow(AccountSection.SECURITY, account?.email ?: stringResource(R.string.account_menu_security_text), onOpen)
            }

            MenuGroup(stringResource(R.string.account_group_app)) {
                MenuRow(
                    AccountSection.ALERTS,
                    stringResource(if (notificationsAllowed) R.string.account_menu_alerts_on else R.string.account_menu_alerts_off),
                    onOpen
                )
                HorizontalDivider()
                MenuRow(AccountSection.HELP, stringResource(R.string.help_subtitle), onOpen)
                HorizontalDivider()
                MenuRow(AccountSection.LEGAL, null, onOpen)
                HorizontalDivider()
                // The system's own screen: the app follows the phone's language
                // unless the user picks another one for it there
                ListItem(
                    headlineContent = { Text(stringResource(R.string.account_language)) },
                    supportingContent = {
                        val locale = LocalConfiguration.current.locales[0]
                        Text(locale.getDisplayLanguage(locale).replaceFirstChar { it.titlecase(locale) })
                    },
                    leadingContent = { Icon(painterResource(R.drawable.ic_language), contentDescription = null) },
                    colors = ListItemDefaults.colors(containerColor = Color.Transparent),
                    modifier = Modifier.clickable {
                        context.startActivity(
                            Intent(Settings.ACTION_APP_LOCALE_SETTINGS, Uri.fromParts("package", context.packageName, null))
                        )
                    }
                )
                HorizontalDivider()
                // Where the law asks for it: change the answer given about ads
                if (adPrivacyOptions) {
                    ListItem(
                        headlineContent = { Text(stringResource(R.string.account_ad_privacy)) },
                        supportingContent = { Text(stringResource(R.string.account_ad_privacy_text)) },
                        leadingContent = { Icon(painterResource(R.drawable.ic_lock), contentDescription = null) },
                        colors = ListItemDefaults.colors(containerColor = Color.Transparent),
                        modifier = Modifier.clickable { (context as? Activity)?.let(adsViewModel.ads::showPrivacyOptions) }
                    )
                    HorizontalDivider()
                }
                ListItem(
                    headlineContent = { Text(stringResource(R.string.account_logout)) },
                    leadingContent = { Icon(painterResource(R.drawable.ic_logout), contentDescription = null) },
                    colors = ListItemDefaults.colors(containerColor = Color.Transparent),
                    modifier = Modifier.clickable { showLogout = true }
                )
            }

            // Which build is installed, to tell when reporting a problem
            Text(
                text = stringResource(R.string.account_version, BuildConfig.VERSION_NAME, BuildConfig.VERSION_CODE),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                textAlign = TextAlign.Center,
                modifier = Modifier.fillMaxWidth()
            )
        }
    }

    if (showLogout) {
        AlertDialog(
            onDismissRequest = { showLogout = false },
            title = { Text(stringResource(R.string.account_logout)) },
            text = { Text(stringResource(R.string.account_logout_dialog_text)) },
            confirmButton = {
                TextButton(onClick = {
                    showLogout = false
                    AlertsWorker.cancel(context)
                    onLogout()
                }) { Text(stringResource(R.string.account_logout)) }
            },
            dismissButton = { TextButton(onClick = { showLogout = false }) { Text(stringResource(R.string.account_cancel)) } }
        )
    }
}

@Composable
private fun MenuGroup(title: String, content: @Composable () -> Unit) {
    Text(
        title,
        style = MaterialTheme.typography.titleSmall,
        color = MaterialTheme.colorScheme.primary,
        modifier = Modifier.padding(start = 16.dp, bottom = 8.dp)
    )
    Card(
        modifier = Modifier
            .fillMaxWidth()
            .padding(bottom = 24.dp),
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.5f))
    ) { content() }
}

@Composable
private fun MenuRow(section: AccountSection, text: String?, onOpen: (AccountSection) -> Unit) {
    ListItem(
        headlineContent = { Text(stringResource(section.title)) },
        supportingContent = text?.let { { Text(it) } },
        leadingContent = { Icon(painterResource(section.icon), contentDescription = null) },
        trailingContent = { Icon(painterResource(R.drawable.ic_chevron_right), contentDescription = null) },
        colors = ListItemDefaults.colors(containerColor = Color.Transparent),
        modifier = Modifier.clickable { onOpen(section) }
    )
}
