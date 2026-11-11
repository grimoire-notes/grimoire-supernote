package io.github.ganten1998.grimoire.probe

import android.view.InputDevice
import android.view.MotionEvent
import java.lang.reflect.Method

/** Turning input events into text, and the statistics of one stroke or one hover. */
object Events {
    // Android 14 made the nanosecond stamps public under new names; Android 11 has them hidden
    // under the old ones. Try both, and fall back to milliseconds.
    private val eventNano: Method? = find("getEventTimeNanos") ?: find("getEventTimeNano")
    private val historicalNano: Method? =
        find("getHistoricalEventTimeNanos", Int::class.javaPrimitiveType!!)
            ?: find("getHistoricalEventTimeNano", Int::class.javaPrimitiveType!!)

    private fun find(name: String, vararg args: Class<*>): Method? =
        try { MotionEvent::class.java.getMethod(name, *args) } catch (_: Throwable) { null }

    val nanoSource: String
        get() = "event=${eventNano?.name ?: "none (ms)"} historical=${historicalNano?.name ?: "none (ms)"}"

    /** The sample's time in nanoseconds; history < 0 is the event's own (newest) sample. */
    fun timeNs(e: MotionEvent, history: Int): Long {
        try {
            if (history < 0) { (eventNano?.invoke(e) as? Long)?.let { return it } }
            else { (historicalNano?.invoke(e, history) as? Long)?.let { return it } }
        } catch (_: Throwable) { }
        return (if (history < 0) e.eventTime else e.getHistoricalEventTime(history)) * 1_000_000L
    }

    fun tool(type: Int): String = when (type) {
        MotionEvent.TOOL_TYPE_FINGER -> "FINGER"
        MotionEvent.TOOL_TYPE_STYLUS -> "STYLUS"
        MotionEvent.TOOL_TYPE_ERASER -> "ERASER"
        MotionEvent.TOOL_TYPE_MOUSE -> "MOUSE"
        MotionEvent.TOOL_TYPE_UNKNOWN -> "UNKNOWN"
        else -> "TOOL$type"
    }

    fun buttons(state: Int): String {
        if (state == 0) return "0"
        val names = ArrayList<String>()
        if (state and MotionEvent.BUTTON_PRIMARY != 0) names.add("PRIMARY")
        if (state and MotionEvent.BUTTON_SECONDARY != 0) names.add("SECONDARY")
        if (state and MotionEvent.BUTTON_TERTIARY != 0) names.add("TERTIARY")
        if (state and MotionEvent.BUTTON_BACK != 0) names.add("BACK")
        if (state and MotionEvent.BUTTON_FORWARD != 0) names.add("FORWARD")
        if (state and MotionEvent.BUTTON_STYLUS_PRIMARY != 0) names.add("STYLUS_PRIMARY")
        if (state and MotionEvent.BUTTON_STYLUS_SECONDARY != 0) names.add("STYLUS_SECONDARY")
        return "0x" + Integer.toHexString(state) + "(" + names.joinToString("+") + ")"
    }

    fun sources(source: Int): String {
        val names = ArrayList<String>()
        fun has(mask: Int, name: String) { if (source and mask == mask) names.add(name) }
        has(InputDevice.SOURCE_KEYBOARD, "KEYBOARD")
        has(InputDevice.SOURCE_DPAD, "DPAD")
        has(InputDevice.SOURCE_GAMEPAD, "GAMEPAD")
        has(InputDevice.SOURCE_TOUCHSCREEN, "TOUCHSCREEN")
        has(InputDevice.SOURCE_MOUSE, "MOUSE")
        has(InputDevice.SOURCE_STYLUS, "STYLUS")
        has(InputDevice.SOURCE_BLUETOOTH_STYLUS, "BLUETOOTH_STYLUS")
        has(InputDevice.SOURCE_TRACKBALL, "TRACKBALL")
        has(InputDevice.SOURCE_TOUCHPAD, "TOUCHPAD")
        has(InputDevice.SOURCE_JOYSTICK, "JOYSTICK")
        has(InputDevice.SOURCE_ROTARY_ENCODER, "ROTARY")
        return "0x" + Integer.toHexString(source) + "(" + names.joinToString("+") + ")"
    }

    /** Every field of an event that is not at its default, pointer by pointer. */
    fun describe(e: MotionEvent): String {
        val sb = StringBuilder(320)
        sb.append(MotionEvent.actionToString(e.action))
        sb.append(" t=").append(e.eventTime).append("ms")
        sb.append(" down=").append(e.downTime)
        sb.append(" src=").append(sources(e.source))
        sb.append(" dev=").append(e.deviceId)
        sb.append(" btn=").append(buttons(e.buttonState))
        if (e.actionButton != 0) sb.append(" actionBtn=").append(buttons(e.actionButton))
        if (e.flags != 0) sb.append(" flags=0x").append(Integer.toHexString(e.flags))
        if (e.metaState != 0) sb.append(" meta=0x").append(Integer.toHexString(e.metaState))
        if (e.edgeFlags != 0) sb.append(" edge=0x").append(Integer.toHexString(e.edgeFlags))
        sb.append(" hist=").append(e.historySize)
        sb.append(" pointers=").append(e.pointerCount)
        for (p in 0 until e.pointerCount) {
            sb.append(" | id=").append(e.getPointerId(p))
            sb.append(' ').append(tool(e.getToolType(p)))
            sb.append(" x=").append(e.getX(p)).append(" y=").append(e.getY(p))
            // Axes 0 and 1 are x and y; print every other axis that carries a value.
            for (axis in 2..47) {
                val v = e.getAxisValue(axis, p)
                if (v != 0f) sb.append(' ').append(MotionEvent.axisToString(axis).removePrefix("AXIS_"))
                    .append('=').append(v)
            }
        }
        return sb.toString()
    }
}

/** What one contact (or one hover) delivered, summed up when it ends. */
class StrokeStats(private val what: String) {
    private var events = 0
    private var samples = 0
    private var maxHistory = 0
    private var pMin = Float.MAX_VALUE
    private var pMax = -Float.MAX_VALUE
    private val pressures = HashSet<Float>()
    private var tiltMin = Float.MAX_VALUE
    private var tiltMax = -Float.MAX_VALUE
    private var orientMin = Float.MAX_VALUE
    private var orientMax = -Float.MAX_VALUE
    private var distMin = Float.MAX_VALUE
    private var distMax = -Float.MAX_VALUE
    private val tools = java.util.TreeSet<String>()
    private val buttons = java.util.TreeSet<String>()
    private val sourcesSeen = java.util.TreeSet<String>()
    private var times = LongArray(4096)
    private var eventMsFirst = 0L
    private var eventMsLast = 0L

    val sampleCount: Int get() = samples

    fun event(e: MotionEvent) {
        if (events == 0) eventMsFirst = e.eventTime
        eventMsLast = e.eventTime
        events++
        if (e.historySize > maxHistory) maxHistory = e.historySize
        tools.add(Events.tool(e.getToolType(0)))
        buttons.add(Events.buttons(e.buttonState))
        sourcesSeen.add(Events.sources(e.source))
    }

    fun sample(timeNs: Long, pressure: Float, tilt: Float, orientation: Float, distance: Float) {
        if (samples == times.size) times = times.copyOf(times.size * 2)
        times[samples++] = timeNs
        if (pressure < pMin) pMin = pressure
        if (pressure > pMax) pMax = pressure
        if (pressures.size < 20000) pressures.add(pressure)
        if (tilt < tiltMin) tiltMin = tilt
        if (tilt > tiltMax) tiltMax = tilt
        if (orientation < orientMin) orientMin = orientation
        if (orientation > orientMax) orientMax = orientation
        if (distance < distMin) distMin = distance
        if (distance > distMax) distMax = distance
    }

    fun summary(): String {
        if (samples == 0) return "$what: no samples (events=$events)"
        val sb = StringBuilder(320)
        sb.append(what).append(": events=").append(events).append(" samples=").append(samples)
        sb.append(" maxHistory=").append(maxHistory)
        val spanNs = times[samples - 1] - times[0]
        sb.append(" span=").append(spanNs / 1_000_000).append("ms")
        if (samples > 1 && spanNs > 0) {
            sb.append(" rate=").append(String.format("%.1f", (samples - 1) * 1e9 / spanNs)).append("Hz")
            val gaps = LongArray(samples - 1) { times[it + 1] - times[it] }
            var zero = 0
            var backwards = 0
            var wholeMs = 0
            for (g in gaps) {
                if (g == 0L) zero++
                if (g < 0L) backwards++
                if (g % 1_000_000L == 0L) wholeMs++
            }
            gaps.sort()
            fun us(i: Int) = gaps[i.coerceIn(0, gaps.size - 1)] / 1000
            sb.append(" gap_us[min/med/p95/max]=").append(us(0)).append('/').append(us(gaps.size / 2))
                .append('/').append(us(gaps.size * 95 / 100)).append('/').append(us(gaps.size - 1))
            sb.append(" zeroGaps=").append(zero).append(" backwards=").append(backwards)
            // All gaps whole milliseconds means the stamps are millisecond ones in disguise.
            sb.append(" wholeMsGaps=").append(wholeMs).append('/').append(gaps.size)
        }
        sb.append(" pressure[min/max/distinct]=").append(pMin).append('/').append(pMax).append('/')
            .append(pressures.size)
        sb.append(" TILT[min/max]=").append(tiltMin).append('/').append(tiltMax)
        sb.append(" ORIENTATION[min/max]=").append(orientMin).append('/').append(orientMax)
        sb.append(" DISTANCE[min/max]=").append(distMin).append('/').append(distMax)
        sb.append(" tools=").append(tools).append(" buttons=").append(buttons)
        sb.append(" sources=").append(sourcesSeen)
        sb.append(" eventTime[first/last]=").append(eventMsFirst).append('/').append(eventMsLast)
        return sb.toString()
    }
}
