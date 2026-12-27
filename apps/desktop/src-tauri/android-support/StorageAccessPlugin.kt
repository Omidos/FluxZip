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

/** The optional all-files permission is never requested during startup. */
@TauriPlugin
class StorageAccessPlugin(private val activity: Activity) : Plugin(activity) {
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
