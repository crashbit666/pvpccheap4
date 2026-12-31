package com.crashbit.pvpccheap4.data.repository

import android.content.Context
import com.crashbit.pvpccheap4.R
import com.crashbit.pvpccheap4.data.api.ApiService
import com.crashbit.pvpccheap4.data.model.Bill
import com.crashbit.pvpccheap4.data.model.ChangePowerRequest
import com.crashbit.pvpccheap4.data.model.ChangeSocialRequest
import com.crashbit.pvpccheap4.data.model.PriceData
import dagger.hilt.android.qualifiers.ApplicationContext
import java.time.LocalDate
import java.time.format.DateTimeFormatter
import javax.inject.Inject
import javax.inject.Singleton

@Singleton
class PriceRepository @Inject constructor(
    private val apiService: ApiService,
    @ApplicationContext private val context: Context
) {
    private val dateFormatter = DateTimeFormatter.ofPattern("yyyy-MM-dd")

    suspend fun getPricesToday(): Result<List<PriceData>> {
        return try {
            val response = apiService.getPricesToday()
            if (response.isSuccessful && response.body() != null) {
                Result.Success(response.body()!!)
            } else {
                Result.Error(context.getString(R.string.main_error_prices), response.code())
            }
        } catch (e: Exception) {
            Result.fromException(e)
        }
    }

    suspend fun getPricesTomorrow(): Result<List<PriceData>> {
        return try {
            val tomorrow = LocalDate.now().plusDays(1).format(dateFormatter)
            val response = apiService.getPricesTomorrow(tomorrow)
            if (response.isSuccessful && response.body() != null) {
                Result.Success(response.body()!!)
            } else {
                Result.Error(context.getString(R.string.main_error_prices_tomorrow), response.code())
            }
        } catch (e: Exception) {
            Result.fromException(e)
        }
    }

    /** How today's bill is built: each hour by parts, the taxes and the fixed part */
    suspend fun getBill(): Result<Bill> {
        return try {
            val response = apiService.getBill()
            val bill = response.body()
            if (response.isSuccessful && bill != null) Result.Success(bill)
            else Result.Error(context.getString(R.string.main_error_prices), response.code())
        } catch (e: Exception) {
            Result.fromException(e)
        }
    }

    suspend fun changePower(powerKw: Double): Result<Unit> {
        return try {
            val response = apiService.changePower(ChangePowerRequest(powerKw))
            if (response.isSuccessful) Result.Success(Unit)
            else Result.Error(context.getString(R.string.bill_error_power), response.code())
        } catch (e: Exception) {
            Result.fromException(e)
        }
    }

    /** [level] "none", "vulnerable" or "severe" */
    suspend fun changeSocial(level: String, limitKwh: Int?, yearlyKwh: Double?): Result<Unit> {
        return try {
            val response = apiService.changeSocial(ChangeSocialRequest(level, limitKwh, yearlyKwh))
            if (response.isSuccessful) Result.Success(Unit)
            else Result.Error(context.getString(R.string.bill_error_social), response.code())
        } catch (e: Exception) {
            Result.fromException(e)
        }
    }

    suspend fun getCheapestHours(count: Int = 3, date: String? = null): Result<List<PriceData>> {
        return try {
            val response = apiService.getCheapestHours(count, date)
            if (response.isSuccessful && response.body() != null) {
                Result.Success(response.body()!!)
            } else {
                Result.Error(context.getString(R.string.main_error_cheapest_hours), response.code())
            }
        } catch (e: Exception) {
            Result.fromException(e)
        }
    }
}
