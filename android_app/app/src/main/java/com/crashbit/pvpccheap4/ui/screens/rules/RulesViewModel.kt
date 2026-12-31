package com.crashbit.pvpccheap4.ui.screens.rules

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.crashbit.pvpccheap4.data.model.Rule
import com.crashbit.pvpccheap4.data.repository.DeviceRepository
import com.crashbit.pvpccheap4.data.repository.HomeRepository
import com.crashbit.pvpccheap4.data.repository.Result
import dagger.hilt.android.lifecycle.HiltViewModel
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import java.time.LocalDateTime
import java.time.format.DateTimeFormatter
import javax.inject.Inject

data class RulesUiState(
    val isLoading: Boolean = false,
    val error: String? = null,
    val rules: List<Rule> = emptyList(),
    /** By rule id; a rule without an entry has nothing left today (nor tomorrow, once published) */
    val nextRuns: Map<Int, NextRun> = emptyMap(),
    /** False until the schedule has answered, so that "nothing left" is not said too early */
    val scheduleKnown: Boolean = false
)

@HiltViewModel
class RulesViewModel @Inject constructor(
    private val deviceRepository: DeviceRepository,
    homeRepository: HomeRepository
) : ViewModel() {

    private val _uiState = MutableStateFlow(RulesUiState())
    val uiState: StateFlow<RulesUiState> = _uiState.asStateFlow()

    private var loading: Job? = null

    init {
        loadRules()
        viewModelScope.launch {
            homeRepository.switches.collect {
                _uiState.value = RulesUiState()
                loadRules()
            }
        }
    }

    fun loadRules() {
        // The answer of another home must not arrive after this one's
        loading?.cancel()
        loading = viewModelScope.launch {
            _uiState.value = _uiState.value.copy(isLoading = true, error = null)

            when (val result = deviceRepository.getRules()) {
                is Result.Success -> {
                    _uiState.value = _uiState.value.copy(
                        rules = result.data,
                        isLoading = false
                    )
                    loadNextRuns(result.data)
                }
                is Result.Error -> {
                    _uiState.value = _uiState.value.copy(
                        error = result.message,
                        isLoading = false
                    )
                }
                is Result.Loading -> {}
            }
        }
    }

    /** When each rule turns its device on next, from today's and tomorrow's schedule */
    private suspend fun loadNextRuns(rules: List<Rule>) {
        val now = LocalDateTime.now()
        val today = deviceRepository.getSchedule(now.toLocalDate().format(DateTimeFormatter.ISO_LOCAL_DATE))
        if (today !is Result.Success) return
        val tomorrow = deviceRepository.getSchedule(
            now.toLocalDate().plusDays(1).format(DateTimeFormatter.ISO_LOCAL_DATE)
        )
        val tomorrowHours = (tomorrow as? Result.Success)?.data?.scheduledHours.orEmpty()
        _uiState.value = _uiState.value.copy(
            scheduleKnown = true,
            nextRuns = rules.mapNotNull { rule ->
                val id = rule.id ?: return@mapNotNull null
                nextRun(id, today.data.scheduledHours, tomorrowHours, now.hour)?.let { id to it }
            }.toMap()
        )
    }

    fun toggleRule(rule: Rule) {
        viewModelScope.launch {
            rule.id?.let { id ->
                when (val result = deviceRepository.toggleRule(id)) {
                    is Result.Success -> {
                        loadRules()
                    }
                    is Result.Error -> {
                        _uiState.value = _uiState.value.copy(error = result.message)
                    }
                    is Result.Loading -> {}
                }
            }
        }
    }

    fun deleteRule(rule: Rule) {
        viewModelScope.launch {
            rule.id?.let { id ->
                when (val result = deviceRepository.deleteRule(id)) {
                    is Result.Success -> {
                        loadRules()
                    }
                    is Result.Error -> {
                        _uiState.value = _uiState.value.copy(error = result.message)
                    }
                    is Result.Loading -> {}
                }
            }
        }
    }

    fun refresh() {
        loadRules()
    }
}
