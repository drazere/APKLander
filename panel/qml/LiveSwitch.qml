// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import org.kde.kirigamiaddons.formcard as FormCard
import io.github.drazere.apklander

/// A switch for something the daemon knows. A click asks for a change, and if that fails, the switch goes back.
FormCard.FormSwitchDelegate {
    id: control

    /// What is true now.
    required property bool current
    signal changeRequested(on: bool)

    checked: current
    // The first click removes the binding above.
    onCurrentChanged: checked = current
    // Not onClicked, because the second click of a double click changes the switch without it.
    onToggled: changeRequested(checked)

    Connections {
        target: Daemon
        function onFailed(): void {
            control.checked = control.current;
        }
    }
}
