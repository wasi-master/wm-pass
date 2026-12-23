package com.wasimaster.wmpass.system

import android.app.PendingIntent
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.CancellationSignal
import android.os.OutcomeReceiver
import androidx.annotation.RequiresApi
import androidx.biometric.BiometricManager
import androidx.biometric.BiometricPrompt
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.credentials.CreatePublicKeyCredentialRequest
import androidx.credentials.CreatePublicKeyCredentialResponse
import androidx.credentials.GetCredentialResponse
import androidx.credentials.GetPublicKeyCredentialOption
import androidx.credentials.PublicKeyCredential
import androidx.credentials.exceptions.ClearCredentialException
import androidx.credentials.exceptions.CreateCredentialCancellationException
import androidx.credentials.exceptions.CreateCredentialException
import androidx.credentials.exceptions.GetCredentialCancellationException
import androidx.credentials.exceptions.GetCredentialException
import androidx.credentials.exceptions.domerrors.InvalidStateError
import androidx.credentials.exceptions.publickeycredential.CreatePublicKeyCredentialDomException
import androidx.credentials.provider.AuthenticationAction
import androidx.credentials.provider.BeginCreateCredentialRequest
import androidx.credentials.provider.BeginCreateCredentialResponse
import androidx.credentials.provider.BeginCreatePublicKeyCredentialRequest
import androidx.credentials.provider.BeginGetCredentialRequest
import androidx.credentials.provider.BeginGetCredentialResponse
import androidx.credentials.provider.BeginGetPublicKeyCredentialOption
import androidx.credentials.provider.CallingAppInfo
import androidx.credentials.provider.CreateEntry
import androidx.credentials.provider.CredentialEntry
import androidx.credentials.provider.CredentialProviderService
import androidx.credentials.provider.PendingIntentHandler
import androidx.credentials.provider.ProviderClearCredentialStateRequest
import androidx.credentials.provider.PublicKeyCredentialEntry
import com.wasimaster.wmpass.core.LockState
import com.wasimaster.wmpass.core.NativeFailure
import com.wasimaster.wmpass.core.Pass
import com.wasimaster.wmpass.ui.parts.PrimaryButton
import com.wasimaster.wmpass.ui.parts.QuietButton
import com.wasimaster.wmpass.ui.theme.palette
import java.net.URI
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch

@RequiresApi(Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
private fun originOf(context: Context, info: CallingAppInfo): Origin {
    // getOrigin returns an origin only for a browser on the allowlist, signed as listed.
    val stated = runCatching { info.getOrigin(Trust.privilegedJson(context)) }.getOrNull()
    if (stated != null) {
        return Origin(stated, runCatching { URI(stated).host }.getOrNull(), true)
    }
    // Anything else speaks for itself only, as the platform's own origin format does.
    val cert = Trust.certOf(context, info.packageName).orEmpty()
    val raw = cert.chunked(2).map { it.toInt(16).toByte() }.toByteArray()
    return Origin("android:apk-key-hash:${PasskeyCalls.b64url(raw)}", null, false)
}

/** Request codes for the intents handed out, so two answers never share one. */
private val codes = AtomicInteger(500)

@RequiresApi(Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
private fun Context.passkeyIntent(action: String, extras: Bundle = Bundle()): PendingIntent = PendingIntent.getActivity(
    this,
    codes.getAndIncrement(),
    Intent(this, PasskeyActivity::class.java).setAction(action).putExtras(extras).setPackage(packageName),
    PendingIntent.FLAG_MUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
)

/** The passkeys an open vault has for a request, as rows for the system's sheet. */
@RequiresApi(Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
private suspend fun Context.passkeyRows(request: BeginGetCredentialRequest): List<CredentialEntry> {
    val origin = request.callingAppInfo?.let { originOf(this, it) }
    return request.beginGetCredentialOptions.filterIsInstance<BeginGetPublicKeyCredentialOption>().flatMap { option ->
        val ask = PasskeyCalls.parseGet(option.requestJson, origin?.host) ?: return@flatMap emptyList()
        PasskeyCalls.matching(ask, origin).map { key ->
            val extras = Bundle().apply {
                putString(PasskeyService.EXTRA_ENTRY, key.entry)
                putString(PasskeyService.EXTRA_CREDENTIAL, key.credential)
            }
            // The row refuses an empty name.
            PublicKeyCredentialEntry(this, key.name.ifEmpty { ask.rpId }, passkeyIntent(PasskeyService.ACTION_GET, extras), option)
        }
    }
}

/**
 * Passkeys for other apps and browsers. Android 14 and up. Private keys stay in the vault, so a
 * locked vault offers nothing but the way to unlock it.
 */
@RequiresApi(Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
class PasskeyService : CredentialProviderService() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    override fun onDestroy() {
        scope.cancel()
        super.onDestroy()
    }

    override fun onBeginCreateCredentialRequest(
        request: BeginCreateCredentialRequest,
        cancellationSignal: CancellationSignal,
        callback: OutcomeReceiver<BeginCreateCredentialResponse, CreateCredentialException>,
    ) {
        // A site that takes no key of the kind WM Pass makes is left to the other providers.
        val ask = (request as? BeginCreatePublicKeyCredentialRequest)?.let { create ->
            PasskeyCalls.parseCreate(create.requestJson, create.callingAppInfo?.let { originOf(this, it) }?.host)
        }
        val entries = if (ask?.takesEs256 == true) listOf(CreateEntry("WM Pass", passkeyIntent(ACTION_CREATE))) else emptyList()
        callback.onResult(BeginCreateCredentialResponse(entries))
    }

    override fun onBeginGetCredentialRequest(
        request: BeginGetCredentialRequest,
        cancellationSignal: CancellationSignal,
        callback: OutcomeReceiver<BeginGetCredentialResponse, GetCredentialException>,
    ) {
        if (Pass.state.value !is LockState.Unlocked) {
            callback.onResult(
                BeginGetCredentialResponse(authenticationActions = listOf(AuthenticationAction("Unlock WM Pass", passkeyIntent(ACTION_UNLOCK)))),
            )
            return
        }
        scope.launch { callback.onResult(BeginGetCredentialResponse(passkeyRows(request))) }
    }

    override fun onClearCredentialStateRequest(
        request: ProviderClearCredentialStateRequest,
        cancellationSignal: CancellationSignal,
        callback: OutcomeReceiver<Void?, ClearCredentialException>,
    ) {
        callback.onResult(null)
    }

    companion object {
        const val ACTION_CREATE = "com.wasimaster.wmpass.PASSKEY_CREATE"
        const val ACTION_GET = "com.wasimaster.wmpass.PASSKEY_GET"
        const val ACTION_UNLOCK = "com.wasimaster.wmpass.PASSKEY_UNLOCK"
        const val EXTRA_ENTRY = "entry"
        const val EXTRA_CREDENTIAL = "credential"

        /** Whether the phone asks WM Pass for passkeys. Null when the phone will not say. */
        fun chosen(context: Context): Boolean? = runCatching {
            context.getSystemService(android.credentials.CredentialManager::class.java)
                .isEnabledCredentialProviderService(ComponentName(context, PasskeyService::class.java))
        }.getOrNull()

        /** Opens the phone's own page for choosing passkey providers. False when it has none to open. */
        fun openSetting(context: Context): Boolean = runCatching {
            // Settings.ACTION_CREDENTIAL_PROVIDER, which got its public name only in Android 15.
            context.startActivity(Intent("android.settings.CREDENTIAL_PROVIDER").setData(Uri.parse("package:${context.packageName}")))
            true
        }.getOrDefault(false)
    }
}

/**
 * The approval step for a passkey. "User verified" is claimed only after a real biometric or
 * device check here, whatever state the vault is already in.
 */
@RequiresApi(Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
class PasskeyActivity : SecureActivity() {
    override val overlayUnlock = true

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        gated {
            when (intent.action) {
                PasskeyService.ACTION_CREATE -> CreateStep()
                PasskeyService.ACTION_GET -> GetStep()
                // The vault is open now, so the sheet that asked gets the passkeys it could not have before.
                else -> LaunchedEffect(Unit) {
                    val request = PendingIntentHandler.retrieveBeginGetCredentialRequest(intent)
                    val response = BeginGetCredentialResponse(request?.let { passkeyRows(it) }.orEmpty())
                    val out = Intent()
                    PendingIntentHandler.setBeginGetCredentialResponse(out, response)
                    setResult(RESULT_OK, out)
                    finish()
                }
            }
        }
    }

    /**
     * Asks the phone to confirm the person, then runs [then] with whether it could. A phone with
     * no lock set up has nothing to ask with, and the site is told so. Someone who waves the
     * check away has said no, which is [refused] and never a sign-in without it.
     */
    private fun verifyPerson(title: String, refused: () -> Unit, then: (Boolean) -> Unit) {
        // The fingerprint that opened the vault for this very request was the check.
        if (justVerified) return then(true)
        val can = BiometricManager.from(this).canAuthenticate(BiometricManager.Authenticators.BIOMETRIC_STRONG or BiometricManager.Authenticators.DEVICE_CREDENTIAL)
        if (can != BiometricManager.BIOMETRIC_SUCCESS) return then(false)
        BiometricPrompt(
            this,
            mainExecutor,
            object : BiometricPrompt.AuthenticationCallback() {
                override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) = then(true)
                override fun onAuthenticationError(errorCode: Int, errString: CharSequence) = refused()
            },
        ).authenticate(
            BiometricPrompt.PromptInfo.Builder()
                .setTitle(title)
                .setAllowedAuthenticators(BiometricManager.Authenticators.BIOMETRIC_STRONG or BiometricManager.Authenticators.DEVICE_CREDENTIAL)
                .build(),
        )
    }

    private fun cancelCreate() {
        val out = Intent()
        PendingIntentHandler.setCreateCredentialException(out, CreateCredentialCancellationException("Not approved"))
        setResult(RESULT_OK, out)
        finish()
    }

    /** Tells the site this account has a passkey here already, which it asked not to double. */
    private fun answerAlreadyHeld() {
        val out = Intent()
        PendingIntentHandler.setCreateCredentialException(out, CreatePublicKeyCredentialDomException(InvalidStateError(), "A passkey for this account is already here"))
        setResult(RESULT_OK, out)
        finish()
    }

    private fun cancelGet() {
        val out = Intent()
        PendingIntentHandler.setGetCredentialException(out, GetCredentialCancellationException("Not approved"))
        setResult(RESULT_OK, out)
        finish()
    }

    @Composable
    private fun CreateStep() {
        val colors = palette
        val scope = rememberCoroutineScope()
        val request = remember { PendingIntentHandler.retrieveProviderCreateCredentialRequest(intent) }
        val call = request?.callingRequest as? CreatePublicKeyCredentialRequest
        val origin = remember { request?.let { originOf(this, it.callingAppInfo) } }
        val ask = remember { call?.let { PasskeyCalls.parseCreate(it.requestJson, origin?.host) } }
        if (request == null || origin == null || ask == null) {
            LaunchedEffect(Unit) { cancelCreate() }
            return
        }
        val rpId = ask.rpId
        val app = remember { Trust.labelOf(this, request.callingAppInfo.packageName) }
        var error by remember { mutableStateOf<String?>(null) }
        var held by remember { mutableStateOf<Boolean?>(null) }
        LaunchedEffect(Unit) { held = PasskeyCalls.alreadyHeld(ask, origin) }
        // A moment's look in the vault, before the sheet says which of the two it is.
        if (held == null) return
        if (held == true) {
            Sheet {
                Text("You already have a passkey for $rpId", color = colors.text, style = MaterialTheme.typography.titleLarge)
                Spacer(Modifier.height(6.dp))
                Text("It is in this vault, and $rpId asked not to be given a second one. Sign in with the one you have.", color = colors.textMid, style = MaterialTheme.typography.bodyMedium)
                Spacer(Modifier.height(18.dp))
                PrimaryButton("OK", Modifier.fillMaxWidth()) { answerAlreadyHeld() }
            }
            return
        }
        Sheet {
            Text("Save a passkey for $rpId?", color = colors.text, style = MaterialTheme.typography.titleLarge)
            Spacer(Modifier.height(6.dp))
            Text(
                listOf(ask.userName, if (origin.verified) "Asked by $app" else "$app is asking, and only it can say it belongs to $rpId")
                    .filter { it.isNotEmpty() }.joinToString("\n"),
                color = colors.textMid,
                style = MaterialTheme.typography.bodyMedium,
            )
            error?.let {
                Spacer(Modifier.height(8.dp))
                Text(it, color = colors.danger, style = MaterialTheme.typography.bodyMedium)
            }
            Spacer(Modifier.height(18.dp))
            PrimaryButton("Save passkey", Modifier.fillMaxWidth()) {
                // Waving the check away leaves the sheet up, to try again or say no.
                verifyPerson("Save a passkey for $rpId", refused = {}) { verified ->
                    scope.launch {
                        try {
                            val response = PasskeyCalls.create(ask, origin, verified)
                            val out = Intent()
                            PendingIntentHandler.setCreateCredentialResponse(out, CreatePublicKeyCredentialResponse(response))
                            setResult(RESULT_OK, out)
                            finish()
                        } catch (failure: NativeFailure) {
                            error = failure.message
                        }
                    }
                }
            }
            Spacer(Modifier.height(10.dp))
            QuietButton("Not now", Modifier.fillMaxWidth()) { cancelCreate() }
        }
    }

    @Composable
    private fun GetStep() {
        val colors = palette
        val scope = rememberCoroutineScope()
        val request = remember { PendingIntentHandler.retrieveProviderGetCredentialRequest(intent) }
        val option = request?.credentialOptions?.filterIsInstance<GetPublicKeyCredentialOption>()?.firstOrNull()
        val origin = remember { request?.let { originOf(this, it.callingAppInfo) } }
        val ask = remember { option?.let { PasskeyCalls.parseGet(it.requestJson, origin?.host) } }
        val entry = intent.getStringExtra(PasskeyService.EXTRA_ENTRY)
        val credential = intent.getStringExtra(PasskeyService.EXTRA_CREDENTIAL)
        if (request == null || option == null || origin == null || ask == null || entry == null || credential == null) {
            LaunchedEffect(Unit) { cancelGet() }
            return
        }
        val rpId = ask.rpId
        val app = remember { Trust.labelOf(this, request.callingAppInfo.packageName) }
        var error by remember { mutableStateOf<String?>(null) }
        fun sign(refused: () -> Unit) {
            verifyPerson("Sign in to $rpId", refused) { verified ->
                scope.launch {
                    try {
                        val response = PasskeyCalls.sign(ask, entry, credential, origin, option.clientDataHash, verified)
                        val out = Intent()
                        PendingIntentHandler.setGetCredentialResponse(out, GetCredentialResponse(PublicKeyCredential(response)))
                        setResult(RESULT_OK, out)
                        finish()
                    } catch (failure: NativeFailure) {
                        error = failure.message
                    }
                }
            }
        }
        // A browser vouches for the site, so the system's own sheet was approval enough to ask
        // for the check. An app vouching only for itself has to be named first.
        if (origin.verified && error == null) {
            LaunchedEffect(Unit) { sign(refused = ::cancelGet) }
            return
        }
        Sheet {
            Text(if (origin.verified) "Could not sign in to $rpId" else "Sign in to $rpId from $app?", color = colors.text, style = MaterialTheme.typography.titleLarge)
            if (!origin.verified) {
                Spacer(Modifier.height(6.dp))
                Text("Only $app can say it belongs to $rpId. Go on only if you trust it.", color = colors.textMid, style = MaterialTheme.typography.bodyMedium)
            }
            error?.let {
                Spacer(Modifier.height(8.dp))
                Text(it, color = colors.danger, style = MaterialTheme.typography.bodyMedium)
            }
            Spacer(Modifier.height(18.dp))
            PrimaryButton(if (origin.verified) "Try again" else "Sign in", Modifier.fillMaxWidth()) { sign(refused = {}) }
            Spacer(Modifier.height(10.dp))
            QuietButton("Not now", Modifier.fillMaxWidth()) { cancelGet() }
        }
    }

    @Composable
    private fun Sheet(content: @Composable () -> Unit) {
        val colors = palette
        Box(Modifier.fillMaxSize().background(colors.ground).navigationBarsPadding(), contentAlignment = Alignment.BottomCenter) {
            Column(Modifier.fillMaxWidth().padding(22.dp)) { content() }
        }
    }
}
