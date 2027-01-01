package com.crashbit.pvpccheap4.ads

import android.app.Activity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.wrapContentSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalInspectionMode
import androidx.compose.ui.viewinterop.AndroidView
import androidx.hilt.lifecycle.viewmodel.compose.hiltViewModel
import androidx.lifecycle.ViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.crashbit.pvpccheap4.BuildConfig
import com.google.android.libraries.ads.mobile.sdk.banner.AdSize
import com.google.android.libraries.ads.mobile.sdk.banner.AdView
import com.google.android.libraries.ads.mobile.sdk.banner.BannerAd
import com.google.android.libraries.ads.mobile.sdk.banner.BannerAdRequest
import com.google.android.libraries.ads.mobile.sdk.common.AdLoadCallback
import com.google.android.libraries.ads.mobile.sdk.common.LoadAdError
import dagger.hilt.android.lifecycle.HiltViewModel
import javax.inject.Inject

@HiltViewModel
class AdsViewModel @Inject constructor(val ads: AdsManager) : ViewModel()

/**
 * A banner as wide as the screen minus [horizontalMarginDp]. Takes no room at all
 * for a paid account, before consent, or while no ad has arrived.
 */
@Composable
fun AdBanner(modifier: Modifier = Modifier, horizontalMarginDp: Int = 0, viewModel: AdsViewModel = hiltViewModel()) {
    val show by viewModel.ads.showAds.collectAsStateWithLifecycle()
    if (!show || LocalInspectionMode.current) return

    val context = LocalContext.current
    val activity = context as? Activity ?: return
    val widthDp = LocalConfiguration.current.screenWidthDp - horizontalMarginDp
    val adView = remember { AdView(activity) }

    LaunchedEffect(widthDp) {
        val size = AdSize.getLargeAnchoredAdaptiveBannerAdSize(activity, widthDp)
        adView.loadAd(
            BannerAdRequest.Builder(BuildConfig.ADMOB_BANNER_ID, size).build(),
            object : AdLoadCallback<BannerAd> {
                override fun onAdLoaded(ad: BannerAd) {}
                // No ad to show is normal (no inventory, no network): the space stays closed
                override fun onAdFailedToLoad(adError: LoadAdError) {}
            }
        )
    }
    DisposableEffect(Unit) { onDispose { adView.destroy() } }

    Box(modifier = modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
        AndroidView(modifier = Modifier.wrapContentSize(), factory = { adView })
    }
}
