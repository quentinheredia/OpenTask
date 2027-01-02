package dev.sysmon.app

import java.util.Locale
import kotlin.math.roundToInt

/** The readings as text, as the app's own pages write them. */
object Readout {
  private const val NOT_REPORTED = "n/a"
  private val THERMAL =
    arrayOf("Normal", "Light", "Moderate", "Severe", "Critical", "Emergency", "Shutdown")

  fun cardTitle(now: DeviceReadings) =
    "RAM ${percent(ramPercent(now))} · Storage ${percent(storagePercent(now))} · " +
      "Battery ${percent(now.batteryPercent)}"

  fun cardText(now: DeviceReadings) =
    "${celsius(now.batteryCelsius)} · ↓ ${rate(now.rxPerSecond)} · ↑ ${rate(now.txPerSecond)}"

  fun pill(now: DeviceReadings) =
    "${percent(ramPercent(now))} | ${celsius(now.batteryCelsius)} | ↓ ${rate(now.rxPerSecond)}"

  fun ramPercent(now: DeviceReadings) = used(now.ramTotal, now.ramAvailable)

  fun storagePercent(now: DeviceReadings) = used(now.storageTotal, now.storageAvailable)

  fun percent(value: Int?) = value?.let { "$it%" } ?: NOT_REPORTED

  fun celsius(value: Double?) =
    value?.let { String.format(Locale.ROOT, "%.1f °C", it) } ?: NOT_REPORTED

  fun thermal(status: Int?) = status?.let(THERMAL::getOrNull) ?: NOT_REPORTED

  fun rate(bytesPerSecond: Long?): String = when {
    bytesPerSecond == null -> NOT_REPORTED
    bytesPerSecond >= 1L shl 30 -> scaled(bytesPerSecond, 30, "%.1f G/s")
    bytesPerSecond >= 1L shl 20 -> scaled(bytesPerSecond, 20, "%.1f M/s")
    bytesPerSecond >= 1L shl 10 -> scaled(bytesPerSecond, 10, "%.0f K/s")
    else -> "$bytesPerSecond B/s"
  }

  private fun scaled(value: Long, bits: Int, format: String) =
    String.format(Locale.ROOT, format, value.toDouble() / (1L shl bits))

  private fun used(total: Long, available: Long): Int? =
    if (total > 0) ((total - available) * 100.0 / total).roundToInt() else null
}
