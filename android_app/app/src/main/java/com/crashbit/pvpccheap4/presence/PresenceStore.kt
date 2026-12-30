package com.crashbit.pvpccheap4.presence

import android.content.Context
import androidx.datastore.core.DataStore
import androidx.datastore.preferences.core.Preferences
import androidx.datastore.preferences.core.doublePreferencesKey
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.stringPreferencesKey
import androidx.datastore.preferences.preferencesDataStore
import com.crashbit.pvpccheap4.data.api.FIRST_HOME
import dagger.hilt.android.qualifiers.ApplicationContext
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import javax.inject.Inject
import javax.inject.Singleton

// Left out of the backups (data_extraction_rules.xml): the position of the homes stays
// on this phone, and a restored copy on another phone would report as this one
private val Context.presenceDataStore: DataStore<Preferences> by preferencesDataStore(name = "home_presence")

/** Where a home is and how this phone is registered in it on the server */
@Serializable
data class WatchedHome(
    val homeId: Int,
    /** Also the id of its geofence */
    val installationId: String,
    val latitude: Double,
    val longitude: Double,
    val userName: String
)

/** The homes this phone tells whether it is in */
@Singleton
class PresenceStore @Inject constructor(@ApplicationContext private val context: Context) {
    private companion object {
        val HOMES = stringPreferencesKey("homes")

        // Until 1.5 there was only one
        val INSTALLATION_ID = stringPreferencesKey("installation_id")
        val LATITUDE = doublePreferencesKey("home_latitude")
        val LONGITUDE = doublePreferencesKey("home_longitude")
        val USER_NAME = stringPreferencesKey("user_name")

        fun read(p: Preferences): List<WatchedHome> =
            p[HOMES]?.let { Json.decodeFromString<List<WatchedHome>>(it) } ?: listOfNotNull(readOld(p))

        fun readOld(p: Preferences): WatchedHome? {
            return WatchedHome(
                homeId = FIRST_HOME,
                installationId = p[INSTALLATION_ID] ?: return null,
                latitude = p[LATITUDE] ?: return null,
                longitude = p[LONGITUDE] ?: return null,
                userName = p[USER_NAME] ?: return null
            )
        }
    }

    val homes: Flow<List<WatchedHome>> = context.presenceDataStore.data.map(::read)

    suspend fun all(): List<WatchedHome> = homes.first()

    suspend fun find(installationId: String): WatchedHome? = all().find { it.installationId == installationId }

    suspend fun add(home: WatchedHome) = update { it + home }

    suspend fun remove(installationId: String) = update { homes ->
        homes.filterNot { it.installationId == installationId }
    }

    private suspend fun update(change: (List<WatchedHome>) -> List<WatchedHome>) {
        context.presenceDataStore.edit { p ->
            val homes = change(read(p))
            p.clear()
            p[HOMES] = Json.encodeToString(homes)
        }
    }
}
