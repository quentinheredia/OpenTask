package dev.sysmon.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.content.res.Configuration
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import android.provider.Settings
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat

/**
 * Keeps the lock screen card and the floating overlay up to date while either
 * is switched on, and stops when neither is.
 *
 * It has a process of its own (see the manifest). In the app's process it
 * would keep the web page and the Rust collector running behind other apps.
 */
class SurfaceService : Service() {
  private val handler = Handler(Looper.getMainLooper())
  private val tick = object : Runnable {
    override fun run() {
      refresh()
      handler.postDelayed(this, TICK_MS)
    }
  }
  private val screen = object : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
      if (intent.action == Intent.ACTION_SCREEN_ON) startTicking() else stopTicking()
    }
  }
  private val overlay by lazy { OverlayPill(this) }
  private var ticks = 0

  override fun onCreate() {
    super.onCreate()
    getSystemService(NotificationManager::class.java).createNotificationChannel(
      // The lock screen hides IMPORTANCE_LOW unless the person changed a setting,
      // so this is silent by having no sound or vibration instead.
      NotificationChannel(CHANNEL, getString(R.string.card_channel), NotificationManager.IMPORTANCE_DEFAULT).apply {
        setSound(null, null)
        enableVibration(false)
        enableLights(false)
        description = getString(R.string.card_channel_description)
        lockscreenVisibility = Notification.VISIBILITY_PUBLIC
        setShowBadge(false)
      },
    )
    val filter = IntentFilter(Intent.ACTION_SCREEN_ON).apply { addAction(Intent.ACTION_SCREEN_OFF) }
    ContextCompat.registerReceiver(this, screen, filter, ContextCompat.RECEIVER_NOT_EXPORTED)
  }

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    when (intent?.action) {
      ACTION_CARD_OFF -> Surface.CARD.set(this, false)
      ACTION_OVERLAY_OFF -> Surface.OVERLAY.set(this, false)
    }
    // Android wants the notification after every start, even right before a stop.
    if (!goToForeground() || !Surfaces.anyOn(this)) {
      stopSelf()
      return START_NOT_STICKY
    }
    if (getSystemService(PowerManager::class.java).isInteractive) startTicking()
    return START_STICKY
  }

  override fun onConfigurationChanged(newConfig: Configuration) {
    super.onConfigurationChanged(newConfig)
    if (overlay.isShown) overlay.keepOnScreen()
  }

  override fun onDestroy() {
    stopTicking()
    unregisterReceiver(screen)
    overlay.hide()
    super.onDestroy()
  }

  override fun onBind(intent: Intent?): IBinder? = null

  private fun startTicking() {
    stopTicking()
    tick.run()
  }

  private fun stopTicking() = handler.removeCallbacks(tick)

  private fun refresh() {
    val now = DeviceReader.read(this)
    // The permission can be taken back at any time in the system settings.
    if (Surface.OVERLAY.isOn(this) && !Settings.canDrawOverlays(this)) {
      Surface.OVERLAY.set(this, false)
    }
    if (Surface.OVERLAY.isOn(this)) overlay.show(Readout.pill(now)) else overlay.hide()
    if (!Surfaces.anyOn(this)) {
      stopSelf()
      return
    }
    if (Surface.CARD.isOn(this)) {
      getSystemService(NotificationManager::class.java).notify(NOTIFICATION, card(now))
    }
    if (ticks++ % TICKS_PER_WIDGET_UPDATE == 0) DeviceWidget.update(this, now)
  }

  /** `false` if Android does not allow it now, as it may when it restarts the service itself. */
  private fun goToForeground(): Boolean {
    val notification = if (Surface.CARD.isOn(this)) card(DeviceReader.read(this)) else overlayNotice()
    val type = if (Build.VERSION.SDK_INT >= 34) ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE else 0
    return try {
      ServiceCompat.startForeground(this, NOTIFICATION, notification, type)
      true
    } catch (refused: IllegalStateException) {
      false
    }
  }

  private fun card(now: DeviceReadings): Notification = notification()
    .setContentTitle(Readout.cardTitle(now))
    .setContentText(Readout.cardText(now))
    .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
    // From Android 14 on it can be swiped away. That means "off", not "again in 2 seconds".
    .setDeleteIntent(command(ACTION_CARD_OFF))
    .build()

  /** A foreground service must show something. Without the card, it says only what runs. */
  private fun overlayNotice(): Notification = notification()
    .setContentTitle(getString(R.string.overlay_notice))
    .setVisibility(NotificationCompat.VISIBILITY_SECRET)
    .addAction(0, getString(R.string.turn_off), command(ACTION_OVERLAY_OFF))
    .build()

  private fun notification() = NotificationCompat.Builder(this, CHANNEL)
    .setSmallIcon(R.drawable.ic_stat_sysmon)
    .setContentIntent(openApp(this))
    .setCategory(NotificationCompat.CATEGORY_STATUS)
    .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
    .setOngoing(true)
    .setOnlyAlertOnce(true)
    .setShowWhen(false)

  private fun command(action: String): PendingIntent = PendingIntent.getService(
    this, 0, Intent(this, SurfaceService::class.java).setAction(action), PendingIntent.FLAG_IMMUTABLE,
  )

  companion object {
    private const val CHANNEL = "readings"
    private const val NOTIFICATION = 1
    private const val ACTION_CARD_OFF = "dev.sysmon.app.CARD_OFF"
    private const val ACTION_OVERLAY_OFF = "dev.sysmon.app.OVERLAY_OFF"
    private const val TICK_MS = 2_000L
    private const val TICKS_PER_WIDGET_UPDATE = 15

    fun openApp(context: Context): PendingIntent = PendingIntent.getActivity(
      context, 0, Intent(context, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE,
    )
  }
}
