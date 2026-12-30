package com.crashbit.pvpccheap4.data.repository

import android.content.Context
import androidx.annotation.StringRes
import com.crashbit.pvpccheap4.R
import com.crashbit.pvpccheap4.data.api.ApiService
import com.crashbit.pvpccheap4.data.local.TokenManager
import com.crashbit.pvpccheap4.data.model.HomeInfo
import com.crashbit.pvpccheap4.data.model.HomeInvite
import com.crashbit.pvpccheap4.data.model.HomeRequest
import com.crashbit.pvpccheap4.data.model.JoinHomeRequest
import com.crashbit.pvpccheap4.data.model.UpdateDeviceRequest
import dagger.hilt.android.qualifiers.ApplicationContext
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import retrofit2.Response
import javax.inject.Inject
import javax.inject.Singleton

/** The user's homes and which one the app is showing */
@Singleton
class HomeRepository @Inject constructor(
    @ApplicationContext private val context: Context,
    private val apiService: ApiService,
    private val tokenManager: TokenManager
) {
    /** With the user they belong to, so the next one to sign in never sees them */
    private val loaded = MutableStateFlow<Pair<String?, List<HomeInfo>>>(null to emptyList())

    /** Theirs first, then the ones shared with them */
    val homes: Flow<List<HomeInfo>> = combine(loaded, tokenManager.userName) { (user, homes), userName ->
        if (user == userName) homes else emptyList()
    }.distinctUntilChanged()

    val current: Flow<HomeInfo?> = combine(homes, tokenManager.homeId) { homes, id ->
        homes.find { it.id == id }
    }.distinctUntilChanged()

    /** Each time the user goes to another home: what is on screen has to be loaded again */
    val switches: Flow<Int> = tokenManager.homeId.filterNotNull().distinctUntilChanged().drop(1)

    suspend fun select(id: Int) = tokenManager.setHomeId(id)

    suspend fun refresh(): Result<List<HomeInfo>> {
        val userName = tokenManager.userName.first()
        val result = call(R.string.home_error_load) { apiService.getHomes() }
        if (result is Result.Success && result.data.isNotEmpty()) {
            loaded.value = userName to result.data
            // The first time, or when it was deleted or is no longer shared with them
            if (result.data.none { it.id == tokenManager.getHomeIdSync() }) select(result.data.first().id)
        }
        return result
    }

    /** Creates it and goes to it */
    suspend fun create(name: String): Result<Unit> =
        call(R.string.home_error_save, 409 to R.string.home_error_too_many) { apiService.createHome(HomeRequest(name)) }
            .then { goTo(it.id) }

    suspend fun rename(home: HomeInfo, name: String): Result<Unit> =
        call(R.string.home_error_save) { apiService.renameHome(home.id, HomeRequest(name)) }.then { refresh() }

    suspend fun delete(home: HomeInfo): Result<Unit> =
        call(R.string.home_error_save, 409 to R.string.home_error_not_empty) { apiService.deleteHome(home.id) }
            .then { refresh() }

    suspend fun invite(home: HomeInfo): Result<HomeInvite> =
        call(R.string.home_error_invite) { apiService.createInvite(home.id) }

    suspend fun join(code: String): Result<Unit> = call(
        R.string.home_error_join,
        404 to R.string.home_error_code,
        409 to R.string.home_error_already_in
    ) { apiService.joinHome(JoinHomeRequest(code)) }.then { goTo(it.id) }

    suspend fun removeMember(home: HomeInfo, userId: Int): Result<Unit> =
        call(R.string.home_error_save) { apiService.removeMember(home.id, userId) }.then { refresh() }

    /** Takes the device, with its rules, from the selected home to [home] */
    suspend fun moveDevice(deviceId: Int, home: HomeInfo): Result<Unit> =
        call(R.string.home_error_move) { apiService.updateDevice(deviceId, UpdateDeviceRequest(homeId = home.id)) }
            .then { refresh() }

    private suspend fun goTo(id: Int) {
        refresh()
        select(id)
    }

    private suspend fun <T> Result<T>.then(action: suspend (T) -> Unit): Result<Unit> = when (this) {
        is Result.Success -> {
            action(data)
            Result.Success(Unit)
        }
        is Result.Error -> this
        is Result.Loading -> this
    }

    /** [codes]: messages for some HTTP codes, instead of [error] */
    private suspend fun <T : Any> call(
        @StringRes error: Int,
        vararg codes: Pair<Int, Int>,
        request: suspend () -> Response<T>
    ): Result<T> = try {
        val response = request()
        val body = response.body()
        when {
            response.isSuccessful && body != null -> Result.Success(body)
            // 204: only the calls without a result (Unit) get here
            response.isSuccessful -> @Suppress("UNCHECKED_CAST") Result.Success(Unit as T)
            else -> Result.Error(context.getString(codes.toMap()[response.code()] ?: error), response.code())
        }
    } catch (e: CancellationException) {
        throw e
    } catch (e: Exception) {
        Result.fromException(e)
    }
}
