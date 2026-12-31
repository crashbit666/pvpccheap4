package com.crashbit.pvpccheap4.ui.screens.account

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Button
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.crashbit.pvpccheap4.R
import com.crashbit.pvpccheap4.presence.HomePresence
import org.maplibre.android.MapLibre
import org.maplibre.android.camera.CameraPosition
import org.maplibre.android.geometry.LatLng
import org.maplibre.android.maps.MapLibreMap
import org.maplibre.android.maps.MapView
import kotlin.math.abs

/** OpenStreetMap's map, without a key; the app only asks for the tiles on screen */
private const val MAP_STYLE = "https://tiles.openfreemap.org/styles/liberty"
private const val START_ZOOM = 16.5
private const val METERS_PER_DEGREE = 111_320.0

/** Shows where the home is, to be moved: the pin stays in the middle and the map moves under it */
@Composable
fun HomePointDialog(
    latitude: Double,
    longitude: Double,
    onDismiss: () -> Unit,
    onSave: (latitude: Double, longitude: Double) -> Unit
) {
    var map by remember { mutableStateOf<MapLibreMap?>(null) }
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
                        onClick = { map?.cameraPosition?.target?.let { onSave(it.latitude, it.longitude) } },
                        enabled = map != null
                    ) { Text(stringResource(R.string.presence_point_save)) }
                }
            }
        }
    }
}

@Composable
private fun HomeMap(latitude: Double, longitude: Double, onReady: (MapLibreMap) -> Unit, modifier: Modifier) {
    val context = LocalContext.current
    // The circle where the phone counts as at home, at the current zoom
    var radius by remember { mutableFloatStateOf(0f) }
    val view = remember {
        MapLibre.getInstance(context)
        MapView(context).apply {
            onCreate(null)
            getMapAsync { map ->
                map.uiSettings.isRotateGesturesEnabled = false
                map.uiSettings.isTiltGesturesEnabled = false
                map.cameraPosition = CameraPosition.Builder().target(LatLng(latitude, longitude)).zoom(START_ZOOM).build()
                fun measure() {
                    val center = map.cameraPosition.target ?: return
                    val edge = LatLng(center.latitude + HomePresence.RADIUS_METERS / METERS_PER_DEGREE, center.longitude)
                    radius = abs(map.projection.toScreenLocation(center).y - map.projection.toScreenLocation(edge).y)
                }
                map.addOnCameraMoveListener { measure() }
                map.setStyle(MAP_STYLE) {
                    measure()
                    onReady(map)
                }
            }
        }
    }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    DisposableEffect(lifecycle, view) {
        val observer = LifecycleEventObserver { _, event ->
            when (event) {
                Lifecycle.Event.ON_START -> view.onStart()
                Lifecycle.Event.ON_RESUME -> view.onResume()
                Lifecycle.Event.ON_PAUSE -> view.onPause()
                Lifecycle.Event.ON_STOP -> view.onStop()
                else -> {}
            }
        }
        // Brings the view to the current state at once
        lifecycle.addObserver(observer)
        onDispose {
            lifecycle.removeObserver(observer)
            if (lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED)) view.onPause()
            if (lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) view.onStop()
            view.onDestroy()
        }
    }

    val color = MaterialTheme.colorScheme.error
    Box(modifier.clipToBounds(), contentAlignment = Alignment.Center) {
        AndroidView(factory = { view }, modifier = Modifier.fillMaxSize())
        Canvas(Modifier.fillMaxSize()) {
            drawCircle(color.copy(alpha = 0.15f), radius)
            drawCircle(color, radius, style = Stroke(2.dp.toPx()))
        }
        // Its tip is at the bottom (2/24 of margin): that is what marks the place
        Icon(
            painterResource(R.drawable.ic_location_on),
            contentDescription = null,
            tint = color,
            modifier = Modifier
                .size(48.dp)
                .offset(y = (-20).dp)
        )
    }
}
