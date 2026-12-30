package com.crashbit.pvpccheap4.ui.screens.homes

import android.content.Context
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.crashbit.pvpccheap4.R
import com.crashbit.pvpccheap4.data.model.HomeInfo
import com.crashbit.pvpccheap4.data.model.HomeInvite
import com.crashbit.pvpccheap4.data.model.HomeMember
import com.crashbit.pvpccheap4.data.repository.HomeRepository
import com.crashbit.pvpccheap4.data.repository.Result
import dagger.hilt.android.lifecycle.HiltViewModel
import dagger.hilt.android.qualifiers.ApplicationContext
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import javax.inject.Inject

data class HomesUiState(
    val isWorking: Boolean = false,
    val message: String? = null,
    /** The code just created, and for which home */
    val invite: Pair<HomeInfo, HomeInvite>? = null
)

@HiltViewModel
class HomesViewModel @Inject constructor(
    @ApplicationContext private val context: Context,
    private val homeRepository: HomeRepository
) : ViewModel() {
    val homes: StateFlow<List<HomeInfo>> =
        homeRepository.homes.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())
    val current: StateFlow<HomeInfo?> =
        homeRepository.current.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    private val _uiState = MutableStateFlow(HomesUiState())
    val uiState: StateFlow<HomesUiState> = _uiState.asStateFlow()

    /** A failure is not an error: the screen it is on says so itself */
    fun load() {
        viewModelScope.launch { homeRepository.refresh() }
    }

    fun select(home: HomeInfo) {
        viewModelScope.launch { homeRepository.select(home.id) }
    }

    private fun run(success: Int?, action: suspend () -> Result<Unit>) {
        viewModelScope.launch {
            _uiState.value = _uiState.value.copy(isWorking = true)
            val message = when (val result = action()) {
                is Result.Error -> result.message
                else -> success?.let { context.getString(it) }
            }
            _uiState.value = _uiState.value.copy(isWorking = false, message = message)
        }
    }

    fun create(name: String) = run(R.string.home_created) { homeRepository.create(name) }

    fun rename(home: HomeInfo, name: String) = run(null) { homeRepository.rename(home, name) }

    fun delete(home: HomeInfo) = run(R.string.home_deleted) { homeRepository.delete(home) }

    fun join(code: String) = run(R.string.home_joined) { homeRepository.join(code) }

    fun removeMember(home: HomeInfo, member: HomeMember) =
        run(R.string.home_member_removed) { homeRepository.removeMember(home, member.userId) }

    fun leave(home: HomeInfo, userId: Int) = run(R.string.home_left) { homeRepository.removeMember(home, userId) }

    fun invite(home: HomeInfo) = run(null) {
        when (val result = homeRepository.invite(home)) {
            is Result.Success -> {
                _uiState.value = _uiState.value.copy(invite = home to result.data)
                Result.Success(Unit)
            }
            is Result.Error -> result
            is Result.Loading -> result
        }
    }

    fun inviteShown() {
        _uiState.value = _uiState.value.copy(invite = null)
    }

    fun consumeMessage() {
        _uiState.value = _uiState.value.copy(message = null)
    }
}
