package com.crashbit.pvpccheap4.data.local

import android.content.Context
import androidx.datastore.core.DataStore
import androidx.datastore.preferences.core.Preferences
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.intPreferencesKey
import androidx.datastore.preferences.core.stringPreferencesKey
import androidx.datastore.preferences.preferencesDataStore
import dagger.hilt.android.qualifiers.ApplicationContext
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import javax.inject.Inject
import javax.inject.Singleton

private val Context.dataStore: DataStore<Preferences> by preferencesDataStore(name = "pvpc_cheap_prefs")

@Singleton
class TokenManager @Inject constructor(
    @ApplicationContext private val context: Context
) {
    companion object {
        private val TOKEN_KEY = stringPreferencesKey("jwt_token")
        private val USER_EMAIL_KEY = stringPreferencesKey("user_email")
        private val USER_NAME_KEY = stringPreferencesKey("user_name")
        private val LAST_ALERT_KEY = intPreferencesKey("last_notified_alert")
        private val HOME_ID_KEY = intPreferencesKey("home_id")
        private val CHEAP_DAY_KEY = stringPreferencesKey("cheap_hours_notified_day")
        private val EXPIRED_KEY = stringPreferencesKey("session_expired")
        private const val EXPIRED_NEW = "new"
        private const val EXPIRED_TOLD = "told"
    }

    val token: Flow<String?> = context.dataStore.data.map { preferences ->
        preferences[TOKEN_KEY]
    }

    val userEmail: Flow<String?> = context.dataStore.data.map { preferences ->
        preferences[USER_EMAIL_KEY]
    }

    val userName: Flow<String?> = context.dataStore.data.map { preferences ->
        preferences[USER_NAME_KEY]
    }

    val isLoggedIn: Flow<Boolean> = token.map { it != null }

    suspend fun saveToken(token: String) {
        context.dataStore.edit { preferences ->
            preferences[TOKEN_KEY] = token
            preferences.remove(EXPIRED_KEY)
        }
    }

    /** True from the moment the server rejects the session until the next login */
    val sessionExpired: Flow<Boolean> = context.dataStore.data.map { it[EXPIRED_KEY] != null }

    /** The server no longer accepts the token: the user has to log in again, and must be told */
    suspend fun expireSession() {
        clearSession()
        context.dataStore.edit { it[EXPIRED_KEY] = EXPIRED_NEW }
    }

    /** True once per expired session, for the notification that says so */
    suspend fun takeExpiryNotice(): Boolean {
        var fresh = false
        context.dataStore.edit {
            fresh = it[EXPIRED_KEY] == EXPIRED_NEW
            if (fresh) it[EXPIRED_KEY] = EXPIRED_TOLD
        }
        return fresh
    }

    suspend fun saveUserInfo(email: String, name: String) {
        context.dataStore.edit { preferences ->
            preferences[USER_EMAIL_KEY] = email
            preferences[USER_NAME_KEY] = name
        }
    }

    /** The home the app is showing; null until the homes are loaded for the first time */
    val homeId: Flow<Int?> = context.dataStore.data.map { it[HOME_ID_KEY] }

    suspend fun getHomeIdSync(): Int? = homeId.first()

    suspend fun setHomeId(id: Int) {
        context.dataStore.edit { it[HOME_ID_KEY] = id }
    }

    suspend fun getTokenSync(): String? {
        return context.dataStore.data.first()[TOKEN_KEY]
    }

    /** Highest alert (execution id) already shown as a notification */
    suspend fun lastNotifiedAlert(): Int = context.dataStore.data.first()[LAST_ALERT_KEY] ?: 0

    suspend fun setLastNotifiedAlert(id: Int) {
        context.dataStore.edit { it[LAST_ALERT_KEY] = id }
    }

    /** The day (YYYY-MM-DD) whose cheap hours were already announced */
    suspend fun cheapHoursDay(): String? = context.dataStore.data.first()[CHEAP_DAY_KEY]

    suspend fun setCheapHoursDay(day: String) {
        context.dataStore.edit { it[CHEAP_DAY_KEY] = day }
    }

    suspend fun clearSession() {
        context.dataStore.edit { preferences ->
            preferences.remove(TOKEN_KEY)
            preferences.remove(LAST_ALERT_KEY)
            preferences.remove(HOME_ID_KEY)
            preferences.remove(USER_EMAIL_KEY)
            preferences.remove(USER_NAME_KEY)
        }
    }
}
