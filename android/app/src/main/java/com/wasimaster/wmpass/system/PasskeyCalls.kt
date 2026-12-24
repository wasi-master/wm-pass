package com.wasimaster.wmpass.system

import com.wasimaster.wmpass.core.Pass
import java.security.MessageDigest
import java.util.Base64
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.add
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import kotlinx.serialization.json.putJsonObject

/** Where a request says it comes from, and whether that can be believed. */
internal class Origin(val origin: String, val host: String?, val verified: Boolean)

/** A passkey the vault holds for a site. */
internal class HeldPasskey(val entry: String, val credential: String, val name: String)

/** A site's request for a new passkey, as WebAuthn's JSON spells it. */
internal class CreateAsk(
    val rpId: String,
    val rpName: String,
    val userName: String,
    val userHandle: String,
    val challenge: String,
    /** Passkeys the site already has for this account, which it does not want a second of. */
    val excluded: Set<String>,
    /** Whether the site takes ES256, the one kind WM Pass makes. */
    val takesEs256: Boolean,
)

/** A site's request to sign in. */
internal class GetAsk(
    val rpId: String,
    val challenge: String,
    /** The passkeys the site will take. Empty means any. */
    val allowed: Set<String>,
)

/**
 * What passkeys say to the site on one side and to the vault on the other. Both speak base64url
 * with no padding, WebAuthn in its JSON and the Rust core in its replies, so values pass through
 * as they are.
 */
internal object PasskeyCalls {
    private const val ES256 = -7

    fun b64url(bytes: ByteArray): String = Base64.getUrlEncoder().withoutPadding().encodeToString(bytes)

    private fun bare(text: String) = text.trimEnd('=')

    private fun JsonObject.text(key: String): String? = (get(key) as? JsonPrimitive)?.contentOrNull

    private fun JsonObject.ids(key: String): Set<String> =
        (get(key) as? JsonArray).orEmpty().mapNotNull { (it as? JsonObject)?.text("id")?.let(::bare) }.toSet()

    /** Null for a request that cannot be read. [host] stands in for a relying party the site left out. */
    fun parseCreate(json: String, host: String?): CreateAsk? = runCatching {
        val root = Json.parseToJsonElement(json).jsonObject
        val rp = root["rp"]!!.jsonObject
        val user = root["user"]!!.jsonObject
        val rpId = (rp.text("id") ?: host).orEmpty().ifEmpty { return null }
        // Leaving the list empty asks for the defaults, and ES256 is one.
        val kinds = (root["pubKeyCredParams"] as? JsonArray).orEmpty().map { it.jsonObject["alg"]?.jsonPrimitive?.intOrNull }
        CreateAsk(
            rpId = rpId,
            rpName = rp.text("name").orEmpty().ifEmpty { rpId },
            userName = user.text("name").orEmpty().ifEmpty { user.text("displayName").orEmpty() },
            userHandle = bare(user.text("id")!!),
            challenge = bare(root.text("challenge")!!),
            excluded = root.ids("excludeCredentials"),
            takesEs256 = kinds.isEmpty() || ES256 in kinds,
        )
    }.getOrNull()

    /** Null for a request that cannot be read. [host] stands in for a relying party the site left out. */
    fun parseGet(json: String, host: String?): GetAsk? = runCatching {
        val root = Json.parseToJsonElement(json).jsonObject
        GetAsk(
            rpId = (root.text("rpId") ?: host).orEmpty().ifEmpty { return null },
            challenge = bare(root.text("challenge")!!),
            allowed = root.ids("allowCredentials"),
        )
    }.getOrNull()

    /** The passkeys held for [rpId]. None when [origin] may not use that domain. */
    private suspend fun held(rpId: String, origin: Origin?): List<HeldPasskey> = runCatching {
        Pass.plainCall("passkey.list") {
            put("rp_id", rpId)
            put("origin_host", origin?.host ?: rpId)
        }.json.jsonArray.map { row ->
            val fields = row.jsonObject
            HeldPasskey(
                entry = fields.text("id")!!,
                credential = fields.text("credential_id")!!,
                name = fields.text("user_name").orEmpty().ifEmpty { fields.text("title").orEmpty() },
            )
        }
    }.getOrDefault(emptyList())

    /** The passkeys that can answer [ask]. */
    suspend fun matching(ask: GetAsk, origin: Origin?): List<HeldPasskey> =
        held(ask.rpId, origin).filter { ask.allowed.isEmpty() || bare(it.credential) in ask.allowed }

    /** Whether the vault holds a passkey the site said it already has. */
    suspend fun alreadyHeld(ask: CreateAsk, origin: Origin): Boolean =
        ask.excluded.isNotEmpty() && held(ask.rpId, origin).any { bare(it.credential) in ask.excluded }

    private fun clientData(kind: String, challenge: String, origin: String): ByteArray =
        buildJsonObject {
            put("type", kind)
            put("challenge", challenge)
            put("origin", origin)
            put("crossOrigin", false)
        }.toString().toByteArray()

    /** Makes and keeps a passkey, and gives the answer the site is sent. */
    suspend fun create(ask: CreateAsk, origin: Origin, verified: Boolean): String {
        val made = Pass.change("passkey.create") {
            put("rp_id", ask.rpId)
            put("rp_name", ask.rpName)
            put("user_handle", ask.userHandle)
            put("user_name", ask.userName)
            put("user_verified", verified)
            put("origin_host", origin.host ?: ask.rpId)
        }.obj
        Pass.flush()
        val credential = made.text("credential_id")!!
        return buildJsonObject {
            put("id", credential)
            put("rawId", credential)
            put("type", "public-key")
            put("authenticatorAttachment", "platform")
            putJsonObject("clientExtensionResults") {}
            putJsonObject("response") {
                put("clientDataJSON", b64url(clientData("webauthn.create", ask.challenge, origin.origin)))
                put("attestationObject", made.text("attestation_object")!!)
                put("authenticatorData", made.text("authenticator_data")!!)
                put("publicKey", made.text("public_key_der")!!)
                put("publicKeyAlgorithm", ES256)
                putJsonArray("transports") { add("internal") }
            }
        }.toString()
    }

    /**
     * Signs in with a passkey, and gives the answer the site is sent. A browser that built the
     * client data itself passes its [clientDataHash], and that is what gets signed.
     */
    suspend fun sign(ask: GetAsk, entry: String, credential: String, origin: Origin, clientDataHash: ByteArray?, verified: Boolean): String {
        val data = clientData("webauthn.get", ask.challenge, origin.origin)
        val hash = clientDataHash ?: MessageDigest.getInstance("SHA-256").digest(data)
        val signed = Pass.plainCall("passkey.sign") {
            put("id", entry)
            put("credential_id", credential)
            put("client_data_hash", b64url(hash))
            put("user_verified", verified)
            put("origin_host", origin.host ?: ask.rpId)
        }.obj
        val id = signed.text("credential_id")!!
        return buildJsonObject {
            put("id", id)
            put("rawId", id)
            put("type", "public-key")
            put("authenticatorAttachment", "platform")
            putJsonObject("clientExtensionResults") {}
            putJsonObject("response") {
                put("clientDataJSON", b64url(data))
                put("authenticatorData", signed.text("authenticator_data")!!)
                put("signature", signed.text("signature")!!)
                put("userHandle", signed.text("user_handle")!!)
            }
        }.toString()
    }
}
