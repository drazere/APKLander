// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.kde.kirigamiaddons.formcard as FormCard
import io.github.drazere.apklander

/// Changes which Waydroid Android comes from.
FormCard.FormCardPage {
    id: page

    readonly property bool isMissing: Daemon.android === "missing"

    title: qsTr("Waydroid")

    /// What was clicked only counts once the daemon has done it.
    function showCurrent(): void {
        ours.checked = Qt.binding(() => Daemon.waydroid === ours.name);
        original.checked = Qt.binding(() => Daemon.waydroid === original.name);
    }

    component Choice: FormCard.FormRadioDelegate {
        /// What the daemon calls it.
        required property string name
        checked: Daemon.waydroid === name
        enabled: Daemon.state === Daemon.Running && Daemon.changing === ""
        onClicked: {
            if (Daemon.waydroid !== name) {
                confirm.name = name;
                confirm.open();
            }
        }
    }

    Confirm {
        id: confirm
        property string name
        readonly property bool isUpdate: name === Daemon.waydroid
        title: isUpdate ? qsTr("Update APKLander's version?") : name === ours.name ? qsTr("Change to APKLander's version?") : qsTr("Change to the original Waydroid?")
        subtitle: {
            const text = qsTr("This closes all Android apps and starts Android again. Your apps and their data stay.");
            return name === ours.name ? text + " " + qsTr("It's a download of 37 MB. If your Android is older than the one this version is for, that one is downloaded too, which is up to 1.4 GB.") : text;
        }
        action: isUpdate ? qsTr("Update") : qsTr("Change")
        actionIcon: "view-refresh-symbolic"
        onConfirmed: Daemon.changeWaydroid(name)
        onClosed: page.showCurrent()
    }
    DownloadAndroid {
        id: download
    }

    FormCard.FormCard {
        Layout.topMargin: Kirigami.Units.gridUnit
        visible: page.isMissing
        FormCard.FormTextDelegate {
            text: qsTr("Android isn't downloaded yet")
            description: Daemon.downloadProblem
        }
        FormCard.FormDelegateSeparator {}
        FormCard.FormButtonDelegate {
            text: qsTr("Download Android…")
            icon.name: "download-symbolic"
            onClicked: download.open()
        }
    }
    FormCard.FormSectionText {
        visible: page.isMissing
        text: qsTr("You can choose between APKLander's version of Waydroid and the original when you download it.")
    }

    FormCard.FormCard {
        Layout.topMargin: Kirigami.Units.gridUnit
        visible: !page.isMissing
        Choice {
            id: ours
            name: "apklander"
            text: qsTr("APKLander's version (recommended)")
            description: qsTr("The same Android, with fixes for sound and videos that stop after a while, dots in dark parts of videos, apps that crash when they play a video, and YouTube's limit of 1080p. It can also decode videos on the graphics chip")
        }
        FormCard.FormDelegateSeparator {}
        Choice {
            id: original
            name: "original"
            text: qsTr("Original")
            description: qsTr("Android just as the Waydroid project makes it")
        }
        FormCard.FormDelegateSeparator {
            visible: update.visible
        }
        FormCard.FormButtonDelegate {
            id: update
            visible: Daemon.hasOldFixes && Daemon.changing === ""
            enabled: Daemon.state === Daemon.Running
            text: qsTr("Update APKLander's version…")
            description: qsTr("There is a newer one than yours")
            icon.name: "update-none-symbolic"
            onClicked: {
                confirm.name = ours.name;
                confirm.open();
            }
        }
        FormCard.FormDelegateSeparator {
            visible: progress.visible
        }
        FormCard.AbstractFormDelegate {
            id: progress

            readonly property real part: Daemon.progress.waydroid ?? 0
            readonly property bool isArriving: Daemon.android === "downloading" && part > 0 && part < 1

            visible: Daemon.changing === "waydroid"
            background: null
            contentItem: ColumnLayout {
                Controls.Label {
                    text: progress.isArriving ? qsTr("Downloading… %1 %").arg(Math.floor(progress.part * 100)) : Daemon.android === "downloading" ? qsTr("Android is being changed…") : qsTr("Android is starting…")
                }
                Controls.ProgressBar {
                    Layout.fillWidth: true
                    value: progress.part
                    indeterminate: !progress.isArriving
                }
                Controls.Label {
                    visible: progress.isArriving && text !== ""
                    Layout.fillWidth: true
                    wrapMode: Text.Wrap
                    opacity: 0.7
                    font: Fonts.small
                    text: Daemon.downloadDetails
                }
            }
        }
    }
    FormCard.FormSectionText {
        visible: !page.isMissing
        text: qsTr("For sound that stops, the fix needs Linux 6.14 or newer. For more than 1080p in YouTube, also choose it on the page “Performance”. If YouTube was installed before, delete its data once on the page “Apps”, because it remembers what it could play.")
    }

    FormCard.FormCard {
        Layout.topMargin: Kirigami.Units.gridUnit
        FormCard.FormButtonDelegate {
            text: qsTr("More about APKLander's version")
            icon.name: "internet-services-symbolic"
            onClicked: Qt.openUrlExternally("https://github.com/drazere/waydroid#readme")
        }
    }
}
