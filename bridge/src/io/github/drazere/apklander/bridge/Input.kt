// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.drazere.apklander.bridge

import android.os.SystemClock
import android.view.InputDevice
import android.view.KeyCharacterMap
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.MotionEvent.PointerCoords
import android.view.MotionEvent.PointerProperties

/** Turns the daemon's input messages into Android events for one display. */
internal class Input(private val system: AndroidSystem, private val display: Int) {
    private class HeldKey(val start: Long, var repeats: Int = 0)

    private class Finger(val id: Int, val pointer: Int, var x: Float, var y: Float)

    private val fingers = ArrayList<Finger>()
    private var touchStart = 0L
    private var hovering = false
    private val heldKeys = HashMap<Int, HeldKey>()

    fun touch(phase: Int, id: Int, x: Float, y: Float) {
        val now = SystemClock.uptimeMillis()
        when (phase) {
            TOUCH_DOWN -> {
                if (fingers.any { it.id == id }) return
                if (hovering) hover(false, x, y)
                val pointer = (0 until MAX_POINTERS).firstOrNull { p -> fingers.none { it.pointer == p } } ?: return
                fingers += Finger(id, pointer, x, y)
                if (fingers.size == 1) touchStart = now
                sendTouch(now, MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN, fingers.lastIndex)
            }
            TOUCH_MOVE -> {
                val finger = fingers.find { it.id == id } ?: return
                finger.x = x
                finger.y = y
                sendTouch(now, MotionEvent.ACTION_MOVE, MotionEvent.ACTION_MOVE, 0)
            }
            TOUCH_UP -> {
                val index = fingers.indexOfFirst { it.id == id }
                if (index < 0) return
                sendTouch(now, MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP, index)
                fingers.removeAt(index)
            }
            TOUCH_CANCEL -> {
                if (fingers.isEmpty()) return
                sendTouch(now, MotionEvent.ACTION_CANCEL, MotionEvent.ACTION_CANCEL, 0)
                fingers.clear()
            }
        }
    }

    fun hover(inside: Boolean, x: Float, y: Float) {
        if (inside && !hovering) sendMouse(MotionEvent.ACTION_HOVER_ENTER, x, y)
        if (inside || hovering) sendMouse(if (inside) MotionEvent.ACTION_HOVER_MOVE else MotionEvent.ACTION_HOVER_EXIT, x, y)
        hovering = inside
    }

    fun scroll(x: Float, y: Float, horizontal: Float, vertical: Float) =
        sendMouse(MotionEvent.ACTION_SCROLL, x, y) {
            setAxisValue(MotionEvent.AXIS_HSCROLL, horizontal)
            setAxisValue(MotionEvent.AXIS_VSCROLL, vertical)
        }

    fun key(phase: Int, code: Int, meta: Int) {
        val now = SystemClock.uptimeMillis()
        val key = when (phase) {
            KEY_RELEASE -> heldKeys.remove(code)?.apply { repeats = 0 }
            KEY_PRESS -> HeldKey(now).also { heldKeys[code] = it }
            else -> heldKeys[code]?.apply { repeats++ }
        } ?: return
        sendKey(key.start, now, if (phase == KEY_RELEASE) KeyEvent.ACTION_UP else KeyEvent.ACTION_DOWN, code, key.repeats, meta)
    }

    /** Something that no key types. APKLander's keyboard app sees it first, and types it. */
    fun character(codePoint: Int) {
        val now = SystemClock.uptimeMillis()
        for (action in listOf(KeyEvent.ACTION_DOWN, KeyEvent.ACTION_UP)) {
            sendKey(now, now, action, KeyEvent.KEYCODE_UNKNOWN, scanCode = codePoint)
        }
    }

    private fun sendKey(start: Long, now: Long, action: Int, code: Int, repeats: Int = 0, meta: Int = 0, scanCode: Int = 0) =
        system.inject(
            KeyEvent(start, now, action, code, repeats, meta, KeyCharacterMap.VIRTUAL_KEYBOARD, scanCode, 0, InputDevice.SOURCE_KEYBOARD),
            display,
        )

    /** Android uses different actions for the first or last finger and for the ones in between. */
    private fun sendTouch(now: Long, single: Int, several: Int, index: Int) {
        val action = if (fingers.size == 1) single else several or (index shl MotionEvent.ACTION_POINTER_INDEX_SHIFT)
        val properties = Array(fingers.size) { i ->
            PointerProperties().apply { id = fingers[i].pointer; toolType = MotionEvent.TOOL_TYPE_FINGER }
        }
        val coords = Array(fingers.size) { i ->
            PointerCoords().apply { x = fingers[i].x; y = fingers[i].y; pressure = 1f; size = 1f }
        }
        send(now, touchStart, action, properties, coords, InputDevice.SOURCE_TOUCHSCREEN)
    }

    private fun sendMouse(action: Int, x: Float, y: Float, more: PointerCoords.() -> Unit = {}) {
        val now = SystemClock.uptimeMillis()
        val properties = PointerProperties().apply { id = 0; toolType = MotionEvent.TOOL_TYPE_MOUSE }
        val coords = PointerCoords().apply { this.x = x; this.y = y; more() }
        send(now, now, action, arrayOf(properties), arrayOf(coords), InputDevice.SOURCE_MOUSE)
    }

    private fun send(
        now: Long, start: Long, action: Int, properties: Array<PointerProperties>, coords: Array<PointerCoords>, source: Int,
    ) {
        val event = MotionEvent.obtain(start, now, action, coords.size, properties, coords, 0, 0, 1f, 1f, 0, 0, source, 0)
        system.inject(event, display)
        event.recycle()
    }

    private companion object {
        const val MAX_POINTERS = 16
        const val KEY_RELEASE = 0
        const val KEY_PRESS = 1
        const val TOUCH_DOWN = 0
        const val TOUCH_MOVE = 1
        const val TOUCH_UP = 2
        const val TOUCH_CANCEL = 3
    }
}
