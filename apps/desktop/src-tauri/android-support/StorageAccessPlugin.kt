package com.omidos.fluxzip

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.os.storage.StorageManager
import android.provider.Settings
import app.tauri.annotation.Command
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

class OutgoingProvider : androidx.core.content.FileProvider()

@app.tauri.annotation.InvokeArg
class ShareArgs {
    lateinit var path: String
}

/** The optional all-files permission is never requested during startup. */
@TauriPlugin
class StorageAccessPlugin(private val activity: Activity) : Plugin(activity) {

    @Command
    fun shareFile(invoke: Invoke) {
        try {
            val file = java.io.File(invoke.parseArgs(ShareArgs::class.java).path).canonicalFile
            val root = java.io.File(activity.cacheDir, "outgoing").canonicalFile
            require(file.parentFile?.parentFile == root && file.isFile)
            val uri = androidx.core.content.FileProvider.getUriForFile(activity, activity.packageName + ".outgoing", file)
            val send = Intent(Intent.ACTION_SEND).apply {
                type = activity.contentResolver.getType(uri) ?: "application/octet-stream"
                putExtra(Intent.EXTRA_STREAM, uri)
                clipData = android.content.ClipData.newRawUri("FluxFiles", uri)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            activity.runOnUiThread {
                try {
                    activity.startActivity(Intent.createChooser(send, null))
                    invoke.resolve(JSObject())
                } catch (e: Exception) { invoke.reject(e.localizedMessage ?: "Unable to open share sheet") }
            }
        } catch (e: Exception) { invoke.reject(e.localizedMessage ?: "Unable to share file") }
    }

    @Command
    fun storageStatus(invoke: Invoke) {
        try {
            val granted = Build.VERSION.SDK_INT >= Build.VERSION_CODES.R &&
                Environment.isExternalStorageManager()
            val result = JSObject()
            result.put("granted", granted)
            val roots = JSArray()
            if (granted && Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                val manager = activity.getSystemService(StorageManager::class.java)
                manager?.storageVolumes.orEmpty().mapNotNull { it.directory }
                    .filter { it.isDirectory }
                    .map { it.canonicalPath }
                    .distinct().forEach { roots.put(it) }
                result.put("downloads", Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS).absolutePath)
                result.put("documents", Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOCUMENTS).absolutePath)
                result.put("pictures", Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_PICTURES).absolutePath)
            }
            result.put("roots", roots)
            invoke.resolve(result)
        } catch (e: Exception) {
            invoke.reject(e.localizedMessage ?: "Unable to inspect storage")
        }
    }

    /** Android 12+ wallpaper-derived tonal palettes; no personal wallpaper data is read. */
    @Command
    fun themePalette(invoke: Invoke) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
            invoke.resolve(JSObject())
            return
        }
        try {
            fun palette(roles: Map<String, String>): JSObject {
                val result = JSObject()
                for ((role, resource) in roles) {
                    val id = activity.resources.getIdentifier(resource, "color", "android")
                    if (id == 0) continue
                    val color = activity.resources.getColor(id, activity.theme)
                    result.put(role, String.format("#%06X", color and 0xFFFFFF))
                }
                return result
            }
            val result = JSObject()
            result.put("light", palette(mapOf(
                "primary" to "system_accent1_600", "on-primary" to "system_accent1_0",
                "container" to "system_accent1_100", "on-container" to "system_accent1_900",
                "surface" to "system_neutral1_10", "surface-low" to "system_neutral1_50",
                "surface-high" to "system_neutral1_100", "on-surface" to "system_neutral1_900",
                "on-variant" to "system_neutral2_700", "outline" to "system_neutral2_500",
                "outline-variant" to "system_neutral2_200"
            )))
            result.put("dark", palette(mapOf(
                "primary" to "system_accent1_200", "on-primary" to "system_accent1_800",
                "container" to "system_accent1_700", "on-container" to "system_accent1_100",
                "surface" to "system_neutral1_900", "surface-low" to "system_neutral1_800",
                "surface-high" to "system_neutral1_700", "on-surface" to "system_neutral1_100",
                "on-variant" to "system_neutral2_200", "outline" to "system_neutral2_400",
                "outline-variant" to "system_neutral2_700"
            )))
            invoke.resolve(result)
        } catch (_: Exception) {
            // Older/vendor resource layouts safely use the app's local M3 palette.
            invoke.resolve(JSObject())
        }
    }

    @Command
    fun manageStorage(invoke: Invoke) {
        activity.runOnUiThread {
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) {
                invoke.reject("Use the system file picker on Android 10 or earlier.")
                return@runOnUiThread
            }
            try {
                val intent = Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                    Uri.parse("package:" + activity.packageName))
                try {
                    activity.startActivity(intent)
                } catch (_: android.content.ActivityNotFoundException) {
                    activity.startActivity(Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION))
                }
                invoke.resolve(JSObject())
            } catch (e: Exception) {
                invoke.reject(e.localizedMessage ?: "Unable to open storage settings")
            }
        }
    }
}
