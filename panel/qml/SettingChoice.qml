// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import org.kde.kirigamiaddons.formcard as FormCard
import io.github.drazere.apklander

FormCard.FormComboBoxDelegate {
    id: control

    required property string key
    /// Objects with a `text` for people and a `value`.
    required property var choices
    /// Text for a value that isn't one of the choices, because it was set in the file.
    property var describe: value => String(value)
    readonly property var value: Daemon.settings[key]
    readonly property int known: choices.findIndex(choice => choice.value === value)
    readonly property int current: known >= 0 || value === undefined ? known : choices.length

    enabled: Daemon.state === Daemon.Running && !Daemon.fixed.includes(key)
    // The file can hold a value that isn't one of the usual choices.
    model: known >= 0 || value === undefined ? choices : choices.concat({ text: describe(value), value })
    textRole: "text"
    valueRole: "value"
    currentIndex: current
    // The first choice removes the binding above.
    onCurrentChanged: currentIndex = current
    // The control hands a new list on after this, and then selects its first entry.
    onModelChanged: Qt.callLater(() => control.currentIndex = control.current)
    onActivated: Daemon.set(key, currentValue)

    Connections {
        target: Daemon
        function onFailed(): void {
            control.currentIndex = control.current;
        }
    }
}
