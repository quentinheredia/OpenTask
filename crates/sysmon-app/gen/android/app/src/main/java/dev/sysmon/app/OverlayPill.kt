package dev.sysmon.app

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.PixelFormat
import android.graphics.Typeface
import android.util.TypedValue
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.WindowManager
import android.widget.TextView
import androidx.core.content.ContextCompat

/** The translucent pill over other apps. A finger drags it; it never takes the focus. */
class OverlayPill(private val context: Context) {
  private val windows = context.getSystemService(WindowManager::class.java)
  private val place = WindowManager.LayoutParams(
    WindowManager.LayoutParams.WRAP_CONTENT,
    WindowManager.LayoutParams.WRAP_CONTENT,
    WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY,
    WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE,
    PixelFormat.TRANSLUCENT,
  ).apply {
    title = "sysmon overlay"
    gravity = Gravity.TOP or Gravity.START
    x = dp(16)
    y = dp(64)
  }
  private val pill = TextView(context).apply {
    typeface = Typeface.MONOSPACE
    setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
    setTextColor(ContextCompat.getColor(context, R.color.readout_text))
    setBackgroundResource(R.drawable.overlay_pill)
    setPadding(dp(12), dp(6), dp(12), dp(6))
    maxLines = 1
    setOnTouchListener(Drag())
  }

  var isShown = false
    private set

  fun show(text: String) {
    pill.text = text
    if (isShown) return
    isShown = try {
      windows.addView(pill, place)
      true
    } catch (refused: WindowManager.BadTokenException) {
      // The permission went away in the meantime; the next refresh notices.
      false
    }
  }

  fun hide() {
    if (!isShown) return
    windows.removeView(pill)
    isShown = false
  }

  /** After the screen has turned, the old place can be outside it. */
  fun keepOnScreen() {
    val screen = context.resources.displayMetrics
    place.x = place.x.coerceIn(0, (screen.widthPixels - pill.width).coerceAtLeast(0))
    place.y = place.y.coerceIn(0, (screen.heightPixels - pill.height).coerceAtLeast(0))
    windows.updateViewLayout(pill, place)
  }

  private fun dp(value: Int) = (value * context.resources.displayMetrics.density).toInt()

  private inner class Drag : View.OnTouchListener {
    private var fromX = 0f
    private var fromY = 0f

    // Nothing to click: a tap does nothing, so there is none to announce.
    @SuppressLint("ClickableViewAccessibility")
    override fun onTouch(view: View, event: MotionEvent): Boolean {
      when (event.actionMasked) {
        MotionEvent.ACTION_DOWN -> {
          fromX = place.x - event.rawX
          fromY = place.y - event.rawY
        }
        MotionEvent.ACTION_MOVE -> {
          place.x = (fromX + event.rawX).toInt()
          place.y = (fromY + event.rawY).toInt()
          keepOnScreen()
        }
      }
      return true
    }
  }
}
