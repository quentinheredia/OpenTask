package dev.sysmon.app

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.text.format.DateFormat
import android.widget.RemoteViews
import java.util.Date
import kotlin.concurrent.thread

/**
 * The home screen widget. Android updates it every 30 minutes, the shortest it
 * allows; ↻ does so at once, and [SurfaceService] while it runs anyway. The
 * time in the corner says how old the readings are.
 */
class DeviceWidget : AppWidgetProvider() {
  override fun onReceive(context: Context, intent: Intent) {
    super.onReceive(context, intent)
    if (intent.action == ACTION_REFRESH) readAndUpdate(context)
  }

  override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) = readAndUpdate(context)

  private fun readAndUpdate(context: Context) {
    val pending = goAsync()
    thread {
      try {
        // The network rate needs two looks.
        if (DeviceReader.read(context).rxPerSecond == null) Thread.sleep(RATE_WINDOW_MS)
        update(context, DeviceReader.read(context))
      } finally {
        pending.finish()
      }
    }
  }

  companion object {
    private const val ACTION_REFRESH = "dev.sysmon.app.REFRESH_WIDGET"
    private const val RATE_WINDOW_MS = 1_000L

    fun update(context: Context, now: DeviceReadings) {
      val manager = AppWidgetManager.getInstance(context) ?: return
      val widget = ComponentName(context, DeviceWidget::class.java)
      if (manager.getAppWidgetIds(widget).isEmpty()) return
      manager.updateAppWidget(widget, views(context, now))
    }

    private fun views(context: Context, now: DeviceReadings): RemoteViews {
      val ram = Readout.ramPercent(now)
      val storage = Readout.storagePercent(now)
      return RemoteViews(context.packageName, R.layout.device_widget).apply {
        setTextViewText(R.id.updated, DateFormat.getTimeFormat(context).format(Date()))
        setTextViewText(R.id.ram, Readout.percent(ram))
        setProgressBar(R.id.ram_bar, 100, ram ?: 0, false)
        setTextViewText(R.id.storage, Readout.percent(storage))
        setProgressBar(R.id.storage_bar, 100, storage ?: 0, false)
        setTextViewText(
          R.id.battery,
          "${Readout.percent(now.batteryPercent)} · ${Readout.celsius(now.batteryCelsius)}",
        )
        setTextViewText(R.id.thermal, Readout.thermal(now.thermalStatus))
        setTextViewText(
          R.id.network,
          "↓ ${Readout.rate(now.rxPerSecond)}  ↑ ${Readout.rate(now.txPerSecond)}",
        )
        setOnClickPendingIntent(R.id.widget, SurfaceService.openApp(context))
        setOnClickPendingIntent(R.id.refresh, refresh(context))
      }
    }

    private fun refresh(context: Context): PendingIntent = PendingIntent.getBroadcast(
      context,
      0,
      Intent(context, DeviceWidget::class.java).setAction(ACTION_REFRESH),
      PendingIntent.FLAG_IMMUTABLE,
    )
  }
}
