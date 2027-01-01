package com.crashbit.pvpccheap4.ads

import android.app.Activity
import android.content.Context
import com.crashbit.pvpccheap4.BuildConfig
import com.crashbit.pvpccheap4.data.billing.BillingManager
import com.crashbit.pvpccheap4.data.repository.AuthRepository
import com.crashbit.pvpccheap4.data.repository.Result
import com.google.android.libraries.ads.mobile.sdk.MobileAds
import com.google.android.libraries.ads.mobile.sdk.common.RequestConfiguration
import com.google.android.libraries.ads.mobile.sdk.initialization.InitializationConfig
import com.google.android.ump.ConsentInformation
import com.google.android.ump.ConsentRequestParameters
import com.google.android.ump.UserMessagingPlatform
import dagger.hilt.android.qualifiers.ApplicationContext
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import javax.inject.Inject
import javax.inject.Singleton

/**
 * Ads for accounts without the paid plan. Nothing of the ads SDK runs for a paid
 * account: no consent question, no start-up, no requests.
 */
@Singleton
class AdsManager @Inject constructor(
    @ApplicationContext private val context: Context,
    private val authRepository: AuthRepository,
    billing: BillingManager
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)

    private val _showAds = MutableStateFlow(false)
    /** True once the user is known not to pay, consent allows requests and the SDK is up */
    val showAds: StateFlow<Boolean> = _showAds.asStateFlow()

    private val _privacyOptionsRequired = MutableStateFlow(false)
    /** The law where the user lives asks for a way to change the consent later */
    val privacyOptionsRequired: StateFlow<Boolean> = _privacyOptionsRequired.asStateFlow()

    /** Null until the account has been read */
    private var paid: Boolean? = null
    private var sdkStarted = false
    private var sdkReady = false

    private val consent: ConsentInformation
        get() = UserMessagingPlatform.getConsentInformation(context)

    init {
        // Paying removes the ads at once, without waiting for the next start
        scope.launch {
            billing.state.collect { if (it.purchased) setPaid(true) }
        }
    }

    /** Called when the screens behind the login open, and again after a new login */
    fun start(activity: Activity) {
        scope.launch {
            val account = (authRepository.getAccount() as? Result.Success)?.data ?: return@launch
            setPaid(account.isPremium)
            if (account.isPremium) return@launch

            // Asked on every start, as the consent SDK requires: the answer can expire
            consent.requestConsentInfoUpdate(
                activity,
                ConsentRequestParameters.Builder().build(),
                {
                    UserMessagingPlatform.loadAndShowConsentFormIfRequired(activity) { consentChanged() }
                },
                { consentChanged() }
            )
            // The answer of an earlier start is enough to begin
            consentChanged()
        }
    }

    fun showPrivacyOptions(activity: Activity) {
        UserMessagingPlatform.showPrivacyOptionsForm(activity) { consentChanged() }
    }

    private fun setPaid(value: Boolean) {
        paid = value
        update()
    }

    private fun consentChanged() {
        _privacyOptionsRequired.value =
            consent.privacyOptionsRequirementStatus == ConsentInformation.PrivacyOptionsRequirementStatus.REQUIRED
        if (paid == false && consent.canRequestAds() && !sdkStarted) {
            sdkStarted = true
            // The SDK asks to be started off the main thread
            scope.launch(Dispatchers.IO) {
                // The location permission is for the home rules only: ads never get it
                val request = RequestConfiguration.Builder().setCoarseLocationCollectionEnabled(false).build()
                val config = InitializationConfig.Builder(BuildConfig.ADMOB_APP_ID)
                    .setRequestConfiguration(request)
                    .build()
                MobileAds.initialize(context, config) {
                    scope.launch {
                        sdkReady = true
                        update()
                    }
                }
            }
        }
        update()
    }

    private fun update() {
        _showAds.value = paid == false && sdkReady && consent.canRequestAds()
    }
}
