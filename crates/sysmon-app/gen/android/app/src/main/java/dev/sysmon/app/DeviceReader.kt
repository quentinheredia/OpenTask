package dev.sysmon.app

import android.app.ActivityManager
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.net.TrafficStats
import android.os.BatteryManager
import android.os.Build
import android.os.Environment
import android.os.PowerManager
import android.os.StatFs
import android.os.SystemClock
import androidx.annotation.Keep
import kotlin.math.abs

/** One look at the device. `null` is what it does not report, which is not 0. */
data class DeviceReadings(
  val ramTotal: Long,
  val ramAvailable: Long,
  val lowMemory: Boolean,
  val storageTotal: Long,
  val storageAvailable: Long,
  val batteryPercent: Int?,
  val charging: Boolean?,
  /** Into or out of the battery, always positive: makers disagree on the sign. */
  val batteryMilliamps: Double?,
  val batteryCelsius: Double?,
  /** `PowerManager.THERMAL_STATUS_*`. */
  val thermalStatus: Int?,
  /** 1.0 is where severe throttling starts. */
  val thermalHeadroom: Float?,
  val rxPerSecond: Long?,
  val txPerSecond: Long?,
)

/**
 * What Android tells every app about the device. It only asks: no listener is
 * registered, so there is none to leave behind.
 */
@Keep
object DeviceReader {
  /** Android answers `getThermalHeadroom` about once a second, and a rate needs some time to pass. */
  private const val FRESH_MS = 900L
  private const val HEADROOM_FORECAST_SECONDS = 10

  private val received = RateMeter()
  private val sent = RateMeter()
  private var last: DeviceReadings? = null
  private var lastAt = 0L

  @Synchronized
  fun read(context: Context): DeviceReadings {
    val now = SystemClock.elapsedRealtime()
    last?.let { if (now - lastAt < FRESH_MS) return it }
    return look(context.applicationContext, now).also {
      last = it
      lastAt = now
    }
  }

  /**
   * For Rust (`read_device_readings`), which wants the order of
   * `DeviceOverview::from_readings` and NaN for `null`.
   */
  @JvmStatic
  fun readAsArray(context: Context): DoubleArray = read(context).run {
    doubleArrayOf(
      ramTotal.toDouble(),
      ramAvailable.toDouble(),
      lowMemory.toDouble(),
      storageTotal.toDouble(),
      storageAvailable.toDouble(),
      batteryPercent.orNaN(),
      charging?.toDouble().orNaN(),
      batteryMilliamps.orNaN(),
      batteryCelsius.orNaN(),
      thermalStatus.orNaN(),
      thermalHeadroom.orNaN(),
      rxPerSecond.orNaN(),
      txPerSecond.orNaN(),
    )
  }

  private fun look(context: Context, now: Long): DeviceReadings {
    val memory = ActivityManager.MemoryInfo()
    context.getSystemService(ActivityManager::class.java).getMemoryInfo(memory)
    val storage = StatFs(Environment.getDataDirectory().path)
    val power = context.getSystemService(PowerManager::class.java)
    // A sticky broadcast: with no receiver this only returns the latest one.
    val battery = context.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
      ?.takeIf { it.getBooleanExtra(BatteryManager.EXTRA_PRESENT, true) }

    return DeviceReadings(
      ramTotal = memory.totalMem,
      ramAvailable = memory.availMem,
      lowMemory = memory.lowMemory,
      storageTotal = storage.totalBytes,
      storageAvailable = storage.availableBytes,
      batteryPercent = battery?.let(::percent),
      charging = battery?.int(BatteryManager.EXTRA_STATUS)?.let {
        it == BatteryManager.BATTERY_STATUS_CHARGING || it == BatteryManager.BATTERY_STATUS_FULL
      },
      batteryMilliamps = battery?.let { milliamps(context) },
      batteryCelsius = battery?.int(BatteryManager.EXTRA_TEMPERATURE)?.let { it / 10.0 },
      thermalStatus = if (Build.VERSION.SDK_INT >= 29) power.currentThermalStatus else null,
      thermalHeadroom = if (Build.VERSION.SDK_INT >= 30) {
        power.getThermalHeadroom(HEADROOM_FORECAST_SECONDS).takeIf { it.isFinite() }
      } else {
        null
      },
      rxPerSecond = received.update(TrafficStats.getTotalRxBytes(), now),
      txPerSecond = sent.update(TrafficStats.getTotalTxBytes(), now),
    )
  }

  private fun percent(battery: Intent): Int? {
    val level = battery.int(BatteryManager.EXTRA_LEVEL) ?: return null
    val scale = battery.int(BatteryManager.EXTRA_SCALE) ?: return null
    return if (scale > 0) level * 100 / scale else null
  }

  private fun milliamps(context: Context): Double? {
    val microamps = context.getSystemService(BatteryManager::class.java)
      .getIntProperty(BatteryManager.BATTERY_PROPERTY_CURRENT_NOW)
    return if (microamps == Int.MIN_VALUE) null else abs(microamps / 1000.0)
  }

  private fun Intent.int(name: String): Int? =
    getIntExtra(name, Int.MIN_VALUE).takeIf { it != Int.MIN_VALUE }

  private fun Boolean.toDouble() = if (this) 1.0 else 0.0
  private fun Number?.orNaN() = this?.toDouble() ?: Double.NaN
}

/** Turns a counter of bytes since boot into bytes per second. */
class RateMeter {
  private var bytes = -1L
  private var at = 0L

  /** `null` when there is no recent earlier count to compare with. */
  fun update(total: Long, nowMs: Long): Long? {
    val elapsed = nowMs - at
    val rate = if (bytes >= 0 && total >= bytes && elapsed in 1..LONGEST_GAP_MS) {
      (total - bytes) * 1000 / elapsed
    } else {
      null
    }
    bytes = total
    at = nowMs
    return rate
  }

  private companion object {
    /** The average over a longer time is not what the network does now. */
    const val LONGEST_GAP_MS = 10_000L
  }
}
