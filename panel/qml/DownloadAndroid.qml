// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import io.github.drazere.apklander

/// Says what the first download brings, and starts it.
Confirm {
    id: dialog

    title: qsTr("Download Android?")
    action: qsTr("Download")
    actionIcon: "download-symbolic"
    onConfirmed: Daemon.download(google.checked, original.checked ? "original" : "apklander")

    ColumnLayout {
        spacing: Kirigami.Units.largeSpacing

        Controls.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            // Afterwards it takes about 1 GB less, because the downloaded files are deleted.
            text: qsTr("Apps run in an Android from the Waydroid project. It's a download of %1 GB, and needs %2 GB of free space on the disk.").arg((google.checked ? 1.4 : 1).toLocaleString(Qt.locale(), "f", google.checked ? 1 : 0)).arg((google.checked ? 4.5 : 3.5).toLocaleString(Qt.locale(), "f", 1))
        }
        Controls.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: qsTr("It comes with a translator for apps that are made for ARM processors, which most are. The translator belongs to Google and isn't free software.")
        }
        ColumnLayout {
            spacing: 0
            Controls.RadioButton {
                Layout.fillWidth: true
                checked: true
                text: qsTr("APKLander's version of Waydroid (recommended)")
            }
            Controls.Label {
                Layout.fillWidth: true
                leftPadding: Kirigami.Units.gridUnit + Kirigami.Units.largeSpacing
                wrapMode: Text.Wrap
                opacity: 0.7
                font: Fonts.small
                text: qsTr("The same Android, with fixes for sound, videos and apps that crash.")
            }
            Controls.RadioButton {
                id: original
                Layout.fillWidth: true
                text: qsTr("Original Waydroid")
            }
        }
        Controls.CheckBox {
            id: google
            Layout.fillWidth: true
            text: qsTr("With Google Play")
        }
        Controls.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            opacity: 0.7
            font: Fonts.small
            text: qsTr("You can change both later, and also add another app store.")
        }
    }
}
