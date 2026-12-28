// SPDX-License-Identifier: GPL-3.0-or-later
import io.github.drazere.apklander

LiveSwitch {
    required property string key

    enabled: Daemon.state === Daemon.Running && !Daemon.fixed.includes(key)
    current: Daemon.settings[key] ?? false
    onChangeRequested: on => Daemon.set(key, on)
}
