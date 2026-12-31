package com.crashbit.pvpccheap4.ui.screens.account

import android.annotation.SuppressLint
import android.content.ActivityNotFoundException
import android.content.Intent
import android.view.ViewGroup
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.webkit.WebViewAssetLoader
import com.crashbit.pvpccheap4.R
import com.crashbit.pvpccheap4.presence.HomePresence

/** In the app's assets: OpenStreetMap's map, without a key. Only the tiles on screen are downloaded */
private const val MAP_PAGE = "https://${WebViewAssetLoader.DEFAULT_DOMAIN}/assets/map/index.html"

/** Shows where the home is, to be moved: the pin stays in the middle and the map moves under it */
@Composable
fun HomePointDialog(
    latitude: Double,
    longitude: Double,
    onDismiss: () -> Unit,
    onSave: (latitude: Double, longitude: Double) -> Unit
) {
    var map by remember { mutableStateOf<WebView?>(null) }
    Dialog(onDismissRequest = onDismiss, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(Modifier.fillMaxSize()) {
            Column(Modifier.safeDrawingPadding()) {
                Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(stringResource(R.string.presence_point_title), style = MaterialTheme.typography.titleLarge)
                    Text(
                        stringResource(R.string.presence_point_text),
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                }
                HomeMap(
                    latitude, longitude,
                    onReady = { map = it },
                    modifier = Modifier
                        .weight(1f)
                        .fillMaxWidth()
                )
                Row(
                    Modifier
                        .fillMaxWidth()
                        .padding(16.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End)
                ) {
                    TextButton(onClick = onDismiss) { Text(stringResource(R.string.account_cancel)) }
                    Button(
                        onClick = {
                            map?.evaluateJavascript("point()") { answer ->
                                // Without a map (no internet), the proposed point
                                val (lat, lon) = parsePoint(answer) ?: (latitude to longitude)
                                onSave(lat, lon)
                            }
                        },
                        enabled = map != null
                    ) { Text(stringResource(R.string.presence_point_save)) }
                }
            }
        }
    }
}

@SuppressLint("SetJavaScriptEnabled") // only the app's own page runs, see its Content-Security-Policy
@Composable
private fun HomeMap(latitude: Double, longitude: Double, onReady: (WebView) -> Unit, modifier: Modifier) {
    val context = LocalContext.current
    val view = remember {
        val assets = WebViewAssetLoader.Builder()
            .addPathHandler("/assets/", WebViewAssetLoader.AssetsPathHandler(context))
            .build()
        WebView(context).apply {
            layoutParams = ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
            settings.javaScriptEnabled = true
            settings.allowContentAccess = false
            webViewClient = object : WebViewClient() {
                override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest) =
                    assets.shouldInterceptRequest(request.url)

                /** The credits of the map open in the browser */
                override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                    try {
                        context.startActivity(Intent(Intent.ACTION_VIEW, request.url))
                    } catch (_: ActivityNotFoundException) {
                    }
                    return true
                }

                override fun onPageFinished(view: WebView, url: String) {
                    view.evaluateJavascript("start($latitude, $longitude, ${HomePresence.RADIUS_METERS})", null)
                    onReady(view)
                }
            }
            loadUrl(MAP_PAGE)
        }
    }
    AndroidView(factory = { view }, modifier = modifier, onRelease = { it.destroy() })
}

/** "[41.72,1.84]" as the page answers; null when the map could not be shown */
internal fun parsePoint(json: String?): Pair<Double, Double>? {
    val numbers = json?.removeSurrounding("[", "]")?.split(',')?.map { it.trim().toDoubleOrNull() ?: return null }
    return if (numbers?.size == 2) numbers[0] to numbers[1] else null
}
