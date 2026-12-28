// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import io.github.drazere.apklander

/// Shows what is in an app file and installs it.
Kirigami.ScrollablePage {
    id: page

    property alias source: file.source
    readonly property bool isUpdate: file.installed === "older"
    readonly property bool hasContent: file.name !== ""

    title: qsTr("Install an app")

    AppFile {
        id: file
        source: ""
    }

    ColumnLayout {
        spacing: Kirigami.Units.largeSpacing

        ColumnLayout {
            Layout.fillWidth: true
            Layout.topMargin: Kirigami.Units.gridUnit * 2
            spacing: Kirigami.Units.smallSpacing
            visible: page.hasContent

            AppIcon {
                Layout.alignment: Qt.AlignHCenter
                source: file.icon
                size: Kirigami.Units.iconSizes.enormous
            }
            Kirigami.Heading {
                Layout.fillWidth: true
                Layout.topMargin: Kirigami.Units.largeSpacing
                horizontalAlignment: Text.AlignHCenter
                text: file.name
                textFormat: Text.PlainText
                wrapMode: Text.Wrap
            }
            Note {
                text: qsTr("Version %1").arg(file.version)
            }
            Note {
                text: file.packageName
            }
        }

        Note {
            Layout.topMargin: Kirigami.Units.largeSpacing
            visible: page.hasContent && file.arm
            text: qsTr("Made for ARM processors. It runs here with the ARM translator, which makes it somewhat slower.")
        }
        Note {
            visible: page.hasContent && file.state !== AppFile.Done && text !== ""
            text: {
                switch (file.installed) {
                case "older":
                    return qsTr("An older version is installed. Updating keeps the app's data.");
                case "same":
                    return qsTr("This version is already installed. Installing it again keeps the app's data.");
                case "newer":
                    return qsTr("A newer version is already installed. Android doesn't go back to an older one. To do that, uninstall the app first, which also deletes its data.");
                default:
                    return qsTr("Only install apps from sources you trust.");
                }
            }
        }

        Kirigami.InlineMessage {
            Layout.fillWidth: true
            Layout.maximumWidth: Kirigami.Units.gridUnit * 30
            Layout.alignment: Qt.AlignHCenter
            visible: page.hasContent && file.state === AppFile.Failed
            type: Kirigami.MessageType.Error
            text: file.error
        }

        Controls.Button {
            Layout.alignment: Qt.AlignHCenter
            Layout.topMargin: Kirigami.Units.largeSpacing
            visible: page.hasContent && (file.state === AppFile.Ready || file.state === AppFile.Failed)
            enabled: file.installed !== "newer"
            text: page.isUpdate ? qsTr("Update") : file.installed === "same" ? qsTr("Install again") : qsTr("Install")
            icon.name: "run-install-symbolic"
            highlighted: true
            onClicked: file.install()
        }

        ColumnLayout {
            Layout.alignment: Qt.AlignHCenter
            Layout.topMargin: Kirigami.Units.largeSpacing
            visible: file.state === AppFile.Installing
            Controls.ProgressBar {
                Layout.preferredWidth: Kirigami.Units.gridUnit * 16
                value: file.progress
                // Android doesn't say how far it is with the rest.
                indeterminate: file.progress === 1
            }
            Note {
                text: file.progress < 1 ? qsTr("Copying…") : qsTr("Android is setting the app up…")
            }
        }

        ColumnLayout {
            Layout.alignment: Qt.AlignHCenter
            Layout.topMargin: Kirigami.Units.largeSpacing
            spacing: Kirigami.Units.largeSpacing
            visible: file.state === AppFile.Done
            RowLayout {
                Layout.alignment: Qt.AlignHCenter
                Kirigami.Icon {
                    source: "emblem-ok-symbolic"
                    implicitWidth: Kirigami.Units.iconSizes.small
                    implicitHeight: Kirigami.Units.iconSizes.small
                }
                Controls.Label {
                    text: page.isUpdate ? qsTr("Updated. It's in your app menu.") : qsTr("Installed. It's in your app menu.")
                }
            }
            RowLayout {
                Layout.alignment: Qt.AlignHCenter
                Controls.Button {
                    text: qsTr("Open")
                    icon.name: "media-playback-start-symbolic"
                    highlighted: true
                    onClicked: Daemon.open(file.packageName, page.Window.window)
                }
                Controls.Button {
                    text: qsTr("Show all apps")
                    onClicked: page.Kirigami.PageStack.pop()
                }
            }
        }
    }

    Kirigami.LoadingPlaceholder {
        parent: page
        anchors.centerIn: parent
        visible: file.state === AppFile.Reading && !page.hasContent
        text: Daemon.android === "starting" ? qsTr("Android is starting…") : Daemon.android === "downloading" ? qsTr("Android is being downloaded…") : qsTr("Reading the file…")
    }
    Kirigami.PlaceholderMessage {
        parent: page
        anchors.centerIn: parent
        width: parent.width - Kirigami.Units.gridUnit * 4
        visible: file.state === AppFile.Failed && !page.hasContent
        icon.name: "dialog-error-symbolic"
        text: qsTr("Can't install this file")
        explanation: file.error
        helpfulAction: Kirigami.Action {
            text: qsTr("Try again")
            icon.name: "view-refresh-symbolic"
            onTriggered: file.read()
        }
    }

    component Note: Controls.Label {
        Layout.fillWidth: true
        Layout.maximumWidth: Kirigami.Units.gridUnit * 30
        Layout.alignment: Qt.AlignHCenter
        horizontalAlignment: Text.AlignHCenter
        wrapMode: Text.Wrap
        textFormat: Text.PlainText
        color: Kirigami.Theme.disabledTextColor
    }
}
