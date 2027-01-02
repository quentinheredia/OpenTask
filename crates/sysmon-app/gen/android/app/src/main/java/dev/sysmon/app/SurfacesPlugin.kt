package dev.sysmon.app

import android.Manifest
import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.Settings
import android.webkit.WebView
import androidx.activity.result.ActivityResult
import androidx.core.app.NotificationManagerCompat
import app.tauri.PermissionState
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

@InvokeArg
class SetSurfaceArgs {
  var surface: String = ""
  var on: Boolean = false
}

/** The switches in the app's overview. A permission is asked for only when its switch is turned on. */
@TauriPlugin(
  permissions = [Permission(strings = [Manifest.permission.POST_NOTIFICATIONS], alias = NOTIFICATIONS)],
)
class SurfacesPlugin(private val activity: Activity) : Plugin(activity) {
  /** Starts again what was on before the phone restarted or the app was stopped. */
  override fun load(webView: WebView) = Surfaces.apply(activity)

  @Command
  fun state(invoke: Invoke) = answer(invoke)

  @Command
  fun setSurface(invoke: Invoke) {
    val args = invoke.parseArgs(SetSurfaceArgs::class.java)
    when {
      args.surface == "card" && args.on -> turnOnCard(invoke)
      args.surface == "card" -> switch(invoke, Surface.CARD, false)
      args.surface == "overlay" && args.on -> turnOnOverlay(invoke)
      args.surface == "overlay" -> switch(invoke, Surface.OVERLAY, false)
      else -> invoke.reject("there is no surface called ${args.surface}")
    }
  }

  private fun turnOnCard(invoke: Invoke) {
    if (Build.VERSION.SDK_INT >= 33 && getPermissionState(NOTIFICATIONS) != PermissionState.GRANTED) {
      requestPermissionForAlias(NOTIFICATIONS, invoke, "afterNotificationRequest")
    } else {
      afterNotificationRequest(invoke)
    }
  }

  @PermissionCallback
  fun afterNotificationRequest(invoke: Invoke) {
    if (NotificationManagerCompat.from(activity).areNotificationsEnabled()) {
      switch(invoke, Surface.CARD, true)
    } else {
      invoke.reject(activity.getString(R.string.notifications_are_off))
    }
  }

  private fun turnOnOverlay(invoke: Invoke) {
    if (Settings.canDrawOverlays(activity)) return switch(invoke, Surface.OVERLAY, true)
    val settings = Intent(
      Settings.ACTION_MANAGE_OVERLAY_PERMISSION,
      Uri.fromParts("package", activity.packageName, null),
    )
    try {
      startActivityForResult(invoke, settings, "afterOverlayRequest")
    } catch (missing: ActivityNotFoundException) {
      invoke.reject(activity.getString(R.string.overlay_not_allowed))
    }
  }

  @ActivityCallback
  fun afterOverlayRequest(invoke: Invoke, @Suppress("UNUSED_PARAMETER") result: ActivityResult) {
    if (Settings.canDrawOverlays(activity)) {
      switch(invoke, Surface.OVERLAY, true)
    } else {
      invoke.reject(activity.getString(R.string.overlay_not_allowed))
    }
  }

  private fun switch(invoke: Invoke, surface: Surface, on: Boolean) {
    surface.set(activity, on)
    Surfaces.apply(activity)
    answer(invoke)
  }

  private fun answer(invoke: Invoke) = invoke.resolve(
    JSObject().apply {
      put("card", Surface.CARD.isOn(activity))
      put("overlay", Surface.OVERLAY.isOn(activity))
    },
  )
}

private const val NOTIFICATIONS = "notifications"
