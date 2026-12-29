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
    onConfirmed: Daemon.download(google.checked)

    ColumnLayout {
        spacing: Kirigami.Units.largeSpacing

        Controls.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: qsTr("Apps run in an Android from the Waydroid project. It's a download of about 1 GB and needs 3 GB on the disk.")
        }
        Controls.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: qsTr("It comes with a translator for apps that are made for ARM processors, which most are. The translator belongs to Google and isn't free software.")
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
            font: Kirigami.Theme.smallFont
            text: qsTr("You can also add Google Play or another app store later.")
        }
    }
}
