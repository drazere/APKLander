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

    title: qsTr("Memory")

    readonly property real total: (Daemon.usage.memory ?? 0) + (Daemon.usage.swap ?? 0)
    readonly property real ofApps: Daemon.running.reduce((sum, app) => sum + app.memory + app.swap, 0)

    function size(bytes: real): string {
        const megabytes = bytes / 1024 ** 2;
        return megabytes < 1000 ? qsTr("%1 MB").arg(Math.round(megabytes)) : qsTr("%1 GB").arg((megabytes / 1024).toLocaleString(Qt.locale(), "f", 1));
    }

    actions: Kirigami.Action {
        text: qsTr("End unused apps")
        icon.name: "edit-clear-all-symbolic"
        tooltip: qsTr("End every app without a window that plays nothing. Android's own apps are left alone")
        enabled: Daemon.running.some(app => !app.used && !app.system)
        onTriggered: Daemon.stopUnused()
    }

    Timer {
        // Only while someone can see it.
        running: page.isCurrentPage && page.Window.visibility !== Window.Minimized
        interval: 2000
        repeat: true
        triggeredOnStart: true
        onTriggered: {
            Daemon.measure();
            Daemon.measureApps();
        }
    }

    ListView {
        id: view

        model: MemoryList {
            apps: Daemon.running
        }
        currentIndex: -1

        header: ColumnLayout {
            width: ListView.view.width
            visible: page.total > 0
            spacing: 0

            Kirigami.Heading {
                Layout.fillWidth: true
                Layout.margins: Kirigami.Units.largeSpacing
                Layout.bottomMargin: 0
                text: qsTr("Android uses %1").arg(page.size(page.total))
                wrapMode: Text.Wrap
            }
            Controls.Label {
                Layout.fillWidth: true
                Layout.margins: Kirigami.Units.largeSpacing
                Layout.topMargin: Kirigami.Units.smallSpacing
                color: Kirigami.Theme.disabledTextColor
                wrapMode: Text.Wrap
                text: {
                    const parts = [qsTr("%1 for the apps below, and %2 for Android itself and files it keeps at hand.").arg(page.size(page.ofApps)).arg(page.size(Math.max(0, page.total - page.ofApps)))];
                    if (Daemon.usage.swap > 50 * 1024 ** 2) {
                        parts.push(qsTr("%1 of it is in swap.").arg(page.size(Daemon.usage.swap)));
                    }
                    parts.push(qsTr("The number next to an app is what you get back by ending it. An app you have ended may get no messages until you open it again."));
                    return parts.join(" ");
                }
            }
            Kirigami.Separator {
                Layout.fillWidth: true
            }
        }

        delegate: Controls.ItemDelegate {
            id: row

            required property string packageName
            required property string name
            required property bool used
            required property bool system
            required property real memory
            required property real swap

            width: ListView.view.width
            text: name
            hoverEnabled: false
            down: false

            contentItem: RowLayout {
                spacing: Kirigami.Units.largeSpacing
                AppIcon {
                    source: Daemon.apps[row.packageName]?.icon ?? ""
                    size: Kirigami.Units.iconSizes.medium
                }
                Delegates.TitleSubtitle {
                    Layout.fillWidth: true
                    title: row.name
                    subtitle: [row.used ? qsTr("In use") : row.system ? qsTr("Part of Android") : qsTr("In the background"), row.swap > 1024 ** 2 ? qsTr("%1 in swap").arg(page.size(row.swap)) : ""].filter(text => text !== "").join(" · ")
                }
                Controls.Label {
                    text: page.size(row.memory + row.swap)
                    font.features: ({ "tnum": 1 })
                }
                Controls.ToolButton {
                    text: qsTr("End")
                    icon.name: "process-stop-symbolic"
                    Controls.ToolTip.text: row.used ? qsTr("End %1 now, and close its window. What you haven't saved in it may be lost").arg(row.name) : row.system ? qsTr("End %1 now. Android may start it again").arg(row.name) : qsTr("End %1 now").arg(row.name)
                    Controls.ToolTip.visible: hovered
                    Controls.ToolTip.delay: Kirigami.Units.toolTipDelay
                    onClicked: Daemon.stop(row.packageName)
                }
            }
        }

        Kirigami.PlaceholderMessage {
            anchors.centerIn: parent
            width: parent.width - Kirigami.Units.gridUnit * 4
            visible: view.count === 0
            icon.name: "memory-symbolic"
            text: Daemon.android === "running" ? qsTr("No apps are running") : Daemon.android === "starting" ? qsTr("Android is starting") : qsTr("Android isn't running")
        }
    }
}
