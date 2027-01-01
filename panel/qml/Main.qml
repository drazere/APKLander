// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound

import QtQuick
import org.kde.kirigami as Kirigami
import io.github.drazere.apklander

Kirigami.ApplicationWindow {
    id: window

    title: (pageStack.currentItem as Kirigami.Page)?.title ?? ""
    width: Kirigami.Units.gridUnit * 48
    height: Kirigami.Units.gridUnit * 34
    minimumWidth: Kirigami.Units.gridUnit * 18
    minimumHeight: Kirigami.Units.gridUnit * 16

    property string section: "AppsPage"
    /// An app file to install, from the command line.
    property url file

    function show(page: string): void {
        section = page;
        pageStack.clear();
        pageStack.push(Qt.createComponent("io.github.drazere.apklander", page));
    }

    function install(file: url): void {
        pageStack.push(Qt.createComponent("io.github.drazere.apklander", "InstallPage"), { source: file });
    }

    pageStack.globalToolBar.style: Kirigami.ApplicationHeaderStyle.ToolBar
    pageStack.globalToolBar.showNavigationButtons: Kirigami.ApplicationHeaderStyle.ShowBackButton
    // One page at a time. An app's page replaces the list instead of squeezing in next to it.
    pageStack.columnView.columnResizeMode: Kirigami.ColumnView.SingleColumn

    globalDrawer: Kirigami.GlobalDrawer {
        modal: !window.wideScreen
        // It closes when the window gets narrow, but doesn't open again by itself.
        onModalChanged: drawerOpen = !modal
        width: Kirigami.Units.gridUnit * 11
        actions: [
            Section {
                text: qsTr("Apps")
                icon.name: "applications-all-symbolic"
                page: "AppsPage"
            },
            Section {
                text: qsTr("App stores")
                icon.name: "get-hot-new-stuff-symbolic"
                page: "StoresPage"
            },
            Section {
                text: qsTr("Look")
                icon.name: "color-management-symbolic"
                page: "LookPage"
            },
            Section {
                text: qsTr("Mouse and keyboard")
                icon.name: "input-mouse-symbolic"
                page: "InputPage"
            },
            Section {
                text: qsTr("Privacy")
                icon.name: "view-visible-symbolic"
                page: "PrivacyPage"
            },
            Section {
                text: qsTr("Performance")
                icon.name: "speedometer-symbolic"
                page: "PerformancePage"
            },
            Section {
                text: qsTr("Memory")
                icon.name: "memory-symbolic"
                page: "MemoryPage"
            },
            Section {
                text: qsTr("Turn off apps")
                icon.name: "system-shutdown-symbolic"
                page: "PartsPage"
            },
            Section {
                text: qsTr("Waydroid")
                icon.name: "smartphone-symbolic"
                page: "WaydroidPage"
            }
        ]
    }

    component Section: Kirigami.Action {
        required property string page
        checked: window.section === page
        onTriggered: window.show(page)
    }

    Connections {
        target: Daemon
        function onFailed(message: string): void {
            window.showPassiveNotification(message, "long");
        }
        function onAdded(): void {
            window.showPassiveNotification(qsTr("The newest version is installed"));
        }
        function onEndedUnused(count: int): void {
            window.showPassiveNotification(count === 0 ? qsTr("No unused app was running") : count === 1 ? qsTr("Ended 1 app") : qsTr("Ended %1 apps").arg(count));
        }
    }

    Component.onCompleted: {
        show("AppsPage");
        if (file.toString() !== "") {
            install(file);
        }
    }
}
