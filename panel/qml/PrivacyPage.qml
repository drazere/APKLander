// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound

import QtQuick
import org.kde.kirigamiaddons.formcard as FormCard
import io.github.drazere.apklander

FormCard.FormCardPage {
    title: qsTr("Privacy")

    FormCard.FormHeader {
        title: qsTr("What Android apps can use")
    }
    FormCard.FormCard {
        SettingSwitch {
            text: qsTr("Internet")
            description: qsTr("Can also be turned off for a single app, on its page")
            key: "network.internet"
        }
        FormCard.FormDelegateSeparator {}
        SettingSwitch {
            text: qsTr("Camera")
            key: "devices.camera"
        }
        FormCard.FormDelegateSeparator {}
        SettingSwitch {
            text: qsTr("Microphone")
            key: "devices.microphone"
        }
        FormCard.FormDelegateSeparator {}
        SettingSwitch {
            text: qsTr("Location")
            key: "devices.location"
        }
    }
    FormCard.FormSectionText {
        text: qsTr("Apps still have to ask for the camera, microphone and location before they can use them.")
    }
    FixedNote {
        keys: ["network.internet", "devices.camera", "devices.microphone", "devices.location"]
    }
}
