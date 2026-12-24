package com.wasimaster.wmpass.system

import androidx.credentials.PublicKeyCredential
import com.wasimaster.wmpass.R
import com.wasimaster.wmpass.core.LockState
import com.wasimaster.wmpass.core.Pass
import java.security.KeyFactory
import java.security.MessageDigest
import java.security.Signature
import java.security.spec.X509EncodedKeySpec
import java.util.Base64
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.GraphicsMode
import org.xmlpull.v1.XmlPullParser

/** Shares the other Robolectric tests' sandbox by taking their graphics mode: the native library loads once per process. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class PasskeyCallsTest {
    private val browser = Origin("https://login.example.com", "login.example.com", true)

    // Sixteen bytes that need both of base64's changed letters, and padding in the plain kind.
    private val user = "-_-_-_-_-_-_-_-_-_-_-w"

    private fun createJson(excluded: String = "", kinds: String = """{"type":"public-key","alg":-7}""") =
        """{"rp":{"id":"example.com","name":"Example"},"user":{"id":"$user","name":"me@example.com","displayName":"Me"},""" +
            """"challenge":"Y2hhbGxlbmdl","pubKeyCredParams":[$kinds],"excludeCredentials":[$excluded]}"""

    private fun getJson(allowed: String = "") = """{"rpId":"example.com","challenge":"Y2hhbGxlbmdl","allowCredentials":[$allowed]}"""

    private fun bytes(text: String): ByteArray = Base64.getUrlDecoder().decode(text)

    private fun JsonObject.text(key: String) = get(key)!!.jsonPrimitive.content

    private suspend fun openVault() {
        Pass.init(RuntimeEnvironment.getApplication())
        if (Pass.state.value is LockState.Unlocked) Pass.lock()
        val password = "correct horse battery staple".toByteArray()
        if (Pass.state.value is LockState.NoVault) Pass.create("Personal", password) else Pass.unlock(password)
        Pass.entries.value.forEach { entry -> Pass.change("entry.purge") { put("id", entry.id) } }
    }

    @Test
    fun `the phone is told WM Pass takes the very type apps ask for`() {
        val xml = RuntimeEnvironment.getApplication().resources.getXml(R.xml.credentials_provider)
        val named = mutableListOf<String?>()
        while (xml.next() != XmlPullParser.END_DOCUMENT) {
            if (xml.eventType == XmlPullParser.START_TAG && xml.name == "capability") named += xml.getAttributeValue(null, "name")
        }
        assertEquals(listOf<String?>(PublicKeyCredential.TYPE_PUBLIC_KEY_CREDENTIAL), named)
    }

    @Test
    fun `a passkey made for a site signs in to it`() = runBlocking {
        openVault()
        val made = Json.parseToJsonElement(PasskeyCalls.create(PasskeyCalls.parseCreate(createJson(), null)!!, browser, true)).jsonObject
        assertEquals("the new item is listed at once", 1, Pass.entries.value.size)
        val response = made["response"]!!.jsonObject
        val key = KeyFactory.getInstance("EC").generatePublic(X509EncodedKeySpec(bytes(response.text("publicKey"))))
        val created = Json.parseToJsonElement(String(bytes(response.text("clientDataJSON")))).jsonObject
        assertEquals("webauthn.create", created.text("type"))
        assertEquals("Y2hhbGxlbmdl", created.text("challenge"))
        assertEquals("https://login.example.com", created.text("origin"))

        val ask = PasskeyCalls.parseGet(getJson("""{"type":"public-key","id":"${made.text("id")}"}"""), null)!!
        val held = PasskeyCalls.matching(ask, browser).single()
        assertEquals("me@example.com", held.name)
        val signed = Json.parseToJsonElement(PasskeyCalls.sign(ask, held.entry, held.credential, browser, null, true)).jsonObject
        assertEquals(made.text("id"), signed.text("rawId"))
        val answer = signed["response"]!!.jsonObject
        assertEquals("the account comes back as the site gave it", user, answer.text("userHandle"))
        val data = bytes(answer.text("authenticatorData"))
        assertTrue("user verified", data[32].toInt() and 0x04 != 0)
        fun signs(over: ByteArray, signature: String) = Signature.getInstance("SHA256withECDSA").run {
            initVerify(key)
            update(data + over)
            verify(bytes(signature))
        }
        assertTrue(signs(MessageDigest.getInstance("SHA-256").digest(bytes(answer.text("clientDataJSON"))), answer.text("signature")))

        // A browser signs over client data of its own.
        val hash = ByteArray(32) { 0xfb.toByte() }
        val browsers = Json.parseToJsonElement(PasskeyCalls.sign(ask, held.entry, held.credential, browser, hash, true)).jsonObject
        assertTrue(signs(hash, browsers["response"]!!.jsonObject.text("signature")))
        Pass.lock()
    }

    @Test
    fun `only the passkeys a site will take are offered, and only to that site`() = runBlocking {
        openVault()
        val ask = PasskeyCalls.parseCreate(createJson(), null)!!
        val first = Json.parseToJsonElement(PasskeyCalls.create(ask, browser, true)).jsonObject.text("id")
        PasskeyCalls.create(ask, browser, true)
        assertEquals("no list means any", 2, PasskeyCalls.matching(PasskeyCalls.parseGet(getJson(), null)!!, browser).size)
        val one = PasskeyCalls.parseGet(getJson("""{"id":"$first"}"""), null)!!
        assertEquals(listOf(first), PasskeyCalls.matching(one, browser).map { it.credential })
        assertTrue(PasskeyCalls.matching(PasskeyCalls.parseGet(getJson("""{"id":"AAAA"}"""), null)!!, browser).isEmpty())
        assertTrue(PasskeyCalls.matching(one, Origin("https://evil.test", "evil.test", true)).isEmpty())

        assertTrue(PasskeyCalls.alreadyHeld(PasskeyCalls.parseCreate(createJson(excluded = """{"id":"$first"}"""), null)!!, browser))
        assertFalse(PasskeyCalls.alreadyHeld(PasskeyCalls.parseCreate(createJson(excluded = """{"id":"AAAA"}"""), null)!!, browser))
        assertFalse(PasskeyCalls.alreadyHeld(ask, browser))
        Pass.lock()
    }

    @Test
    fun `requests are read as sites write them`() {
        assertFalse(PasskeyCalls.parseCreate(createJson(kinds = """{"type":"public-key","alg":-257}"""), null)!!.takesEs256)
        assertTrue("an empty list asks for the defaults", PasskeyCalls.parseCreate(createJson(kinds = ""), null)!!.takesEs256)
        assertEquals("a site may leave its domain out", "example.com", PasskeyCalls.parseGet("""{"challenge":"AA"}""", "example.com")!!.rpId)
        assertNull(PasskeyCalls.parseGet("""{"challenge":"AA"}""", null))
        assertNull(PasskeyCalls.parseGet("not json", "example.com"))
        assertNull(PasskeyCalls.parseCreate("""{"rp":{"id":"example.com"}}""", null))
    }
}
