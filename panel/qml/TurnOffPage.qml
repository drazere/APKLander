// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.kde.kirigami.delegates as Delegates
import io.github.drazere.apklander

/// Chooses another app to turn off.
Kirigami.ScrollablePage {
    id: page

    title: qsTr("Turn off another app")

    titleDelegate: Kirigami.SearchField {
        Layout.fillWidth: true
        Layout.maximumWidth: Kirigami.Units.gridUnit * 20
        placeholderText: qsTr("Search apps…")
        onTextChanged: packageList.search = text
    }

    ListView {
        id: view

        model: PackageList {
            id: packageList
            missing: true
            packages: Daemon.packages
        }
        currentIndex: -1

        delegate: Controls.ItemDelegate {
            id: row

            required property string packageName
            required property string name

            width: ListView.view.width
            text: name
            onClicked: {
                Daemon.setEnabled([packageName], false);
                page.Kirigami.PageStack.pop();
            }

            contentItem: RowLayout {
                spacing: Kirigami.Units.largeSpacing
                AppIcon {
                    source: Daemon.apps[row.packageName]?.icon ?? ""
                    size: Kirigami.Units.iconSizes.medium
                }
                Delegates.TitleSubtitle {
                    subtitleFont: Fonts.small
                    Layout.fillWidth: true
                    title: row.name
                    subtitle: row.packageName
                }
            }
        }

        Kirigami.PlaceholderMessage {
            anchors.centerIn: parent
            width: parent.width - Kirigami.Units.gridUnit * 4
            visible: view.count === 0
            icon.name: "search-symbolic"
            text: qsTr("No apps found")
        }
    }
}
