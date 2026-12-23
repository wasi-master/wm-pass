package com.wasimaster.wmpass.system

import android.content.Context
import android.content.Intent
import com.wasimaster.wmpass.core.Engine
import com.wasimaster.wmpass.ui.parts.Brands
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.nullable
import kotlinx.serialization.json.add
import kotlinx.serialization.json.addJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import kotlinx.serialization.json.putJsonObject

/**
 * What goes with a login's name, websites and apps, so each can suggest the others: Facebook
 * brings facebook.com, messenger.com and the Facebook, Lite and Messenger apps that are
 * installed. The engine knows the families; this tells it which brand a name or website is and
 * what is installed here. Everything is worked out on the phone.
 */
object Related {
    @Serializable
    class App(@SerialName("package") val pkg: String, @SerialName("name") val label: String)

    @Serializable
    class Found(val sites: List<String> = emptyList(), val apps: List<App> = emptyList(), val name: String? = null)

    @Serializable
    private class Read(val domain: String? = null)

    @Volatile private var launchable: List<App>? = null

    /** The apps a launcher shows, read once. */
    suspend fun installed(context: Context): List<App> = launchable ?: withContext(Dispatchers.IO) {
        val pm = context.packageManager
        val launcher = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
        pm.queryIntentActivities(launcher, 0)
            .map { it.activityInfo.applicationInfo }
            .distinctBy { it.packageName }
            .filter { it.packageName != context.packageName }
            .map { App(it.packageName, it.loadLabel(pm).toString()) }
            .sortedBy { it.label.lowercase() }
            .also { launchable = it }
    }

    /** The part of each web address a sign-in belongs to: `m.facebook.com/login` is facebook.com. IP addresses and names on your own network have none. */
    suspend fun domains(addresses: List<String>): Map<String, String> {
        if (addresses.isEmpty()) return emptyMap()
        val read = Engine.view("site.read", ListSerializer(Read.serializer().nullable), args = { putJsonArray("sites") { addresses.forEach { add(it) } } })
        return addresses.zip(read).mapNotNull { (address, site) -> site?.domain?.let { address to it } }.toMap()
    }

    /** The name of a well-known app that is not installed here, such as Messenger for `com.facebook.orca`. */
    suspend fun knownName(pkg: String): String? =
        Engine.view("related.apps", ListSerializer(App.serializer()), args = { putJsonArray("packages") { add(pkg) } }).firstOrNull()?.label

    private fun hostOf(address: String) = address.trim().substringAfter("://").substringBefore('/').substringBefore(':')

    /**
     * Suggestions for what is not there yet. [sites] and [apps] are what the login already has;
     * nothing already added comes back, and an app is suggested only when it is installed.
     */
    suspend fun find(context: Context, title: String, sites: List<String>, apps: List<String>): Found {
        val installed = installed(context)
        val (brand, siteBrands) = withContext(Dispatchers.Default) {
            val named = title.takeIf { it.isNotBlank() }?.let { Brands.find(context, null, it) }
            named to sites.filter { it.isNotBlank() }.mapNotNull { Brands.find(context, hostOf(it), "")?.name }.distinct()
        }
        return Engine.view("related.find", Found.serializer(), args = {
            put("title", title)
            putJsonArray("sites") { sites.filter { it.isNotBlank() }.forEach { add(it.trim()) } }
            putJsonArray("apps") { apps.forEach { add(it) } }
            brand?.let {
                putJsonObject("brand") {
                    put("name", it.name)
                    putJsonArray("domains") { it.domains.forEach { domain -> add(domain) } }
                }
            }
            putJsonArray("site_brands") { siteBrands.forEach { add(it) } }
            putJsonArray("installed") {
                installed.forEach { app ->
                    addJsonObject {
                        put("package", app.pkg)
                        put("name", app.label)
                    }
                }
            }
        })
    }
}
