// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.kde.kirigamiaddons.formcard as FormCard
import io.github.drazere.apklander

FormCard.FormCardPage {
    title: qsTr("Mouse and keyboard")

    FormCard.FormCard {
        Layout.topMargin: Kirigami.Units.gridUnit
        SettingChoice {
            text: qsTr("Right click")
            key: "input.right_click"
            choices: [
                { text: qsTr("Like holding a finger down"), value: "hold" },
                { text: qsTr("Like the right button of a mouse"), value: "mouse" }
            ]
        }
    }
    FormCard.FormSectionText {
        text: qsTr("Most apps are made for touchscreens. They open their menus when something is held down, and do nothing when they get a right click. Apps that are also made for computers can have better menus for the mouse button.")
    }

    FormCard.FormCard {
        Layout.topMargin: Kirigami.Units.gridUnit
        FormCard.FormTextDelegate {
            text: qsTr("Keyboard layout")
            description: qsTr("Same as the desktop")
        }
    }

    FixedNote {
        keys: ["input.right_click"]
    }
}
