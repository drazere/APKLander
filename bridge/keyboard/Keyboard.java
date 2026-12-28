// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.drazere.apklander.keyboard;

import android.inputmethodservice.InputMethodService;
import android.view.KeyCharacterMap;
import android.view.KeyEvent;
import android.view.inputmethod.InputConnection;

/**
 * Types the characters that Android's own US keyboard doesn't have. Android shows every key press to the keyboard app
 * before the app that is being used gets it, so these stay in order with all others. The bridge sends them as a key
 * without a code, with the character in place of the scan code. There is nothing to see on the screen.
 */
public class Keyboard extends InputMethodService {
    @Override
    public boolean onKeyDown(int code, KeyEvent event) {
        InputConnection text = getCurrentInputConnection();
        if (!isCharacter(event) || text == null) return super.onKeyDown(code, event);
        return text.commitText(new String(Character.toChars(event.getScanCode())), 1);
    }

    @Override
    public boolean onKeyUp(int code, KeyEvent event) {
        return isCharacter(event) || super.onKeyUp(code, event);
    }

    private static boolean isCharacter(KeyEvent event) {
        return event.getKeyCode() == KeyEvent.KEYCODE_UNKNOWN
                && event.getDeviceId() == KeyCharacterMap.VIRTUAL_KEYBOARD
                && event.getScanCode() > 0
                && Character.isValidCodePoint(event.getScanCode());
    }

    @Override
    public boolean onEvaluateInputViewShown() {
        super.onEvaluateInputViewShown();
        return false;
    }

    @Override
    public boolean onEvaluateFullscreenMode() {
        return false;
    }
}
