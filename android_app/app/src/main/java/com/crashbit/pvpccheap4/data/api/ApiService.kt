package com.crashbit.pvpccheap4.data.api

import com.crashbit.pvpccheap4.data.model.Account
import com.crashbit.pvpccheap4.data.model.AddIntegrationRequest
import com.crashbit.pvpccheap4.data.model.Alert
import com.crashbit.pvpccheap4.data.model.ChangeEmailRequest
import com.crashbit.pvpccheap4.data.model.ChangePasswordRequest
import com.crashbit.pvpccheap4.data.model.ChangeZoneRequest
import com.crashbit.pvpccheap4.data.model.ForgotPasswordRequest
import com.crashbit.pvpccheap4.data.model.GooglePurchaseRequest
import com.crashbit.pvpccheap4.data.model.DeleteAccountRequest
import com.crashbit.pvpccheap4.data.model.AuthResponse
import com.crashbit.pvpccheap4.data.model.ControlDeviceRequest
import com.crashbit.pvpccheap4.data.model.Device
import com.crashbit.pvpccheap4.data.model.DeviceActionResponse
import com.crashbit.pvpccheap4.data.model.DeviceHistory
import com.crashbit.pvpccheap4.data.model.DeviceUsage
import com.crashbit.pvpccheap4.data.model.DraftRuleRequest
import com.crashbit.pvpccheap4.data.model.RuleDraft
import com.crashbit.pvpccheap4.data.model.HomeId
import com.crashbit.pvpccheap4.data.model.HomeInfo
import com.crashbit.pvpccheap4.data.model.HomeInvite
import com.crashbit.pvpccheap4.data.model.HomeRequest
import com.crashbit.pvpccheap4.data.model.Integration
import com.crashbit.pvpccheap4.data.model.JoinHomeRequest
import com.crashbit.pvpccheap4.data.model.LoginRequest
import com.crashbit.pvpccheap4.data.model.PhoneStateRequest
import com.crashbit.pvpccheap4.data.model.Presence
import com.crashbit.pvpccheap4.data.model.PriceData
import com.crashbit.pvpccheap4.data.model.Bill
import com.crashbit.pvpccheap4.data.model.ChangePowerRequest
import com.crashbit.pvpccheap4.data.model.ChangeSocialRequest
import com.crashbit.pvpccheap4.data.model.ProviderStatus
import com.crashbit.pvpccheap4.data.model.RegisterPhoneRequest
import com.crashbit.pvpccheap4.data.model.RegisterRequest
import com.crashbit.pvpccheap4.data.model.Rule
import com.crashbit.pvpccheap4.data.model.Savings
import com.crashbit.pvpccheap4.data.model.UpdateDeviceRequest
import com.crashbit.pvpccheap4.data.model.ScheduleResponse
import com.crashbit.pvpccheap4.data.model.SyncDevicesRequest
import com.crashbit.pvpccheap4.data.model.SyncDevicesResponse
import com.crashbit.pvpccheap4.data.model.ZoneInfo
import retrofit2.Response
import retrofit2.http.Body
import retrofit2.http.DELETE
import retrofit2.http.GET
import retrofit2.http.HTTP
import retrofit2.http.Header
import retrofit2.http.POST
import retrofit2.http.PUT
import retrofit2.http.Path
import retrofit2.http.Query

/** Which home a request is about; the interceptor adds the selected one when it is missing */
const val HOME_HEADER = "X-Home-Id"

/** Value of [HOME_HEADER] for the user's first home, whichever it is */
const val FIRST_HOME = 0

interface ApiService {

    // The user's homes, and who they are shared with
    @GET("api/homes")
    suspend fun getHomes(): Response<List<HomeInfo>>

    @POST("api/homes")
    suspend fun createHome(@Body request: HomeRequest): Response<HomeId>

    @PUT("api/homes/{id}")
    suspend fun renameHome(@Path("id") id: Int, @Body request: HomeRequest): Response<Unit>

    /** 409 while it has devices, or when it is the only one */
    @DELETE("api/homes/{id}")
    suspend fun deleteHome(@Path("id") id: Int): Response<Unit>

    /** A code for somebody to join; the previous one stops working */
    @POST("api/homes/{id}/invites")
    suspend fun createInvite(@Path("id") id: Int): Response<HomeInvite>

    @POST("api/homes/join")
    suspend fun joinHome(@Body request: JoinHomeRequest): Response<HomeId>

    /** The owner takes somebody out, or a member leaves */
    @DELETE("api/homes/{id}/members/{userId}")
    suspend fun removeMember(@Path("id") id: Int, @Path("userId") userId: Int): Response<Unit>

    // Auth endpoints
    @POST("api/auth/register")
    suspend fun register(@Body request: RegisterRequest): Response<AuthResponse>

    @POST("api/auth/login")
    suspend fun login(@Body request: LoginRequest): Response<AuthResponse>

    @GET("api/auth/me")
    suspend fun getCurrentUser(): Response<AuthResponse>

    @PUT("api/auth/password")
    suspend fun changePassword(@Body request: ChangePasswordRequest): Response<AuthResponse>

    @HTTP(method = "DELETE", path = "api/auth/account", hasBody = true)
    suspend fun deleteAccount(@Body request: DeleteAccountRequest): Response<Unit>

    // Device actions that failed after the retries
    @GET("api/alerts")
    suspend fun getAlerts(
        @Query("since") since: String? = null,
        @Header(HOME_HEADER) homeId: Int? = null
    ): Response<List<Alert>>

    // Phones that tell whether somebody is at home
    @GET("api/presence")
    suspend fun getPresence(): Response<Presence>

    @PUT("api/presence/phones/{id}")
    suspend fun registerPhone(
        @Path("id") installationId: String,
        @Header(HOME_HEADER) homeId: Int,
        @Body request: RegisterPhoneRequest
    ): Response<Unit>

    /** 404 when the phone was removed from another one, or its user is no longer in the home */
    @POST("api/presence/phones/{id}/state")
    suspend fun reportPhone(
        @Path("id") installationId: String,
        @Header(HOME_HEADER) homeId: Int,
        @Body request: PhoneStateRequest
    ): Response<Unit>

    /** [authorization] only when the session was just closed; otherwise the interceptor adds it */
    @DELETE("api/presence/phones/{id}")
    suspend fun deletePhone(
        @Path("id") installationId: String,
        @Header(HOME_HEADER) homeId: Int,
        @Header("Authorization") authorization: String? = null
    ): Response<Unit>

    // Prices endpoints
    @GET("api/prices")
    suspend fun getPricesToday(): Response<List<PriceData>>

    @GET("api/prices")
    suspend fun getPricesTomorrow(@Query("date") date: String): Response<List<PriceData>>

    /** How the bill of the home's tariff is built on a day (today when null) */
    @GET("api/prices/bill")
    suspend fun getBill(@Query("date") date: String? = null): Response<Bill>

    /** The contracted power of the home, for the fixed part of its bill */
    @PUT("api/auth/power")
    suspend fun changePower(@Body request: ChangePowerRequest): Response<Unit>

    /** The social bonus of the home; its prices come with the discount */
    @PUT("api/auth/social")
    suspend fun changeSocial(@Body request: ChangeSocialRequest): Response<Unit>

    /** Zones served and the tariffs each offers (public) */
    @GET("api/prices/zones")
    suspend fun getZones(): Response<List<ZoneInfo>>

    @GET("api/prices/cheapest")
    suspend fun getCheapestHours(
        @Query("count") count: Int = 3,
        @Query("date") date: String? = null
    ): Response<List<PriceData>>

    // Integrations endpoints
    @GET("api/integrations")
    suspend fun getIntegrations(): Response<List<Integration>>

    /** Providers of the user's integrations that seem down */
    @GET("api/integrations/status")
    suspend fun getIntegrationsStatus(): Response<List<ProviderStatus>>

    @POST("api/integrations")
    suspend fun createIntegration(@Body request: AddIntegrationRequest): Response<Integration>

    @DELETE("api/integrations/{id}")
    suspend fun deleteIntegration(@Path("id") id: Int): Response<Unit>

    // Devices endpoints
    @GET("api/devices")
    suspend fun getDevices(@Query("refresh") refresh: Boolean = false): Response<List<Device>>

    @POST("api/devices/sync")
    suspend fun syncDevices(@Body request: SyncDevicesRequest): Response<SyncDevicesResponse>

    @POST("api/devices/{id}/control")
    suspend fun controlDevice(
        @Path("id") id: Int,
        @Body request: ControlDeviceRequest
    ): Response<DeviceActionResponse>

    @POST("api/devices/{id}")
    suspend fun updateDevice(@Path("id") id: Int, @Body request: UpdateDeviceRequest): Response<Device>

    // What the rules saved; default this month
    @GET("api/savings")
    suspend fun getSavings(
        @Query("from") from: String? = null,
        @Query("to") to: String? = null
    ): Response<Savings>

    @GET("api/devices/{id}/usage")
    suspend fun getDeviceUsage(@Path("id") id: Int): Response<DeviceUsage>

    // A day of the device; default today
    @GET("api/devices/{id}/history")
    suspend fun getDeviceHistory(
        @Path("id") id: Int,
        @Query("date") date: String? = null
    ): Response<DeviceHistory>

    @GET("api/devices/{id}/state")
    suspend fun getDeviceState(@Path("id") id: Int): Response<DeviceActionResponse>

    @GET("api/auth/me")
    suspend fun getAccount(): Response<Account>

    /** Sets the account's email and sends the link that verifies it */
    @PUT("api/auth/email")
    suspend fun changeEmail(@Body request: ChangeEmailRequest): Response<Unit>

    /** A Google Play purchase of the paid plan, checked by the server with Google */
    @POST("api/billing/google")
    suspend fun googlePurchase(@Body request: GooglePurchaseRequest): Response<Unit>

    /** Whose prices the rules follow; the rules are rescheduled */
    @PUT("api/auth/zone")
    suspend fun changeZone(@Body request: ChangeZoneRequest): Response<Unit>

    /** Emails a link to set a new password (same answer whether the account exists or not) */
    @POST("api/auth/forgot-password")
    suspend fun forgotPassword(@Body request: ForgotPasswordRequest): Response<Unit>

    // Rules endpoints
    /** Proposes a rule from plain words; nothing is saved */
    @POST("api/rules/draft")
    suspend fun draftRule(@Body request: DraftRuleRequest): Response<RuleDraft>

    @GET("api/rules")
    suspend fun getRules(): Response<List<Rule>>

    @POST("api/rules")
    suspend fun createRule(@Body rule: Rule): Response<Rule>

    @PUT("api/rules/{id}")
    suspend fun updateRule(@Path("id") id: Int, @Body rule: Rule): Response<Rule>

    @DELETE("api/rules/{id}")
    suspend fun deleteRule(@Path("id") id: Int): Response<Unit>

    @POST("api/rules/{id}/toggle")
    suspend fun toggleRule(@Path("id") id: Int): Response<Rule>

    // Schedule endpoints
    @GET("api/schedules")
    suspend fun getSchedule(@Query("date") date: String? = null): Response<ScheduleResponse>
}
