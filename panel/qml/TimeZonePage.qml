// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import io.github.drazere.apklander

Kirigami.ScrollablePage {
    id: page

    readonly property string current: Daemon.settings["appearance.timezone"] ?? ""

    function choose(zone: string): void {
        Daemon.set("appearance.timezone", zone);
        Kirigami.PageStack.pop();
    }

    title: qsTr("Time zone")

    titleDelegate: Kirigami.SearchField {
        Layout.fillWidth: true
        Layout.maximumWidth: Kirigami.Units.gridUnit * 20
        placeholderText: qsTr("Search time zones…")
        onTextChanged: zones.search = text
        // The page takes the focus when it opens, so this has to wait for that.
        Component.onCompleted: Qt.callLater(forceActiveFocus)
    }

    ListView {
        model: TimeZoneList {
            id: zones
        }
        currentIndex: -1
        header: Controls.RadioDelegate {
            width: ListView.view.width
            text: qsTr("Same as this computer")
            checked: page.current === "host"
            onClicked: page.choose("host")
        }
        delegate: Controls.RadioDelegate {
            required property var model
            readonly property string zone: model.display
            width: ListView.view.width
            text: zone.replace(/_/g, " ")
            checked: page.current === zone
            onClicked: page.choose(zone)
        }
    }
}
