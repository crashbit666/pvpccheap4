package com.crashbit.pvpccheap4.presence

import android.content.Context
import androidx.datastore.core.DataStore
import androidx.datastore.preferences.core.Preferences
import androidx.datastore.preferences.core.doublePreferencesKey
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.stringPreferencesKey
import androidx.datastore.preferences.preferencesDataStore
import dagger.hilt.android.qualifiers.ApplicationContext
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import java.util.UUID
import javax.inject.Inject
import javax.inject.Singleton

// Left out of the backups (data_extraction_rules.xml): the position of the home stays
// on this phone, and a restored copy on another phone would report as this one
private val Context.presenceDataStore: DataStore<Preferences> by preferencesDataStore(name = "home_presence")

/** Where home is and how this phone is registered on the server */
data class Home(val installationId: String, val latitude: Double, val longitude: Double, val userName: String)

@Singleton
class PresenceStore @Inject constructor(@ApplicationContext private val context: Context) {
    private companion object {
        val INSTALLATION_ID = stringPreferencesKey("installation_id")
        val LATITUDE = doublePreferencesKey("home_latitude")
        val LONGITUDE = doublePreferencesKey("home_longitude")
        val USER_NAME = stringPreferencesKey("user_name")
    }

    /** Null while this phone does not tell whether it is at home */
    val home: Flow<Home?> = context.presenceDataStore.data.map { p ->
        Home(
            installationId = p[INSTALLATION_ID] ?: return@map null,
            latitude = p[LATITUDE] ?: return@map null,
            longitude = p[LONGITUDE] ?: return@map null,
            userName = p[USER_NAME] ?: return@map null
        )
    }

    suspend fun current(): Home? = home.first()

    suspend fun save(latitude: Double, longitude: Double, userName: String): Home {
        val home = Home(current()?.installationId ?: UUID.randomUUID().toString(), latitude, longitude, userName)
        context.presenceDataStore.edit { p ->
            p[INSTALLATION_ID] = home.installationId
            p[LATITUDE] = latitude
            p[LONGITUDE] = longitude
            p[USER_NAME] = userName
        }
        return home
    }

    suspend fun clear() {
        context.presenceDataStore.edit { it.clear() }
    }
}
