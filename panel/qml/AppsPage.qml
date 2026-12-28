// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls as Controls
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

        Kirigami.PlaceholderMessage {
            anchors.centerIn: parent
            width: parent.width - Kirigami.Units.gridUnit * 4
            visible: view.count === 0 && Daemon.state !== Daemon.Connecting
            readonly property bool stopped: Daemon.state === Daemon.Stopped
            icon.name: stopped ? "dialog-warning-symbolic" : "search-symbolic"
            text: stopped ? qsTr("APKLander isn't running") : qsTr("No apps found")
            explanation: stopped ? qsTr("Start it with: apklander daemon") : ""
        }
    }
}
