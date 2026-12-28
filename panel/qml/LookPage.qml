// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.kde.kirigamiaddons.formcard as FormCard
import io.github.drazere.apklander

FormCard.FormCardPage {
    id: page

    readonly property string zone: Daemon.settings["appearance.timezone"] ?? ""

    title: qsTr("Look")

    FormCard.FormCard {
        Layout.topMargin: Kirigami.Units.gridUnit
        SettingChoice {
            text: qsTr("Colors")
            key: "appearance.dark_mode"
            choices: [
                { text: qsTr("Same as the desktop"), value: "desktop" },
                { text: qsTr("Light"), value: "off" },
                { text: qsTr("Dark"), value: "on" }
            ]
        }
        FormCard.FormDelegateSeparator {}
        SettingChoice {
            text: qsTr("Text size")
            key: "appearance.text_size"
            choices: [
                { text: qsTr("Small"), value: 0.85 },
                { text: qsTr("Normal"), value: 1 },
                { text: qsTr("Large"), value: 1.15 },
                { text: qsTr("Larger"), value: 1.3 },
                { text: qsTr("Largest"), value: 1.5 }
            ]
        }
        FormCard.FormDelegateSeparator {}
        FormCard.FormButtonDelegate {
            text: qsTr("Time zone")
            description: page.zone === "host" ? qsTr("Same as this computer") : page.zone
            enabled: Daemon.state === Daemon.Running && !Daemon.fixed.includes("appearance.timezone")
            onClicked: page.Kirigami.PageStack.push(Qt.createComponent("io.github.drazere.apklander", "TimeZonePage"))
        }
    }

    FormCard.FormCard {
        Layout.topMargin: Kirigami.Units.gridUnit
        SettingSwitch {
            text: qsTr("Mark the icons of Android apps")
            description: qsTr("Adds a small robot, to tell them from Linux apps")
            key: "appearance.icon_badge"
        }
        FormCard.FormDelegateSeparator {}
        SettingSwitch {
            text: qsTr("Show Android's own apps in the app menu")
            description: qsTr("Browser, Files, Settings and others. You can also choose this for each app on its page")
            key: "appearance.system_apps"
        }
    }
    FixedNote {
        keys: ["appearance.dark_mode", "appearance.text_size", "appearance.timezone", "appearance.icon_badge", "appearance.system_apps"]
    }
}
