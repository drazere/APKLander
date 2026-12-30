// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Dialogs
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.kde.kirigami.delegates as Delegates
import io.github.drazere.apklander

Kirigami.ScrollablePage {
    id: page

    title: qsTr("Apps")

    titleDelegate: Kirigami.SearchField {
        Layout.fillWidth: true
        Layout.maximumWidth: Kirigami.Units.gridUnit * 20
        placeholderText: qsTr("Search apps…")
        enabled: Daemon.state === Daemon.Running
        onTextChanged: appList.search = text
    }

    actions: Kirigami.Action {
        text: qsTr("Install…")
        icon.name: "list-add-symbolic"
        tooltip: qsTr("Install an app from a file")
        enabled: Daemon.state === Daemon.Running
        onTriggered: chooseFile.open()
    }

    FileDialog {
        id: chooseFile
        title: qsTr("Choose an app to install")
        nameFilters: [qsTr("Android apps (%1)").arg("*.apk *.xapk *.apks *.apkm"), qsTr("All files (%1)").arg("*")]
        onAccepted: page.Kirigami.PageStack.push(Qt.createComponent("io.github.drazere.apklander", "InstallPage"), { source: selectedFile })
    }

    header: Kirigami.InlineMessage {
        position: Kirigami.InlineMessage.Position.Header
        visible: Daemon.android === "running" && Daemon.problem !== ""
        type: Kirigami.MessageType.Warning
        text: Daemon.problem
    }

    ListView {
        id: view

        model: AppList {
            id: appList
            apps: Daemon.apps
        }
        currentIndex: -1

        section.property: "system"
        section.delegate: Kirigami.ListSectionHeader {
            required property string section
            width: ListView.view.width
            text: section === "true" ? qsTr("Part of Android") : qsTr("Installed")
        }

        delegate: Controls.ItemDelegate {
            id: row

            required property string packageName
            required property string name
            required property url iconFile
            required property bool open

            width: ListView.view.width
            text: name
            onClicked: page.Kirigami.PageStack.push(Qt.createComponent("io.github.drazere.apklander", "AppPage"), { packageName: row.packageName })

            contentItem: RowLayout {
                spacing: Kirigami.Units.largeSpacing
                AppIcon {
                    source: row.iconFile
                    size: Kirigami.Units.iconSizes.large
                }
                Delegates.TitleSubtitle {
                    subtitleFont: Fonts.small
                    Layout.fillWidth: true
                    title: row.name
                    subtitle: row.open ? qsTr("Open") : ""
                }
                Controls.ToolButton {
                    text: qsTr("Open")
                    icon.name: "media-playback-start-symbolic"
                    display: Controls.AbstractButton.IconOnly
                    Controls.ToolTip.text: qsTr("Open %1").arg(row.name)
                    Controls.ToolTip.visible: hovered
                    Controls.ToolTip.delay: Kirigami.Units.toolTipDelay
                    onClicked: Daemon.open(row.packageName, page.Window.window)
                }
            }
        }

        Kirigami.LoadingPlaceholder {
            anchors.centerIn: parent
            visible: view.count === 0 && message.isWaiting
            readonly property bool isDownloading: Daemon.android === "downloading"
            readonly property real progress: isDownloading ? Daemon.progress.android ?? 0 : 0
            text: !isDownloading ? qsTr("Android is starting…") : progress === 1 ? qsTr("Android is being set up…") : progress > 0 ? qsTr("Android is being downloaded: %1 %").arg(Math.round(progress * 100)) : qsTr("Android is being downloaded…")
            explanation: isDownloading ? [Daemon.downloadDetails, qsTr("You can close this window meanwhile. If the connection breaks off, the download goes on where it stopped.")].filter(line => line !== "").join("\n") : ""
            progressBar.value: progress * 100
            // Nobody knows how long the rest takes.
            determinate: progress > 0 && progress < 1
        }
        Kirigami.PlaceholderMessage {
            id: message
            anchors.centerIn: parent
            width: parent.width - Kirigami.Units.gridUnit * 4
            visible: view.count === 0 && Daemon.state !== Daemon.Connecting && !isWaiting
            readonly property bool isWaiting: Daemon.android === "starting" || Daemon.android === "downloading"
            readonly property bool noDaemon: Daemon.state === Daemon.Stopped
            readonly property bool noAndroid: Daemon.android === "stopped"
            readonly property bool isMissing: !noDaemon && Daemon.android === "missing"
            icon.name: isMissing ? "download-symbolic" : noDaemon || noAndroid ? "dialog-warning-symbolic" : "search-symbolic"
            text: noDaemon ? qsTr("APKLander isn't running") : noAndroid ? qsTr("Android isn't running") : isMissing ? qsTr("Android isn't downloaded yet") : qsTr("No apps found")
            explanation: !isMissing ? Daemon.problem : Daemon.downloadProblem !== "" ? Daemon.downloadProblem : qsTr("APKLander needs it once, to run your apps.")
            helpfulAction: message.isMissing ? downloadAction : startAction
            readonly property Kirigami.Action downloadAction: Kirigami.Action {
                text: qsTr("Download Android…")
                icon.name: "download-symbolic"
                onTriggered: download.open()
            }
            readonly property Kirigami.Action startAction: Kirigami.Action {
                enabled: message.noDaemon || message.noAndroid
                text: qsTr("Start")
                icon.name: "media-playback-start-symbolic"
                // Asking the daemon for anything starts it.
                onTriggered: message.noDaemon ? Daemon.load() : Daemon.startAndroid()
            }
        }
    }

    DownloadAndroid {
        id: download
    }
}
