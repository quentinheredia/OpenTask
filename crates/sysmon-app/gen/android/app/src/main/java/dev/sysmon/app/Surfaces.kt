package dev.sysmon.app

import android.content.Context
import android.content.Intent
import androidx.core.content.ContextCompat
import java.io.File

/**
 * What a person can switch on to see readings outside the app.
 *
 * Each choice is a file rather than a preference: the app and [SurfaceService]
 * run in two processes, and each process caches its `SharedPreferences`.
 */
enum class Surface(private val marker: String) {
  CARD("surface-card"),
  OVERLAY("surface-overlay");

  fun isOn(context: Context) = file(context).exists()

  fun set(context: Context, on: Boolean) {
    if (on) file(context).createNewFile() else file(context).delete()
  }

  private fun file(context: Context) = File(context.filesDir, marker)
}

object Surfaces {
  fun anyOn(context: Context) = Surface.entries.any { it.isOn(context) }

  /** Runs the service exactly while something needs it. Call it from the app in front. */
  fun apply(context: Context) {
    val service = Intent(context, SurfaceService::class.java)
    if (anyOn(context)) {
      ContextCompat.startForegroundService(context, service)
    } else {
      context.stopService(service)
    }
  }
}
