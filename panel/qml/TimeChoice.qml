// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import io.github.drazere.apklander

/// A choice of times in minutes, where 0 is right away. People can also enter any other time.
SettingChoice {
    id: control

    /// The usual times.
    required property list<int> minutes
    required property string rightAway
    /// "After %1 of sleep", for example.
    required property string after
    required property string never

    function time(minutes: int): string {
        if (minutes % 60) {
            return minutes === 1 ? qsTr("1 minute") : qsTr("%1 minutes").arg(minutes);
        }
        return minutes === 60 ? qsTr("1 hour") : qsTr("%1 hours").arg(minutes / 60);
    }

    describe: minutes => minutes === 0 ? rightAway : after.arg(time(minutes))
    choices: minutes.map(value => ({ text: describe(value), value }))
        .concat({ text: never, value: "never" }, { text: qsTr("Another time…"), value: null })
    onOtherRequested: {
        field.value = typeof value === "number" && value > 0 ? value : 15;
        dialog.open();
    }

    Kirigami.PromptDialog {
        id: dialog

        parent: Controls.Overlay.overlay
        title: control.text
        maximumWidth: Kirigami.Units.gridUnit * 20
        standardButtons: Kirigami.Dialog.Ok | Kirigami.Dialog.Cancel
        onOpened: {
            field.forceActiveFocus();
            // So that typing replaces the old number.
            (field.contentItem as TextInput)?.selectAll();
        }
        onAccepted: Daemon.set(control.key, field.value)

        RowLayout {
            spacing: Kirigami.Units.smallSpacing
            Controls.SpinBox {
                id: field
                from: 1
                to: 10080
                editable: true
                Accessible.name: qsTr("Minutes")
                Keys.onReturnPressed: dialog.accept()
                Keys.onEnterPressed: dialog.accept()
            }
            Controls.Label {
                text: qsTr("minutes")
            }
        }
    }
}
