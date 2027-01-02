package dev.sysmon.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ReadoutTest {
  private val readings = DeviceReadings(
    ramTotal = 8_000, ramAvailable = 2_000, lowMemory = false,
    storageTotal = 1_000, storageAvailable = 520,
    batteryPercent = 82, charging = false, batteryMilliamps = 450.0, batteryCelsius = 31.42,
    thermalStatus = 0, thermalHeadroom = null,
    rxPerSecond = 2_097_152, txPerSecond = 0,
  )
  private val unreported = readings.copy(
    batteryPercent = null, charging = null, batteryMilliamps = null, batteryCelsius = null,
    thermalStatus = null, rxPerSecond = null, txPerSecond = null,
  )

  @Test
  fun `a rate is the difference over the time between two looks`() {
    val meter = RateMeter()
    assertNull("nothing to compare with", meter.update(1_000, 0))
    assertEquals(500L, meter.update(2_000, 2_000))
    assertEquals(0L, meter.update(2_000, 4_000))
  }

  @Test
  fun `a rate starts over after a reset, a long gap or no counter`() {
    val meter = RateMeter()
    meter.update(5_000, 0)
    assertNull("the counter went back", meter.update(10, 1_000))
    assertEquals(90L, meter.update(100, 2_000))
    assertNull("an average of an hour is not live", meter.update(9_000, 3_602_000))
    assertNull("TrafficStats.UNSUPPORTED", meter.update(-1, 3_603_000))
    assertNull(meter.update(9_000, 3_604_000))
  }

  @Test
  fun `the card and the pill fit on their lines`() {
    assertEquals("RAM 75% · Storage 48% · Battery 82%", Readout.cardTitle(readings))
    assertEquals("31.4 °C · ↓ 2.0 M/s · ↑ 0 B/s", Readout.cardText(readings))
    assertEquals("75% | 31.4 °C | ↓ 2.0 M/s", Readout.pill(readings))
  }

  @Test
  fun `what the device does not report is n-a, not zero`() {
    assertEquals("RAM 75% · Storage 48% · Battery n/a", Readout.cardTitle(unreported))
    assertEquals("n/a · ↓ n/a · ↑ n/a", Readout.cardText(unreported))
    assertEquals("n/a", Readout.thermal(unreported.thermalStatus))
  }

  @Test
  fun `thermal statuses have Android's names`() {
    assertEquals("Normal", Readout.thermal(0))
    assertEquals("Severe", Readout.thermal(3))
    assertEquals("Shutdown", Readout.thermal(6))
  }
}
